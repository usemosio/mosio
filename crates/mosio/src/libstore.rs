//! The optional scene libraries a project declares (`"libraries": ["three@0.187.0"]`) and where they live:
//! `$MOSIO_HOME/lib/<name>@<version>/`, put there by `mosio setup` (npm install) or scripts/bootstrap.sh (checkout),
//! each checked against the SHA-256 in toolchain.lock.json. A declared library that is not there used to surface only
//! inside the page ("Failed to fetch dynamically imported module", a blank canvas); `mosio check` and every command
//! that starts the asset server now stop with E_LIBRARY_MISSING and the command that installs it.

use crate::project::Issue;
use std::path::{Path, PathBuf};

/// What to run to install the libraries, for every message that reports one missing.
pub const INSTALL_HINT: &str =
    "run `mosio setup` (npm install: downloads every pinned library and checks its SHA-256) or scripts/bootstrap.sh in a checkout";

/// The library store next to a lock: `$MOSIO_HOME/lib`, else `<lock dir>/.mosio-home/lib` (the rule of `Env::from_lock`).
pub fn lib_dir(lock_path: &Path) -> PathBuf {
    let repo = lock_path.parent().unwrap_or(Path::new("."));
    std::env::var_os("MOSIO_HOME").map(PathBuf::from).unwrap_or_else(|| repo.join(".mosio-home")).join("lib")
}

/// Whether `/_lib/<spec>/…` is compiled into mosio (mosio-three), so it needs nothing on disk.
fn embedded(spec: &str) -> bool {
    crate::server::EMBEDDED_LIBS.iter().any(|(p, _)| p.split('/').next() == Some(spec))
}

/// Why a declared library cannot be served, or `None` when it can. With a lock that pins this name and version, the
/// pinned file must be there with its SHA-256 (`verify`), else the library directory must exist.
fn problem(spec: &str, lock: Option<&serde_json::Value>, lib_dir: &Path, verify: bool) -> Option<String> {
    if embedded(spec) {
        return None;
    }
    let (name, ver) = spec.split_once('@')?;
    let dir = lib_dir.join(spec);
    let pinned = lock.and_then(|l| l["libraries"].get(name)).filter(|l| l["version"].as_str() == Some(ver));
    let Some(l) = pinned else {
        return (!dir.is_dir()).then(|| format!("{} does not exist", dir.display()));
    };
    let rel = l["file_at"]
        .as_str()
        .map(PathBuf::from)
        .or_else(|| l["file_in_tarball"].as_str().and_then(|f| Path::new(f).file_name()).map(PathBuf::from))?;
    let file = dir.join(rel);
    if !file.is_file() {
        return Some(format!("{} does not exist", file.display()));
    }
    if verify {
        let want = l["file_sha256"].as_str().unwrap_or("");
        match crate::binid::remembered("sha256", &file, || crate::doctor::sha256_file(&file)) {
            Ok(s) if s == want => {}
            Ok(s) => return Some(format!("{} has sha256 {s}, toolchain.lock.json pins {want}", file.display())),
            Err(e) => return Some(format!("{}: {e:#}", file.display())),
        }
    }
    None
}

/// One E_LIBRARY_MISSING issue per declared library that is not installed (or fails its pinned hash).
pub fn issues(libraries: &[String], lock: Option<&serde_json::Value>, lib_dir: &Path, verify: bool) -> Vec<Issue> {
    libraries
        .iter()
        .filter_map(|spec| {
            problem(spec, lock, lib_dir, verify).map(|why| Issue {
                code: "E_LIBRARY_MISSING",
                message: format!("library '{spec}' is declared but not installed: {why}"),
                fix: INSTALL_HINT.into(),
            })
        })
        .collect()
}

/// The same issues for `mosio check`: the lock is found the way a render finds it; without one there is nothing to
/// compare against (doctor reports a missing toolchain), so nothing is reported.
pub fn check_issues(libraries: &[String], lock_path: Option<&Path>) -> Vec<Issue> {
    let Some(lp) = lock_path else { return vec![] };
    let lock = std::fs::read_to_string(lp).ok().and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok());
    issues(libraries, lock.as_ref(), &lib_dir(lp), true)
}

