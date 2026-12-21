//! Identities of external binaries (the pinned Chromium's sha256, the FFmpeg build id), remembered per version of the
//! file, so a command does not hash a 200 MB browser and run FFmpeg twice before it starts: about 0.3 s of a 0.5 s
//! cached re-render on Linux, more on Windows.
//!
//! An entry holds the file's canonical path and its stat identity (device, inode, size, mtime and ctime in ns on Unix;
//! size, mtime and creation time on Windows). Writing, replacing or touching the file changes that identity and the
//! value is computed again; ctime cannot be set back by a user tool. The store is one small JSON file in the user
//! cache directory. It only saves time: an unreadable or unwritable store never fails a command, and
//! `MOSIO_NO_BINID_CACHE=1` turns it off.

use anyhow::Result;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

/// `compute()` for `file`, or the value remembered for this exact version of the file.
pub fn remembered(kind: &str, file: &Path, compute: impl FnOnce() -> Result<String>) -> Result<String> {
    remembered_in(store_path().as_deref(), kind, file, compute)
}

fn remembered_in(store: Option<&Path>, kind: &str, file: &Path, compute: impl FnOnce() -> Result<String>) -> Result<String> {
    let (Some(store), Some((path, stat))) = (store, identity(file)) else { return compute() };
    let slot = format!("{kind} {path}");
    let mut all = read(store);
    if let Some(e) = all.get(&slot)
        && e["stat"].as_str() == Some(stat.as_str())
        && let Some(v) = e["value"].as_str()
    {
        return Ok(v.to_string());
    }
    let v = compute()?;
    all.insert(slot, json!({ "stat": stat, "value": v }));
    write(store, &all);
    Ok(v)
}

/// The canonical path and stat identity of `file` as one string: equal strings mean the same version of the file.
pub fn file_identity(file: &Path) -> Option<String> {
    identity(file).map(|(p, s)| format!("{p}\n{s}"))
}

/// The canonical path and the stat identity of `file`; None where the platform gives no reliable one.
fn identity(file: &Path) -> Option<(String, String)> {
    let canon = std::fs::canonicalize(file).ok()?;
    let m = std::fs::metadata(&canon).ok()?;
    if !m.is_file() {
        return None;
    }
    Some((canon.to_string_lossy().into_owned(), stat_key(&m)?))
}

#[cfg(unix)]
fn stat_key(m: &std::fs::Metadata) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    Some(format!("{}:{}:{}:{}.{}:{}.{}", m.dev(), m.ino(), m.size(), m.mtime(), m.mtime_nsec(), m.ctime(), m.ctime_nsec()))
}

#[cfg(windows)]
fn stat_key(m: &std::fs::Metadata) -> Option<String> {
    let ns = |t: std::io::Result<std::time::SystemTime>| t.ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_nanos());
    Some(format!("{}:{}:{}", m.len(), ns(m.modified())?, ns(m.created())?))
}

#[cfg(not(any(unix, windows)))]
fn stat_key(_: &std::fs::Metadata) -> Option<String> {
    None
}

fn store_path() -> Option<PathBuf> {
    if std::env::var_os("MOSIO_NO_BINID_CACHE").is_some_and(|v| v == "1") {
        return None;
    }
    let non_empty = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = if cfg!(windows) {
        non_empty("LOCALAPPDATA")?
    } else {
        non_empty("XDG_CACHE_HOME").filter(|p| p.is_absolute()).or_else(|| non_empty("HOME").map(|h| h.join(".cache")))?
    };
    Some(base.join("mosio").join("binary-ids.json"))
}

fn read(store: &Path) -> Map<String, Value> {
    std::fs::read(store)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

/// Replace the store atomically (a temporary file renamed over it); concurrent writers may drop each other's entry,
/// which only costs a recomputation.
fn write(store: &Path, all: &Map<String, Value>) {
    let Some(dir) = store.parent() else { return };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let Ok(tmp) = tempfile::NamedTempFile::new_in(dir) else { return };
    if std::fs::write(tmp.path(), Value::Object(all.clone()).to_string()).is_ok() {
        let _ = tmp.persist(store);
    }
}

/// The `ffmpeg` that `Command::new("ffmpeg")` runs, when its identity stands for its build: a native executable named
/// ffmpeg found on PATH. A shell-script wrapper or a launcher under another name (a snap's /usr/bin/snap) may run a
/// different FFmpeg without changing, so it is not remembered.
pub fn ffmpeg_binary() -> Option<PathBuf> {
    let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let found = std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(name)).find(|p| p.is_file())?;
    let canon = std::fs::canonicalize(&found).ok()?;
    if !canon.file_name()?.to_string_lossy().to_ascii_lowercase().starts_with("ffmpeg") {
        return None;
    }
    let mut head = [0u8; 2];
    use std::io::Read;
    std::fs::File::open(&canon).ok()?.read_exact(&mut head).ok()?;
    (&head != b"#!").then_some(canon)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_remembered_until_the_file_changes() {
        let d = tempfile::tempdir().unwrap();
        let store = d.path().join("ids.json");
        let f = d.path().join("tool");
        std::fs::write(&f, b"one").unwrap();
        let n = std::cell::Cell::new(0);
        let get = || {
            remembered_in(Some(&store), "t", &f, || {
                n.set(n.get() + 1);
                Ok(std::fs::read_to_string(&f).unwrap())
            })
            .unwrap()
        };
        assert_eq!(get(), "one");
        assert_eq!(get(), "one");
        assert_eq!(n.get(), 1, "the second call is answered from the store");
        // a rewrite of the same size: ctime (and mtime) move, so the value is computed again
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&f, b"two").unwrap();
        assert_eq!(get(), "two");
        assert_eq!(n.get(), 2);
        // a replacement by rename (new inode)
        let g = d.path().join("tool.new");
        std::fs::write(&g, b"three").unwrap();
        std::fs::rename(&g, &f).unwrap();
        assert_eq!(get(), "three");
        assert_eq!(n.get(), 3);
        // another kind of value for the same file is kept apart
        assert_eq!(remembered_in(Some(&store), "u", &f, || Ok("other".into())).unwrap(), "other");
        assert_eq!(get(), "three");
        assert_eq!(n.get(), 3);
    }

    #[test]
    fn a_broken_store_only_costs_a_recomputation() {
        let d = tempfile::tempdir().unwrap();
        let store = d.path().join("sub/ids.json");
        let f = d.path().join("tool");
        std::fs::write(&f, b"x").unwrap();
        std::fs::create_dir_all(d.path().join("sub")).unwrap();
        std::fs::write(&store, b"{not json").unwrap();
        assert_eq!(remembered_in(Some(&store), "t", &f, || Ok("v".into())).unwrap(), "v");
        assert_eq!(remembered_in(Some(&store), "t", &f, || Ok("w".into())).unwrap(), "v", "the store was rewritten");
        assert!(remembered_in(Some(&store), "t", &d.path().join("missing"), || anyhow::bail!("E_X")).is_err(), "errors pass through");
        // no store (turned off, or no cache directory): always computed
        assert_eq!(remembered_in(None, "t", &f, || Ok("z".into())).unwrap(), "z");
    }
}
