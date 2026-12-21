//! `mosio agent status P`: is an external agent CLI connected to the project through `mosio mcp` (`mosio.agent/1`)?
//!
//! Each running `mosio mcp` keeps `<project>/.mosio/agents/<pid>.json` fresh (every ~10 s and on each tool call) and
//! removes it on a clean exit; this command only reads them. A server that crashed leaves its file behind, so an entry
//! whose `last_seen` is older than `stale_after_s` (default 30) does not count as connected.
//!
//! `.mosio/` is outside every revision tree, so presence never makes a project dirty.

use crate::safefs::Root;
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::path::Path;

pub const SCHEMA: &str = "mosio.agent/1";
pub const DIR: &str = ".mosio/agents";
pub const STALE_AFTER_S: u64 = 30;
const MAX_BYTES: u64 = 16 * 1024;
const MAX_FILES: usize = 64;

fn now_s() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Read the presence of `project`.
pub fn read(project: &Path, stale_after_s: Option<u64>) -> Result<Value> {
    if !project.join("mosio.json").is_file() {
        bail!("E_NOT_A_PROJECT: {} has no mosio.json", project.display());
    }
    let root = Root::open(project)?;
    let mut docs = Vec::new();
    for name in root.list(Path::new(DIR))?.into_iter().filter(|n| n.ends_with(".json")).take(MAX_FILES) {
        // an unreadable, linked or oversized entry is skipped: it must not hide the others
        if let Ok(Some(raw)) = root.read(&Path::new(DIR).join(name), MAX_BYTES)
            && let Ok(v) = serde_json::from_slice::<Value>(&raw)
        {
            docs.push(v);
        }
    }
    Ok(evaluate(docs, now_s(), stale_after_s.unwrap_or(STALE_AFTER_S)))
}

/// The decision, separate from the clock and the file system so it can be tested.
pub fn evaluate(docs: Vec<Value>, now: u64, stale_after_s: u64) -> Value {
    let mut agents: Vec<Value> = docs
        .into_iter()
        .filter(|d| d["schema"] == SCHEMA && d["pid"].is_u64())
        .filter_map(|d| {
            let seen = d["last_seen"].as_u64()?;
            let age = now.saturating_sub(seen);
            let mut a = json!({ "client": d["client"].as_str().unwrap_or("unknown"), "pid": d["pid"], "started": d["started"],
                "last_seen": seen, "age_s": age, "connected": age <= stale_after_s });
            for k in ["client_version", "last_tool"] {
                if let Some(s) = d[k].as_str() {
                    a[k] = json!(s);
                }
            }
            Some(a)
        })
        .collect();
    agents.sort_by(|a, b| b["last_seen"].as_u64().cmp(&a["last_seen"].as_u64()).then(a["pid"].as_u64().cmp(&b["pid"].as_u64())));
    let live = agents.iter().filter(|a| a["connected"] == true).count();
    let top = agents.iter().find(|a| a["connected"] == true);
    json!({ "ok": true, "schema": SCHEMA, "connected": live > 0, "count": live, "stale_after_s": stale_after_s,
        "client": top.map_or(Value::Null, |a| a["client"].clone()),
        "last_seen": top.map_or(Value::Null, |a| a["last_seen"].clone()),
        "last_tool": top.map_or(Value::Null, |a| a["last_tool"].clone()),
        "agents": agents })
}

/// One short paragraph for a terminal.
pub fn text(v: &Value) -> String {
    let n = v["count"].as_u64().unwrap_or(0);
    let mut out = if n == 0 { "no agent is connected through `mosio mcp`".to_string() } else { format!("{n} agent(s) connected") };
    for a in v["agents"].as_array().into_iter().flatten() {
        let state = if a["connected"] == true { "connected" } else { "stale" };
        out += &format!("\n  {} pid {} ({state}), seen {} s ago", a["client"].as_str().unwrap_or("?"), a["pid"], a["age_s"]);
        if let Some(t) = a["last_tool"].as_str() {
            out += &format!(", last tool {t}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(pid: u64, client: &str, seen: u64) -> Value {
        json!({ "schema": SCHEMA, "client": client, "pid": pid, "started": 1, "last_seen": seen, "last_tool": "check" })
    }

    #[test]
    fn stale_after_thirty_seconds_with_a_fake_clock() {
        let d = vec![doc(1, "claude-code", 1_000)];
        for (now, want) in [(1_000, true), (1_030, true), (1_031, false), (9_999, false)] {
            let v = evaluate(d.clone(), now, STALE_AFTER_S);
            assert_eq!(v["connected"].as_bool(), Some(want), "now={now}");
        }
        let v = evaluate(d, 1_005, STALE_AFTER_S);
        assert_eq!((v["client"].as_str(), v["last_tool"].as_str(), v["count"].as_u64()), (Some("claude-code"), Some("check"), Some(1)));
        assert!(text(&v).contains("claude-code") && text(&v).contains("last tool check"));
        let none = evaluate(vec![], 5, STALE_AFTER_S);
        assert_eq!((none["connected"].as_bool(), none["client"].is_null()), (Some(false), true));
    }

    #[test]
    fn several_agents_newest_first_and_foreign_files_ignored() {
        let v =
            evaluate(vec![doc(1, "codex", 90), doc(2, "claude-code", 99), doc(3, "gone", 10), json!({ "schema": "x" }), json!(7)], 100, 30);
        assert_eq!((v["count"].as_u64(), v["client"].as_str()), (Some(2), Some("claude-code")));
        assert_eq!(v["agents"].as_array().unwrap().len(), 3);
        assert_eq!(v["agents"][2]["connected"], false);
    }

    #[cfg(unix)] // plants a symlink, FIFO or Unix mode
    #[test]
    fn reads_the_project_directory_without_following_links() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        assert!(read(p, None).unwrap_err().to_string().starts_with("E_NOT_A_PROJECT"));
        std::fs::write(p.join("mosio.json"), "{}").unwrap();
        assert_eq!(read(p, None).unwrap()["connected"], false, "no .mosio yet");
        std::fs::create_dir_all(p.join(".mosio/agents")).unwrap();
        std::fs::write(p.join(DIR).join("7.json"), serde_json::to_vec(&doc(7, "codex", now_s())).unwrap()).unwrap();
        std::fs::write(p.join(DIR).join("8.json"), "{").unwrap();
        let v = read(p, None).unwrap();
        assert_eq!((v["connected"].as_bool(), v["client"].as_str()), (Some(true), Some("codex")));
        // a linked entry is skipped, a linked directory is refused
        let other = d.path().join("other.json");
        std::fs::write(&other, serde_json::to_vec(&doc(9, "evil", now_s())).unwrap()).unwrap();
        std::os::unix::fs::symlink(&other, p.join(DIR).join("9.json")).unwrap();
        assert_eq!(read(p, None).unwrap()["count"], 1);
        std::fs::remove_dir_all(p.join(DIR)).unwrap();
        std::fs::create_dir(d.path().join("real")).unwrap();
        std::os::unix::fs::symlink(d.path().join("real"), p.join(DIR)).unwrap();
        assert!(read(p, None).is_err());
    }
}
