//! Authoring tools: start a project and read or change workspace files over MCP.
//!
//! Every write lands in the session workspace only (directory-fd walk, no symlinks, never `.mosio/`, `out/` or agent
//! configuration). The real project changes only when the human approves a revision proposal made from the workspace
//! (`propose_project_patch`), exactly like edits made through the agent's own file tools.

use crate::error::{AResult, AgentError, E_ALREADY_RESOLVED, E_FORBIDDEN, E_INVALID_ARGUMENT, E_NOT_FOUND};
use crate::fsat;
use crate::permission::confine_lexical;
use crate::snapshot;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

/// Largest text file the file tools read or write.
pub const MAX_TEXT: usize = 2 * 1024 * 1024;
const MAX_LIST: usize = 2000;

/// Workspace quota for agent writes: files and total bytes of the tree after the write.
pub const WS_MAX_FILES: usize = 4_000;
pub const WS_MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;

fn bad(m: impl Into<String>) -> AgentError {
    AgentError::new(E_INVALID_ARGUMENT, m)
}

static WS_LOCKS: LazyLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = LazyLock::new(Default::default);

/// Run `f` as the only writer of the workspace: the MCP file tools and ACP `fs/write_text_file` are serialized per
/// workspace, so a read-modify-write (`edit_file`) or `create_project` never interleaves with another write.
pub fn exclusive<T>(ws: &Path, f: impl FnOnce() -> AResult<T>) -> AResult<T> {
    let m = WS_LOCKS.lock().unwrap_or_else(|e| e.into_inner()).entry(ws.to_path_buf()).or_default().clone();
    let _g = m.lock().unwrap_or_else(|e| e.into_inner());
    f()
}

/// Project files the session started from (path → digest): not charged to the agent's quota.
pub type Baseline = BTreeMap<String, String>;

/// Refuse a write that would take what the agent added to the workspace (files outside `base`) above
/// [`WS_MAX_FILES`] files or [`WS_MAX_BYTES`] bytes. Rewrites of baseline files are bounded per file ([`MAX_TEXT`]).
pub fn check_quota(ws: &Path, base: &Baseline, writes: &[(&str, u64)]) -> AResult<()> {
    let over = |m: String| AgentError::new(E_FORBIDDEN, m).fix("remove files you no longer need, or propose what you have");
    let files = snapshot::walk(ws).map_err(|_| over(format!("the workspace holds more than {} files", snapshot::MAX_FILES)))?;
    let r = fsat::Root::open(ws)?;
    let added: Vec<&String> = files.iter().filter(|f| !base.contains_key(*f)).collect();
    let mut n = added.len();
    let mut total: u64 = added.iter().filter_map(|f| r.file_len(f)).sum();
    for (rel, len) in writes.iter().filter(|(rel, _)| !base.contains_key(*rel)) {
        match r.file_len(rel) {
            Some(old) => total = total.saturating_sub(old),
            None => n += 1,
        }
        total += len;
    }
    if n > WS_MAX_FILES {
        return Err(over(format!("the workspace would hold {n} files (quota {WS_MAX_FILES})")));
    }
    if total > WS_MAX_BYTES {
        return Err(over(format!("the workspace would hold {} MiB (quota {} MiB)", total >> 20, WS_MAX_BYTES >> 20)));
    }
    Ok(())
}

/// One quota-checked workspace write (the caller holds [`exclusive`]).
pub fn put(ws: &Path, base: &Baseline, rel: &str, bytes: &[u8]) -> AResult<()> {
    check_quota(ws, base, &[(rel, bytes.len() as u64)])?;
    snapshot::write_into(ws, rel, bytes)
}

/// The agent's `path` argument as a plain workspace-relative path that a write may target.
pub fn rel_arg(root: &Path, a: &Value) -> AResult<String> {
    let p = a.get("path").and_then(Value::as_str).ok_or_else(|| bad("path is required"))?;
    let rel = confine_lexical(root, p)?;
    snapshot::confine_rel(&rel, false)?;
    Ok(rel)
}

fn text(bytes: Vec<u8>, rel: &str) -> AResult<String> {
    if bytes.len() > MAX_TEXT {
        return Err(bad(format!("{rel} is larger than {} MiB", MAX_TEXT >> 20)));
    }
    String::from_utf8(bytes).map_err(|_| bad(format!("{rel} is not a UTF-8 text file")))
}

