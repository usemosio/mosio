//! timing.json of a project, read the way the Core reads it (`timing::parse`).

use serde_json::Value;
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

pub const TIMING_FILE: &str = "timing.json";
/// the Core's limits (crates/mosio/src/timing.rs): file size, overrides per scene
pub const TIMING_MAX_BYTES: u64 = 1 << 20;
pub const TIMING_MAX_LABELS: usize = 256;

/// Validate a whole timing.json document by the Core's rules (`timing::parse`). Returns scene -> label -> seconds.
pub fn parse_timing(text: &str) -> Result<HashMap<String, Vec<(String, f64)>>, String> {
    let bad = |why: String| format!("E_TIMING_FORMAT: {TIMING_FILE} {why}");
    let doc: Value = serde_json::from_str(text).map_err(|_| bad("is not JSON".into()))?;
    let Value::Object(doc) = doc else { return Err(bad("is not an object".into())) };
    for k in doc.keys() {
        if k != "schema" && k != "scenes" {
            return Err(bad(format!("has an unknown field {}", serde_json::to_string(k).unwrap_or_default())));
        }
    }
    if doc.get("schema").and_then(Value::as_str) != Some("mosio.timing/1") {
        return Err(bad("is not a mosio.timing/1 document".into()));
    }
    let empty = Value::Object(Default::default());
    let scenes = match doc.get("scenes") {
        None | Some(Value::Null) => &empty,
        Some(s) => s,
    };
    let Value::Object(scenes) = scenes else { return Err(bad("scenes is not an object".into())) };
    let mut out = HashMap::new();
    for (scene, entry) in scenes {
        let Value::Object(entry) = entry else { return Err(bad(format!("scene {scene} is not an object"))) };
        if entry.len() > TIMING_MAX_LABELS {
            return Err(bad(format!("scene {scene} has {} overrides, at most {TIMING_MAX_LABELS}", entry.len())));
        }
        let mut times = Vec::new();
        for (label, v) in entry {
            if !time_label_ok(label) {
                return Err(bad(format!("scene {scene}: bad label {}", serde_json::to_string(label).unwrap_or_default())));
            }
            match v.as_f64() {
                Some(n) if v.is_number() && n.is_finite() && n >= 0.0 => times.push((label.clone(), n)),
                _ => return Err(bad(format!("{scene}/{label} must be a finite number of seconds >= 0"))),
            }
        }
        if !entry.is_empty() {
            out.insert(scene.clone(), times);
        }
    }
    Ok(out)
}

/// `^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$`
fn time_label_ok(l: &str) -> bool {
    let b = l.as_bytes();
    !b.is_empty()
        && b.len() <= 64
        && b[0].is_ascii_alphanumeric()
        && b.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
}

/// A scene's named time point overrides from the project's timing.json, read the way the Core reads it: a symlink is
/// never followed, the file must be a regular file of at most 1 MiB, the whole document is validated. No file or no
/// entry is empty; anything the Core refuses is `E_TIMING_FORMAT` here too.
pub fn read_scene_timing(dir: &Path, scene_id: &str) -> Result<Vec<(String, f64)>, String> {
    let path = dir.join(TIMING_FILE);
    let symlink_msg = format!("E_TIMING_FORMAT: {TIMING_FILE} is a symlink; project files must be regular files");
    #[cfg(unix)]
    let opened = {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&path)
    };
    #[cfg(not(unix))]
    let opened = match std::fs::symlink_metadata(&path) {
        Ok(m) if m.file_type().is_symlink() => return Err(symlink_msg),
        _ => std::fs::File::open(&path),
    };
    let f = match opened {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        #[cfg(unix)]
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => return Err(symlink_msg),
        Err(e) => return Err(io_message(&e, "open", &path)),
    };
    let md = f.metadata().map_err(|e| io_message(&e, "fstat", &path))?;
    if !md.is_file() {
        return Err(format!("E_TIMING_FORMAT: {TIMING_FILE} is not a regular file"));
    }
    if md.len() > TIMING_MAX_BYTES {
        return Err(format!("E_TIMING_FORMAT: {TIMING_FILE} is larger than {TIMING_MAX_BYTES} bytes"));
    }
    let mut buf = Vec::new();
    (&f).take(TIMING_MAX_BYTES + 1).read_to_end(&mut buf).map_err(|e| io_message(&e, "read", &path))?;
    let mut all = parse_timing(&String::from_utf8_lossy(&buf))?;
    Ok(all.remove(scene_id).unwrap_or_default())
}

/// a failed file call as Node words it: `ENOENT: no such file or directory, open '<path>'`
pub fn io_message(e: &std::io::Error, call: &str, path: &Path) -> String {
    let (code, text) = match e.kind() {
        std::io::ErrorKind::NotFound => ("ENOENT", "no such file or directory"),
        std::io::ErrorKind::PermissionDenied => ("EACCES", "permission denied"),
        _ => match e.raw_os_error() {
            Some(21) => ("EISDIR", "illegal operation on a directory"),
            _ => ("EIO", "i/o error"),
        },
    };
    if code == "EISDIR" {
        return format!("{code}: {text}, read");
    }
    format!("{code}: {text}, {call} '{}'", path.display())
}