/// Before a page loads: the libraries the project at `dir` declares must be in `lib_dir`. Read from mosio.json
/// directly, since the asset server is started for projects and for scratch pages alike (no mosio.json: nothing to do).
pub fn require(dir: &Path, lib_dir: &Path) -> anyhow::Result<()> {
    let Ok(text) = std::fs::read_to_string(dir.join("mosio.json")) else { return Ok(()) };
    let Ok(m) = serde_json::from_str::<serde_json::Value>(&text) else { return Ok(()) };
    let libs: Vec<String> =
        m["libraries"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
    match issues(&libs, None, lib_dir, false).into_iter().next() {
        Some(i) => anyhow::bail!("{}: {} ({})", i.code, i.message, i.fix),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn lock() -> serde_json::Value {
        json!({ "libraries": {
            "three": { "version": "0.187.0", "file_at": "build/three.module.js",
                       "file_sha256": "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824" },
            "gsap": { "version": "3.15.1", "file_in_tarball": "package/dist/gsap.min.js", "file_sha256": "x" }
        }})
    }

    #[test]
    fn a_declared_library_that_is_not_installed_is_e_library_missing_with_the_install_command() {
        let t = tempfile::tempdir().unwrap();
        let i = issues(&["three@0.187.0".into()], Some(&lock()), t.path(), true);
        assert_eq!(i.len(), 1);
        assert_eq!(i[0].code, "E_LIBRARY_MISSING");
        assert!(i[0].message.contains("three@0.187.0"), "{}", i[0].message);
        assert!(i[0].fix.contains("mosio setup"));
    }

    #[test]
    fn an_installed_library_with_the_pinned_hash_passes_and_a_different_file_does_not() {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("three@0.187.0/build/three.module.js");
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, "hello").unwrap(); // sha256("hello") is the pinned value above
        assert!(issues(&["three@0.187.0".into()], Some(&lock()), t.path(), true).is_empty());
        std::fs::write(&f, "tampered").unwrap();
        let i = issues(&["three@0.187.0".into()], Some(&lock()), t.path(), true);
        assert_eq!(i.len(), 1);
        assert!(i[0].message.contains("sha256"), "{}", i[0].message);
    }

    #[test]
    fn the_embedded_adapter_needs_nothing_on_disk() {
        let t = tempfile::tempdir().unwrap();
        assert!(issues(&["mosio-three@0.1.0".into()], Some(&lock()), t.path(), true).is_empty());
    }

    #[test]
    fn a_library_the_lock_does_not_pin_only_needs_its_directory() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(issues(&["other@1.0.0".into()], Some(&lock()), t.path(), true).len(), 1);
        std::fs::create_dir_all(t.path().join("other@1.0.0")).unwrap();
        assert!(issues(&["other@1.0.0".into()], Some(&lock()), t.path(), true).is_empty());
    }

    #[test]
    fn the_asset_server_refuses_a_project_whose_library_is_missing() {
        let p = tempfile::tempdir().unwrap();
        let lib = tempfile::tempdir().unwrap();
        std::fs::write(p.path().join("mosio.json"), r#"{"libraries":["gsap@3.15.1","mosio-three@0.1.0"]}"#).unwrap();
        let e = crate::server::AssetServer::start(p.path(), lib.path(), Default::default(), &Default::default()).err().unwrap();
        assert!(format!("{e:#}").starts_with("E_LIBRARY_MISSING: library 'gsap@3.15.1'"), "{e:#}");
        std::fs::create_dir_all(lib.path().join("gsap@3.15.1")).unwrap();
        std::fs::write(lib.path().join("gsap@3.15.1/gsap.min.js"), "x").unwrap();
        assert!(crate::server::AssetServer::start(p.path(), lib.path(), Default::default(), &Default::default()).is_ok());
    }
}