fn exists(r: &fsat::Root, rel: &str) -> AResult<()> {
    match r.file_len(rel) {
        Some(_) => Ok(()),
        None => Err(AgentError::new(E_NOT_FOUND, format!("no file {rel}")).fix("list_files shows what exists")),
    }
}

/// Read a text file. `root` is the workspace (refuses symlinks and hard links) or the real project (`project`).
pub fn read_file(root: &Path, project: bool, a: &Value) -> AResult<Value> {
    let rel = rel_arg(root, a)?;
    let r = if project { fsat::Root::open(root)? } else { fsat::Root::open_agent(root)? };
    exists(&r, &rel)?;
    let content = text(r.read(&rel, MAX_TEXT as u64)?, &rel)?;
    let total = content.lines().count();
    let from = a.get("offset_line").and_then(Value::as_u64).unwrap_or(1).max(1) as usize;
    let limit = a.get("limit_lines").and_then(Value::as_u64).map(|n| n as usize);
    let content = match (from, limit) {
        (1, None) => content,
        _ => content.lines().skip(from - 1).take(limit.unwrap_or(usize::MAX)).collect::<Vec<_>>().join("\n"),
    };
    Ok(json!({ "path": rel, "lines": total, "content": content }))
}

/// Files of the tree (sizes included), optionally under a directory prefix.
pub fn list_files(root: &Path, a: &Value) -> AResult<Value> {
    let prefix = match a.get("prefix").and_then(Value::as_str).filter(|p| !p.is_empty()) {
        Some(p) => format!("{}/", confine_lexical(root, p)?),
        None => String::new(),
    };
    let r = fsat::Root::open(root)?;
    let all: Vec<String> = snapshot::walk(root)?.into_iter().filter(|f| f.starts_with(&prefix)).collect();
    let files: Vec<Value> = all.iter().take(MAX_LIST).map(|f| json!({ "path": f, "bytes": r.file_len(f) })).collect();
    Ok(json!({ "files": files, "count": all.len(), "truncated": all.len() > MAX_LIST }))
}

/// Create or replace a workspace text file.
pub fn write_file(ws: &Path, base: &Baseline, a: &Value) -> AResult<Value> {
    let rel = rel_arg(ws, a)?;
    let content = a.get("content").and_then(Value::as_str).ok_or_else(|| bad("content is required (string)"))?;
    if content.len() > MAX_TEXT {
        return Err(bad(format!("content is larger than {} MiB", MAX_TEXT >> 20)));
    }
    exclusive(ws, || {
        let existed = fsat::Root::open_agent(ws)?.file_len(&rel).is_some();
        put(ws, base, &rel, content.as_bytes())?;
        Ok(json!({ "path": rel, "bytes": content.len(), "created": !existed }))
    })
}

/// Exact-text replacements in a workspace file. Each `old_text` must occur exactly once in the file as left by the
/// previous edits, so an edit never lands somewhere the agent did not mean; nothing is written unless all apply.
pub fn edit_file(ws: &Path, base: &Baseline, a: &Value) -> AResult<Value> {
    let rel = rel_arg(ws, a)?;
    let edits = a
        .get("edits")
        .and_then(Value::as_array)
        .filter(|e| !e.is_empty() && e.len() <= 50)
        .ok_or_else(|| bad("edits must be 1..50 items"))?;
    exclusive(ws, || edit_locked(ws, base, &rel, edits))
}

fn edit_locked(ws: &Path, base: &Baseline, rel: &str, edits: &[Value]) -> AResult<Value> {
    let content = edited_text(ws, rel, edits)?;
    put(ws, base, rel, content.as_bytes())?;
    Ok(json!({ "path": rel, "bytes": content.len(), "edits_applied": edits.len() }))
}

