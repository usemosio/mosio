//! `mosio focus P`: what the person is looking at in the Studio (`mosio.focus/1`), for an agent CLI working in the
//! same project folder. The Studio host writes `<project>/.mosio/focus.json` (atomically, on every debounced change
//! of selection, playhead, scene or open note) and removes it when it closes; this command only reads it.
//!
//! The answer always has a `status` an agent can branch on:
//! - `not_open`: no focus file, or the host that wrote it is gone: Studio is not open on this project;
//! - `stale`: older than `stale_after_s`: the person may have moved on, ask before acting on it;
//! - `no_selection`: Studio is open, nothing is selected (playhead and scene may still be set);
//! - `fresh`: a current selection.
//!
//! `.mosio/` is outside every revision tree, so focus never makes a project dirty.

use crate::safefs::Root;
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::path::Path;

pub const SCHEMA: &str = "mosio.focus/1";
pub const FILE: &str = ".mosio/focus.json";
/// Same default as the protocol's `FOCUS_STALE_AFTER_S`.
pub const STALE_AFTER_S: u64 = 1800;
const MAX_BYTES: u64 = 512 * 1024;

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Whether a process with this pid exists (signal 0 checks without sending). EPERM still means it exists.
fn alive(pid: i64) -> bool {
    let Ok(pid) = i32::try_from(pid) else { return false };
    if pid <= 0 {
        return false;
    }
    crate::platform::pid_alive(pid as u32)
}

/// Read the focus of `project`. `stale_after_s` defaults to [`STALE_AFTER_S`].
pub fn read(project: &Path, stale_after_s: Option<u64>) -> Result<Value> {
    if !project.join("mosio.json").is_file() {
        bail!("E_NOT_A_PROJECT: {} has no mosio.json", project.display());
    }
    let raw = Root::open(project)?.read(Path::new(FILE), MAX_BYTES)?;
    evaluate(raw.as_deref(), now_ms(), stale_after_s.unwrap_or(STALE_AFTER_S), alive)
}

/// The decision, separate from the clock and the process table so it can be tested.
pub fn evaluate(raw: Option<&[u8]>, now_ms: u64, stale_after_s: u64, alive: impl Fn(i64) -> bool) -> Result<Value> {
    let base = |status: &str, focus: Value, age_s: Value, message: &str, next: &str| {
        json!({ "ok": true, "schema": SCHEMA, "status": status, "studio_open": status != "not_open", "age_s": age_s,
            "stale_after_s": stale_after_s, "focus": focus, "message": message, "next": next })
    };
    let Some(raw) = raw else {
        return Ok(base(
            "not_open",
            Value::Null,
            Value::Null,
            "Studio is not open on this project",
            "ask the person what they mean, or to open the project in Studio and select it",
        ));
    };
    let doc: Value = match serde_json::from_slice(raw) {
        Ok(v) => v,
        Err(e) => bail!("E_FOCUS_INVALID: {FILE} is not JSON ({e}); it is rewritten on the next change in Studio"),
    };
    if doc.get("schema").and_then(Value::as_str) != Some(SCHEMA) {
        bail!("E_FOCUS_INVALID: {FILE} is not {SCHEMA}; update mosio or Studio so both speak the same version");
    }
    let Some(at) = doc.get("updated_unix_ms").and_then(Value::as_u64) else {
        bail!("E_FOCUS_INVALID: {FILE} has no updated_unix_ms");
    };
    let age_s = (now_ms.saturating_sub(at) as f64 / 1000.0 * 10.0).round() / 10.0;
    let host_gone = doc.get("host_pid").and_then(Value::as_i64).is_some_and(|p| !alive(p));
    let has_selection = doc.get("selection").is_some_and(|s| !s.is_null());
    Ok(if host_gone {
        base(
            "not_open",
            doc,
            json!(age_s),
            "Studio is not open on this project (the host that wrote this focus has exited)",
            "the focus is the last thing the person looked at; confirm before acting on it",
        )
    } else if age_s > stale_after_s as f64 {
        base(
            "stale",
            doc,
            json!(age_s),
            "the Studio focus is stale",
            "the person may have moved on: confirm what they mean before acting on it",
        )
    } else if !has_selection {
        base(
            "no_selection",
            doc,
            json!(age_s),
            "Studio is open; nothing is selected",
            "use playhead and scene_id if they help, or ask the person to select what they mean",
        )
    } else {
        base(
            "fresh",
            doc,
            json!(age_s),
            "the person's current selection in Studio",
            "act on focus.selection (element_id, frame, bounding_box; note_id if a review note is open)",
        )
    })
}