/// The text of `rel` with every exact-text edit applied (nothing is written). Shared with the direct MCP server.
pub(crate) fn edited_text(ws: &Path, rel: &str, edits: &[Value]) -> AResult<String> {
    let rel = rel.to_string();
    let r = fsat::Root::open_agent(ws)?;
    exists(&r, &rel)?;
    let mut content = text(r.read(&rel, MAX_TEXT as u64)?, &rel)?;
    for (i, e) in edits.iter().enumerate() {
        let (Some(old), Some(new)) = (e.get("old_text").and_then(Value::as_str), e.get("new_text").and_then(Value::as_str)) else {
            return Err(bad(format!("edits[{i}]: old_text and new_text are required strings")));
        };
        if old.is_empty() {
            return Err(bad(format!("edits[{i}]: old_text is empty")));
        }
        match content.matches(old).count() {
            1 => content = content.replacen(old, new, 1),
            0 => return Err(bad(format!("edits[{i}]: old_text not found in {rel}")).fix("read_file and copy the exact text")),
            n => return Err(bad(format!("edits[{i}]: old_text occurs {n} times in {rel}")).fix("include more surrounding text")),
        }
    }
    if content.len() > MAX_TEXT {
        return Err(bad(format!("the result is larger than {} MiB", MAX_TEXT >> 20)));
    }
    Ok(content)
}

// ------------------------------------------------------------------------------------------------ create_project

/// Scene stub styles of `create_project` (`starter`). Not a registry recipe (a whole look such as @mosio/blueprint).
pub const STARTERS: &[&str] = &["blank", "title_cards"];

fn scene_id_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 32 && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') && !s.starts_with('-')
}

fn int(a: &Value, k: &str, default: u64, min: u64, max: u64) -> AResult<u64> {
    match a.get(k) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v.as_u64().filter(|n| (min..=max).contains(n)).ok_or_else(|| bad(format!("{k} must be an integer in {min}..={max}"))),
    }
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn scene_html(starter: &str, id: &str, title: &str) -> String {
    let body = match starter {
        "title_cards" => format!(
            "  <main class=\"stage\" data-mosio-id=\"{id}/stage\">\n    <h1 class=\"title\" data-mosio-id=\"{id}/title\">{}</h1>\n  </main>",
            html_escape(title)
        ),
        _ => format!("  <main class=\"stage\" data-mosio-id=\"{id}/stage\"></main>"),
    };
    format!(
        "<!doctype html>\n<html>\n<head>\n  <meta charset=\"utf-8\">\n  <link rel=\"stylesheet\" href=\"/shared/base.css\">\n</head>\n<body>\n{body}\n</body>\n</html>\n"
    )
}

fn base_css(w: u64, h: u64) -> String {
    format!(
        "html, body {{ margin: 0; width: {w}px; height: {h}px; overflow: hidden; background: #0b1626; color: #f4f6fb; font-family: sans-serif; }}\n\
         .stage {{ position: absolute; inset: 0; display: flex; align-items: center; justify-content: center; padding: 6%; box-sizing: border-box; }}\n\
         .title {{ margin: 0; font-size: {}px; line-height: 1.1; text-align: center; animation: rise 0.8s ease-out both; }}\n\
         @keyframes rise {{ from {{ opacity: 0; transform: translateY(40px); }} to {{ opacity: 1; transform: none; }} }}\n",
        (w.min(h) / 10).max(12)
    )
}

/// Write a new project into an empty workspace: `mosio.json`, `shared/base.css` and one HTML file per scene. The
/// files reach the real project only through a proposal the human approves. Returns the files written.
pub fn create_project(ws: &Path, a: &Value) -> AResult<Value> {
    exclusive(ws, || create_locked(ws, a))
}

fn create_locked(ws: &Path, a: &Value) -> AResult<Value> {
    let root = fsat::Root::open_agent(ws)?;
    if root.file_len("mosio.json").is_some() {
        return Err(AgentError::new(E_ALREADY_RESOLVED, "the workspace already has a mosio.json")
            .fix("change the existing project with write_file / edit_file / propose_project_patch"));
    }
    // Only into an empty tree: never over files the agent (or a human) already has there.
    let existing = snapshot::walk(ws)?;
    if !existing.is_empty() {
        return Err(AgentError::new(
            E_ALREADY_RESOLVED,
            format!("the workspace is not empty ({} files, e.g. {})", existing.len(), existing[0]),
        )
        .fix("create_project starts a project in an empty workspace; write mosio.json yourself to adopt existing files"));
    }
    let name = a.get("name").and_then(Value::as_str).unwrap_or("");
    if name.is_empty() || name.len() > 64 || !name.chars().all(|c| c.is_ascii_alphanumeric() || " -_".contains(c)) {
        return Err(bad("name must be 1..64 characters of letters, digits, space, - or _"));
    }
    let brief = a.get("brief").and_then(Value::as_str).unwrap_or("");
    if brief.trim().is_empty() || brief.len() > 4000 {
        return Err(bad("brief must be 1..4000 characters"));
    }
    // `recipe` is the earlier name of `starter`, still accepted for one release
    let starter = match (a.get("starter").and_then(Value::as_str), a.get("recipe").and_then(Value::as_str)) {
        (Some(s), Some(r)) if s != r => return Err(bad("starter and recipe (its earlier name) disagree; pass starter only")),
        (Some(s), _) | (None, Some(s)) => s,
        (None, None) => "title_cards",
    };
    if !STARTERS.contains(&starter) {
        return Err(bad(format!("unknown starter {starter:?}")).fix(format!(
            "use one of {}; a registry recipe (a look) is added with registry_add after the project exists",
            STARTERS.join(", ")
        )));
    }
    let (w, h) = (int(a, "width", 1920, 16, 8192)?, int(a, "height", 1080, 16, 8192)?);
    if w % 2 == 1 || h % 2 == 1 {
        return Err(bad("width and height must be even (H.264)"));
    }
    let fps = int(a, "fps", 30, 1, 120)?;
    let default_scenes = json!([{ "id": "main", "frames": 5 * fps }]);
    let scenes = a.get("scenes").filter(|v| !v.is_null()).unwrap_or(&default_scenes);
    let scenes = scenes.as_array().filter(|s| !s.is_empty() && s.len() <= 20).ok_or_else(|| bad("scenes must be 1..20 items"))?;
    let tf = int(a, "transition_frames", 0, 0, 120)?;
    let mut decl = Vec::new();
    let mut files = vec![("shared/base.css".to_string(), base_css(w, h))];
    let mut seen = std::collections::HashSet::new();
    for (i, s) in scenes.iter().enumerate() {
        let id = s.get("id").and_then(Value::as_str).unwrap_or("");
        if !scene_id_ok(id) || !seen.insert(id.to_string()) {
            return Err(bad(format!("scenes[{i}].id must be a unique lowercase id (a-z, 0-9, -; 1..32)")));
        }
        let frames = int(s, "frames", 5 * fps, 1, 36_000).map_err(|e| bad(format!("scenes[{i}].{}", e.message)))?;
        if tf > 0 && frames <= tf {
            return Err(bad(format!("scenes[{i}].frames must be longer than transition_frames ({tf})")));
        }
        let title = s.get("title").and_then(Value::as_str).filter(|t| !t.trim().is_empty()).unwrap_or(id);
        if title.len() > 200 {
            return Err(bad(format!("scenes[{i}].title is longer than 200 characters")));
        }
        let src = format!("scenes/{:02}-{id}.html", i + 1);
        files.push((src.clone(), scene_html(starter, id, title)));
        decl.push(json!({ "id": id, "src": src, "frames": frames }));
    }
    let transitions: Vec<Value> = if tf > 0 {
        decl.windows(2).map(|p| json!({ "from": p[0]["id"], "to": p[1]["id"], "kind": "crossfade", "frames": tf })).collect()
    } else {
        vec![]
    };
    // new projects are born in the current format (format 1, OD-39)
    let manifest = json!({ "mosio": 1, "name": name, "width": w, "height": h, "fps": fps, "seed": 1,
        "libraries": [], "shared": ["shared/base.css"], "assets": [], "scenes": decl, "transitions": transitions, "audio": [] });
    // mosio.json last: until it exists the workspace is not a project, so a failure part way leaves files a retry
    // removes (below) instead of a half project that blocks create_project.
    files.push(("mosio.json".into(), format!("{}\n", serde_json::to_string_pretty(&manifest)?)));
    check_quota(ws, &Baseline::new(), &files.iter().map(|(p, b)| (p.as_str(), b.len() as u64)).collect::<Vec<_>>())?;
    for (i, (rel, body)) in files.iter().enumerate() {
        if let Err(e) = snapshot::write_into(ws, rel, body.as_bytes()) {
            for (done, _) in &files[..i] {
                let _ = snapshot::remove_from(ws, done);
            }
            return Err(e);
        }
    }
    let total: u64 = decl.iter().filter_map(|d| d["frames"].as_u64()).sum::<u64>() - tf * (decl.len() as u64 - 1);
    Ok(json!({
        "files": files.iter().map(|(p, b)| json!({ "path": p, "bytes": b.len() })).collect::<Vec<_>>(),
        "manifest": manifest, "total_frames": total, "duration_s": total as f64 / fps as f64, "starter": starter,
        "next": "write each scene with write_file / edit_file, run inspect_project, then propose_project_patch (the brief is a good rationale); \
                 nothing reaches the real project until the human approves the proposal",
    }))
}