/// One short paragraph for a terminal (`mosio focus P` without `--json`).
pub fn text(v: &Value) -> String {
    let status = v["status"].as_str().unwrap_or("?");
    let mut out = format!("{} ({status})", v["message"].as_str().unwrap_or(""));
    if let Some(a) = v["age_s"].as_f64() {
        out += &format!(", updated {a:.0} s ago");
    }
    let f = &v["focus"];
    if !f.is_null() {
        if let Some(s) = f["scene_id"].as_str() {
            out += &format!("\n  scene:     {s}");
        }
        if let Some(fr) = f["playhead"]["frame"].as_u64() {
            out += &format!("\n  playhead:  frame {fr} ({:.2} s)", f["playhead"]["time_s"].as_f64().unwrap_or(0.0));
        }
        let sel = &f["selection"];
        if !sel.is_null() {
            let what = sel["element_id"].as_str().map(str::to_string).unwrap_or_else(|| "a region (no element)".into());
            out += &format!("\n  selection: {what} at frame {}", sel["frame"]);
            // the file is written by another process: a field that is missing or not a number is left out, never a panic
            let b = &sel["bounding_box"];
            if let (Some(x), Some(y), Some(w), Some(h)) = (b["x"].as_f64(), b["y"].as_f64(), b["width"].as_f64(), b["height"].as_f64()) {
                out += &format!(" box {x},{y} {w}x{h}");
            }
        }
        if let Some(n) = f["note_id"].as_str() {
            out += &format!("\n  note:      {n} (mosio notes show <project> {n})");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000_000;

    fn doc(age_ms: u64, selection: bool) -> Vec<u8> {
        let sel = if selection {
            json!({ "schema": "mosio.selection/1", "element_id": "a/title", "frame": 42, "bounding_box": { "x": 1, "y": 2, "width": 3, "height": 4 } })
        } else {
            Value::Null
        };
        serde_json::to_vec(&json!({ "schema": SCHEMA, "updated_at": "x", "updated_unix_ms": NOW - age_ms, "host_pid": 4242,
            "selection": sel, "playhead": { "frame": 42, "time_s": 1.4 }, "scene_id": "a", "note_id": "n3" }))
        .unwrap()
    }

    #[test]
    fn fresh_stale_missing_and_no_selection() {
        let up = |_| true;
        let v = evaluate(Some(&doc(2_000, true)), NOW, STALE_AFTER_S, up).unwrap();
        assert_eq!((v["status"].as_str(), v["studio_open"].as_bool(), v["age_s"].as_f64()), (Some("fresh"), Some(true), Some(2.0)));
        assert_eq!(v["focus"]["selection"]["element_id"], "a/title");
        assert!(text(&v).contains("a/title") && text(&v).contains("n3") && text(&v).contains("box 1,2 3x4"));
        // a malformed selection in the file is summarised without the bad parts, never a panic
        let mut odd: Value = serde_json::from_slice(&doc(0, true)).unwrap();
        for bb in [json!({ "x": 1 }), json!("box"), json!({ "x": "1", "y": null, "width": [], "height": {} })] {
            odd["selection"]["bounding_box"] = bb;
            let v = evaluate(Some(&serde_json::to_vec(&odd).unwrap()), NOW, STALE_AFTER_S, up).unwrap();
            assert!(!text(&v).contains("box"), "{}", text(&v));
        }
        odd["selection"] = json!(["not", "an", "object"]);
        odd["playhead"] = json!(7);
        let _ = text(&evaluate(Some(&serde_json::to_vec(&odd).unwrap()), NOW, STALE_AFTER_S, up).unwrap());

        let v = evaluate(Some(&doc(STALE_AFTER_S * 1000 + 1_000, true)), NOW, STALE_AFTER_S, up).unwrap();
        assert_eq!(v["status"], "stale");
        assert_eq!(evaluate(Some(&doc(61_000, true)), NOW, 60, up).unwrap()["status"], "stale", "--stale-after is honoured");

        let v = evaluate(None, NOW, STALE_AFTER_S, up).unwrap();
        assert_eq!(
            (v["status"].as_str(), v["studio_open"].as_bool(), v["focus"].is_null(), v["ok"].as_bool()),
            (Some("not_open"), Some(false), true, Some(true))
        );
        assert!(text(&v).contains("not open"));

        assert_eq!(evaluate(Some(&doc(0, false)), NOW, STALE_AFTER_S, up).unwrap()["status"], "no_selection");
    }

    #[test]
    fn a_dead_host_means_not_open_and_bad_files_are_typed_errors() {
        let v = evaluate(Some(&doc(1_000, true)), NOW, STALE_AFTER_S, |_| false).unwrap();
        assert_eq!((v["status"].as_str(), v["focus"]["scene_id"].as_str()), (Some("not_open"), Some("a")));
        for bad in [&b"{"[..], br#"{"schema":"mosio.focus/9","updated_unix_ms":1}"#, br#"{"schema":"mosio.focus/1"}"#] {
            let e = evaluate(Some(bad), NOW, STALE_AFTER_S, |_| true).unwrap_err().to_string();
            assert!(e.starts_with("E_FOCUS_INVALID"), "{e}");
        }
        // a clock that went backwards is age 0, not negative
        assert_eq!(evaluate(Some(&doc(0, true)), NOW - 5_000, STALE_AFTER_S, |_| true).unwrap()["age_s"], 0.0);
    }

    #[cfg(unix)] // plants a symlink, FIFO or Unix mode
    #[test]
    fn reads_the_project_file_without_following_links() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        assert!(read(p, None).unwrap_err().to_string().starts_with("E_NOT_A_PROJECT"));
        std::fs::write(p.join("mosio.json"), "{}").unwrap();
        assert_eq!(read(p, None).unwrap()["status"], "not_open", "no .mosio yet");
        std::fs::create_dir(p.join(".mosio")).unwrap();
        let mut d2 = serde_json::from_slice::<Value>(&doc(0, true)).unwrap();
        d2["updated_unix_ms"] = json!(now_ms());
        d2["host_pid"] = json!(std::process::id());
        std::fs::write(p.join(FILE), serde_json::to_vec(&d2).unwrap()).unwrap();
        assert_eq!(read(p, None).unwrap()["status"], "fresh");
        let elsewhere = d.path().join("elsewhere.json");
        std::fs::rename(p.join(FILE), &elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, p.join(FILE)).unwrap();
        assert!(read(p, None).is_err(), "a symlinked focus file is refused");
    }
}