#[cfg(test)]
mod tests {
    #![expect(clippy::disallowed_methods, reason = "tests build fixtures and attack trees in temp dirs")]
    use super::*;

    #[test]
    fn create_write_edit_read_round_trip() {
        let t = tempfile::tempdir().unwrap();
        let ws = t.path();
        let r = create_project(
            ws,
            &json!({ "name": "Aurora", "brief": "12 s vertical promo", "width": 1080, "height": 1920,
                     "scenes": [{"id":"hook","frames":130,"title":"Clean water <anywhere>"},{"id":"product","frames":130},{"id":"cta","frames":130}],
                     "transition_frames": 15 }),
        )
        .unwrap();
        assert_eq!(r["total_frames"], 360);
        assert_eq!(r["manifest"]["transitions"].as_array().unwrap().len(), 2);
        let hook = read_file(ws, false, &json!({"path":"scenes/01-hook.html"})).unwrap();
        assert!(hook["content"].as_str().unwrap().contains("Clean water &lt;anywhere&gt;"));
        assert!(hook["content"].as_str().unwrap().contains("data-mosio-id=\"hook/title\""));
        assert_eq!(create_project(ws, &json!({"name":"x","brief":"b"})).unwrap_err().code, E_ALREADY_RESOLVED);

        assert_eq!(write_file(ws, &Baseline::new(), &json!({"path":"notes.md","content":"a b a"})).unwrap()["created"], true);
        assert_eq!(
            edit_file(ws, &Baseline::new(), &json!({"path":"notes.md","edits":[{"old_text":"a","new_text":"c"}]})).unwrap_err().code,
            E_INVALID_ARGUMENT
        );
        assert!(
            edit_file(
                ws,
                &Baseline::new(),
                &json!({"path":"notes.md","edits":[{"old_text":"a b","new_text":"x"},{"old_text":"nope","new_text":"y"}]})
            )
            .is_err()
        );
        assert_eq!(read_file(ws, false, &json!({"path":"notes.md"})).unwrap()["content"], "a b a", "a failed edit writes nothing");
        edit_file(
            ws,
            &Baseline::new(),
            &json!({"path":"notes.md","edits":[{"old_text":"a b","new_text":"x"},{"old_text":"x a","new_text":"done"}]}),
        )
        .unwrap();
        assert_eq!(read_file(ws, false, &json!({"path":"notes.md"})).unwrap()["content"], "done");
        let l = list_files(ws, &json!({"prefix":"scenes"})).unwrap();
        assert_eq!(l["count"], 3);
    }

    #[cfg(unix)] // plants a symlink or FIFO
    #[test]
    fn paths_stay_inside_and_off_reserved_names() {
        let t = tempfile::tempdir().unwrap();
        for p in ["../x", "/etc/passwd", ".mosio/HEAD", "out/a.mp4", ".codex/config.toml", ".env"] {
            assert!(write_file(t.path(), &Baseline::new(), &json!({"path":p,"content":"x"})).is_err(), "{p} was writable");
        }
        std::os::unix::fs::symlink("/etc", t.path().join("link")).unwrap();
        assert!(write_file(t.path(), &Baseline::new(), &json!({"path":"link/x","content":"x"})).is_err());
        assert!(read_file(t.path(), false, &json!({"path":"link/passwd"})).is_err());
    }

    #[test]
    fn create_project_validates() {
        let t = tempfile::tempdir().unwrap();
        for a in [
            json!({"name":"","brief":"b"}),
            json!({"name":"n","brief":""}),
            json!({"name":"n","brief":"b","width":1081}),
            json!({"name":"n","brief":"b","recipe":"nope"}),
            json!({"name":"n","brief":"b","starter":"nope"}),
            json!({"name":"n","brief":"b","starter":"blank","recipe":"title_cards"}),
            json!({"name":"n","brief":"b","starter":"@mosio/blueprint"}),
            json!({"name":"n","brief":"b","scenes":[{"id":"A","frames":10}]}),
            json!({"name":"n","brief":"b","scenes":[{"id":"a","frames":10},{"id":"a","frames":10}]}),
            json!({"name":"n","brief":"b","scenes":[{"id":"a","frames":10}],"transition_frames":10}),
        ] {
            assert_eq!(create_project(t.path(), &a).unwrap_err().code, E_INVALID_ARGUMENT, "{a}");
        }
        assert!(fsat::Root::open(t.path()).unwrap().file_len("mosio.json").is_none(), "nothing written on a refusal");
    }

    #[test]
    fn create_project_takes_starter_and_its_earlier_name() {
        for (args, want) in [
            (json!({"name":"n","brief":"b","starter":"blank"}), "blank"),
            (json!({"name":"n","brief":"b","recipe":"blank"}), "blank"),
            (json!({"name":"n","brief":"b","starter":"blank","recipe":"blank"}), "blank"),
            (json!({"name":"n","brief":"b"}), "title_cards"),
        ] {
            let t = tempfile::tempdir().unwrap();
            assert_eq!(create_project(t.path(), &args).unwrap()["starter"], want, "{args}");
        }
    }

    #[cfg(unix)] // plants a symlink or FIFO
    #[test]
    fn writes_replace_links_instead_of_following_them() {
        let t = tempfile::tempdir().unwrap();
        let (ws, outside) = (t.path().join("ws"), t.path().join("outside"));
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret"), "host").unwrap();
        // hard link as the target: write_file replaces the entry, edit_file refuses to read it
        std::fs::hard_link(outside.join("secret"), ws.join("h.html")).unwrap();
        assert!(edit_file(&ws, &Baseline::new(), &json!({"path":"h.html","edits":[{"old_text":"host","new_text":"pwn"}]})).is_err());
        write_file(&ws, &Baseline::new(), &json!({"path":"h.html","content":"agent"})).unwrap();
        assert_eq!(std::fs::read_to_string(outside.join("secret")).unwrap(), "host");
        assert_eq!(std::fs::read_to_string(ws.join("h.html")).unwrap(), "agent");
        // symlink as the final component
        std::os::unix::fs::symlink(outside.join("secret"), ws.join("s.html")).unwrap();
        assert!(edit_file(&ws, &Baseline::new(), &json!({"path":"s.html","edits":[{"old_text":"host","new_text":"pwn"}]})).is_err());
        assert!(read_file(&ws, false, &json!({"path":"s.html"})).is_err());
        let _ = write_file(&ws, &Baseline::new(), &json!({"path":"s.html","content":"agent"}));
        assert_eq!(std::fs::read_to_string(outside.join("secret")).unwrap(), "host");
    }

    #[cfg(unix)] // plants a symlink or FIFO
    #[test]
    fn a_directory_swapped_for_a_symlink_mid_write_never_redirects_it() {
        let t = tempfile::tempdir().unwrap();
        let (ws, outside) = (t.path().join("ws"), t.path().join("outside"));
        std::fs::create_dir_all(ws.join("scenes")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, ws.join("link")).unwrap();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (w2, s2) = (ws.clone(), stop.clone());
        let swapper = std::thread::spawn(move || {
            while !s2.load(std::sync::atomic::Ordering::Relaxed) {
                let _ = std::fs::rename(w2.join("scenes"), w2.join("real"));
                let _ = std::fs::rename(w2.join("link"), w2.join("scenes"));
                let _ = std::fs::rename(w2.join("scenes"), w2.join("link"));
                let _ = std::fs::rename(w2.join("real"), w2.join("scenes"));
            }
        });
        for i in 0..400 {
            let _ = write_file(&ws, &Baseline::new(), &json!({"path": format!("scenes/{i}.html"), "content": "x"}));
            let _ =
                edit_file(&ws, &Baseline::new(), &json!({"path": format!("scenes/{i}.html"), "edits": [{"old_text":"x","new_text":"y"}]}));
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        swapper.join().unwrap();
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0, "a write went through the swapped-in symlink");
    }

    #[test]
    fn size_boundaries() {
        let t = tempfile::tempdir().unwrap();
        let ws = t.path();
        std::fs::write(ws.join("max.txt"), "a".repeat(MAX_TEXT)).unwrap();
        std::fs::write(ws.join("over.txt"), "a".repeat(MAX_TEXT + 1)).unwrap();
        assert!(read_file(ws, false, &json!({"path":"max.txt"})).is_ok());
        assert!(read_file(ws, false, &json!({"path":"over.txt"})).is_err());
        assert!(write_file(ws, &Baseline::new(), &json!({"path":"w.txt","content":"a".repeat(MAX_TEXT + 1)})).is_err());
        let r = edit_file(ws, &Baseline::new(), &json!({"path":"max.txt","edits":[{"old_text":"aa","new_text":"aaa"}]}));
        assert!(r.is_err(), "occurs many times");
        std::fs::write(ws.join("grow.txt"), format!("{}X", "a".repeat(MAX_TEXT - 1))).unwrap();
        assert!(
            edit_file(ws, &Baseline::new(), &json!({"path":"grow.txt","edits":[{"old_text":"X","new_text":"YY"}]})).is_err(),
            "growth past the cap"
        );
        assert_eq!(std::fs::metadata(ws.join("grow.txt")).unwrap().len(), MAX_TEXT as u64, "nothing written");
    }

    #[test]
    fn quota_and_ignored_names() {
        let t = tempfile::tempdir().unwrap();
        let ws = t.path();
        let big = std::fs::File::create(ws.join("big.bin")).unwrap();
        big.set_len(WS_MAX_BYTES).unwrap(); // sparse
        drop(big);
        let e = write_file(ws, &Baseline::new(), &json!({"path":"a.html","content":"x"})).unwrap_err();
        assert_eq!(e.code, E_FORBIDDEN, "{e:?}");
        // the same file inherited from the project is not the agent's: it does not count
        let base: Baseline = [("big.bin".to_string(), "d".to_string())].into();
        write_file(ws, &base, &json!({"path":"a.html","content":"x"})).unwrap();
        std::fs::remove_file(ws.join("big.bin")).unwrap();
        for p in ["a.html~", "node_modules/x.js", ".DS_Store", "scenes/.a.html.swp", ".gitattributes", ".npmrc"] {
            assert!(write_file(ws, &Baseline::new(), &json!({"path":p,"content":"x"})).is_err(), "{p} was accepted but is never proposed");
        }
    }

    #[test]
    fn project_reads_skip_state_and_secrets() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(t.path().join(".mosio")).unwrap();
        std::fs::write(t.path().join(".mosio/HEAD"), "x").unwrap();
        std::fs::write(t.path().join(".env"), "KEY=1").unwrap();
        for p in [".mosio/HEAD", ".env", ".tmp-x"] {
            assert!(read_file(t.path(), true, &json!({"path":p})).is_err(), "{p} readable");
        }
    }

    #[test]
    fn create_project_never_overwrites_and_edits_never_interleave() {
        let t = tempfile::tempdir().unwrap();
        let ws = t.path();
        write_file(ws, &Baseline::new(), &json!({"path":"scenes/01-main.html","content":"mine"})).unwrap();
        assert_eq!(create_project(ws, &json!({"name":"n","brief":"b"})).unwrap_err().code, E_ALREADY_RESOLVED);
        assert_eq!(std::fs::read_to_string(ws.join("scenes/01-main.html")).unwrap(), "mine");
        assert!(fsat::Root::open(ws).unwrap().file_len("mosio.json").is_none());
        // 24 parallel edits of one file: every one lands
        let body: String = (0..24).map(|i| format!("<t{i}>")).collect();
        write_file(ws, &Baseline::new(), &json!({"path":"p.html","content":body})).unwrap();
        let hs: Vec<_> = (0..24)
            .map(|i| {
                let ws = ws.to_path_buf();
                std::thread::spawn(move || {
                    edit_file(
                        &ws,
                        &Baseline::new(),
                        &json!({"path":"p.html","edits":[{"old_text":format!("<t{i}>"),"new_text":format!("[{i}]")}]}),
                    )
                })
            })
            .collect();
        for h in hs {
            h.join().unwrap().unwrap();
        }
        let out = std::fs::read_to_string(ws.join("p.html")).unwrap();
        assert!((0..24).all(|i| out.contains(&format!("[{i}]"))), "a parallel edit was lost: {out}");
    }
}
