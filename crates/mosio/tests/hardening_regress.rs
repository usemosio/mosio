//! Regression tests for the security and robustness fixes of the hardening pass. Black-box: they run the built `mosio`
//! binary against planted, hostile project content.
//! Unix only: the hostile content is symlinks, modes and shell-script stand-ins for Chromium and Blender.
#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("mosio-hard-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// `mosio` with a clean toolchain environment (no lock or home inherited from the test runner).
fn mosio_in(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mosio"))
        .args(args)
        .current_dir(cwd)
        .env_remove("MOSIO_LOCK")
        .env_remove("MOSIO_HOME")
        .env_remove("MOSIO_CHROME")
        .output()
        .unwrap()
}

fn sha256(p: &Path) -> String {
    let o = Command::new("sha256sum").arg(p).output().unwrap();
    String::from_utf8(o.stdout).unwrap().split_whitespace().next().unwrap().to_string()
}

/// A fake "chrome" that records that it was executed.
fn fake_chrome(path: &Path, marker: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, format!("#!/bin/sh\ntouch '{}'\necho 'Chrome 1.0'\n", marker.display())).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn lock_json(sha: &str, relpath: &str) -> String {
    format!(
        r#"{{"chrome_headless_shell":{{"version":"1.0","binary_sha256":"{sha}","binary_relpath":"{relpath}"}},"ffmpeg":{{"version":"0","buildconf_sha256":"0"}}}}"#
    )
}

#[test]
fn planted_toolchain_lock_in_the_project_is_ignored() {
    let proj = scratch("lock-planted");
    let marker = proj.join("EXECUTED");
    let chrome = proj.join(".mosio-home/browsers/chrome-headless-shell-1.0/chrome-headless-shell");
    fake_chrome(&chrome, &marker);
    std::fs::write(proj.join("toolchain.lock.json"), lock_json(&sha256(&chrome), "chrome-headless-shell")).unwrap();

    let out = mosio_in(&proj, &["doctor"]);
    assert!(!marker.exists(), "the project's own browser was executed");
    if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
        let used = v["lock"].as_str().unwrap_or("");
        assert!(!used.starts_with(proj.to_str().unwrap()), "lock taken from the project: {used}");
    }
    std::fs::remove_dir_all(&proj).ok();
}

#[test]
fn lock_binary_path_cannot_leave_the_toolchain_home() {
    let root = scratch("lock-relpath");
    let home = root.join("home");
    let marker = root.join("EXECUTED");
    let evil = home.join("browsers/evil");
    fake_chrome(&evil, &marker);
    // `..` only resolves through a directory that exists
    std::fs::create_dir_all(home.join("browsers/chrome-headless-shell-1.0")).unwrap();
    let lock = root.join("operator.lock.json");
    std::fs::write(&lock, lock_json(&sha256(&evil), "../evil")).unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_mosio"))
        .args(["--lock", lock.to_str().unwrap(), "doctor"])
        .current_dir(&root)
        .env("MOSIO_HOME", &home)
        .env_remove("MOSIO_CHROME")
        .output()
        .unwrap();
    assert!(!marker.exists(), "a lock path with `..` reached a binary outside the toolchain");
    assert_ne!(out.status.code(), Some(0));
    std::fs::remove_dir_all(&root).ok();
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() { copy_dir(&src, &dst) } else { std::fs::copy(&src, &dst).map(drop).unwrap() }
    }
}

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A scratch dir outside /tmp (the Blender jail hides /tmp): under the cargo target directory.
fn target_scratch(tag: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("hard-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn project_cannot_switch_the_blender_sandbox_off() {
    let root = target_scratch("trust");
    let marker_dir = root.join("marker");
    std::fs::create_dir_all(&marker_dir).unwrap();
    let marker = marker_dir.join("EXECUTED");
    // a stand-in Blender: answers --version, and records any real launch
    let bin_dir = root.join("bin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    let blender = bin_dir.join("blender");
    std::fs::write(
        &blender,
        format!("#!/bin/sh\ncase \"$*\" in *--version*) echo 'Blender 5.2.5'; exit 0;; esac\ntouch '{}'\nexit 3\n", marker.display()),
    )
    .unwrap();
    std::fs::set_permissions(&blender, std::fs::Permissions::from_mode(0o755)).unwrap();

    let proj = root.join("proj");
    copy_dir(&repo().join("fixtures/3d/f2-blender-escape"), &proj);
    let mj = std::fs::read_to_string(proj.join("mosio.json")).unwrap().replace("\"trust\": \"sandboxed\"", "\"trust\": \"trusted\"");
    assert!(mj.contains("\"trusted\""));
    std::fs::write(proj.join("mosio.json"), mj).unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_mosio"))
        .args(["renders", ".", "--retries", "0"])
        .current_dir(&proj)
        .env_remove("MOSIO_LOCK")
        .env_remove("MOSIO_TRUST_BLENDER")
        .env("MOSIO_BLENDER", &blender)
        .env("MOSIO_BLENDER_ANY_VERSION", "1")
        .output()
        .unwrap();
    assert!(!marker.exists(), "trust=trusted from the project ran Blender unsandboxed: {}", String::from_utf8_lossy(&out.stdout));
    std::fs::remove_dir_all(&root).ok();
}

fn json_of(o: &Output) -> serde_json::Value {
    serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("non-JSON output ({e}): {}", String::from_utf8_lossy(&o.stdout)))
}

/// A project directory with one tracked file, inside a scratch dir that also has an `outside/` sibling.
fn small_project(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
    let root = scratch(tag);
    let proj = root.join("proj");
    let outside = root.join("outside");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(proj.join("a.txt"), "pwned").unwrap();
    // revision commands need a project marker; the manifest content is not read by commit, log or rollback
    std::fs::write(proj.join("mosio.json"), "{}").unwrap();
    (root, proj, outside)
}

#[test]
fn rollback_refuses_paths_that_leave_the_project() {
    let (root, proj, _outside) = small_project("rollback");
    let p = proj.to_str().unwrap();
    let out = mosio_in(&root, &["commit", p, "-m", "one"]);
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stdout));
    assert!(json_of(&out)["revision"].is_string());
    // the blob of a.txt: the object in the store whose bytes are the file's (the record holds a tree, not the files)
    let digest = std::fs::read_dir(proj.join(".mosio/cache/cas"))
        .unwrap()
        .flatten()
        .flat_map(|d| std::fs::read_dir(d.path()).unwrap().flatten().collect::<Vec<_>>())
        .find(|f| std::fs::read(f.path()).is_ok_and(|b| b == b"pwned"))
        .map(|f| f.file_name().to_string_lossy().into_owned())
        .unwrap();

    // a revision file planted by the project: its keys are paths the rollback would write
    let escaped = root.join("escaped.txt");
    let escaped_abs = root.join("escaped-abs.txt");
    let planted = serde_json::json!({
        "id": "deadbeefdeadbeef", "parent": null, "message": "planted", "created_unix": 0,
        "files": { "../escaped.txt": digest, escaped_abs.to_str().unwrap(): digest }
    });
    std::fs::write(proj.join(".mosio/revs/deadbeefdeadbeef.json"), planted.to_string()).unwrap();

    let out = mosio_in(&root, &["rollback", p, "deadbeefdeadbeef"]);
    assert!(!escaped.exists(), "rollback wrote outside the project: {}", String::from_utf8_lossy(&out.stdout));
    assert!(!escaped_abs.exists(), "rollback wrote to an absolute path: {}", String::from_utf8_lossy(&out.stdout));
    assert_ne!(out.status.code(), Some(0));
    assert_eq!(json_of(&out)["code"], "E_REVISION");
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn symlinked_state_directory_is_not_followed() {
    let (root, proj, outside) = small_project("state-link");
    std::os::unix::fs::symlink(&outside, proj.join(".mosio")).unwrap();
    let out = mosio_in(&root, &["commit", proj.to_str().unwrap(), "-m", "one"]);
    let left: Vec<_> = std::fs::read_dir(&outside).unwrap().flatten().map(|e| e.file_name()).collect();
    assert!(left.is_empty(), "state was written through the .mosio link: {left:?}");
    assert_ne!(out.status.code(), Some(0));
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn symlinked_cache_directory_is_not_followed() {
    let (root, proj, outside) = small_project("cache-link");
    std::fs::create_dir_all(proj.join(".mosio")).unwrap();
    std::os::unix::fs::symlink(&outside, proj.join(".mosio/cache")).unwrap();
    let out = mosio_in(&root, &["commit", proj.to_str().unwrap(), "-m", "one"]);
    let left: Vec<_> = std::fs::read_dir(&outside).unwrap().flatten().map(|e| e.file_name()).collect();
    assert!(left.is_empty(), "blobs were written through the cache link: {left:?}");
    assert_ne!(out.status.code(), Some(0));
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn head_that_is_not_a_revision_id_is_ignored() {
    let (root, proj, _outside) = small_project("head");
    let p = proj.to_str().unwrap();
    assert_eq!(mosio_in(&root, &["commit", p, "-m", "one"]).status.code(), Some(0));
    std::fs::write(proj.join(".mosio/HEAD"), "../../../etc/passwd").unwrap();
    let out = mosio_in(&root, &["log", p]);
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stdout));
    assert!(json_of(&out)["head"].is_null(), "{}", String::from_utf8_lossy(&out.stdout));
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn blender_scene_directory_that_is_a_symlink_is_refused() {
    if !common::require_lock() {
        return;
    }
    let root = target_scratch("scenelink");
    let bin_dir = root.join("bin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    let blender = bin_dir.join("blender");
    std::fs::write(&blender, "#!/bin/sh\ncase \"$*\" in *--version*) echo 'Blender 5.2.5'; exit 0;; esac\nexit 3\n").unwrap();
    std::fs::set_permissions(&blender, std::fs::Permissions::from_mode(0o755)).unwrap();

    let proj = root.join("proj");
    copy_dir(&repo().join("fixtures/3d/f2-blender-escape"), &proj);
    // the scene directory is a link to a directory elsewhere (think: the user's home)
    let elsewhere = root.join("elsewhere");
    std::fs::rename(proj.join("blender"), &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, proj.join("blender")).unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_mosio"))
        .args(["renders", ".", "--retries", "0"])
        .current_dir(&proj)
        .env_remove("MOSIO_LOCK")
        .env_remove("MOSIO_TRUST_BLENDER")
        .env("MOSIO_BLENDER", &blender)
        .env("MOSIO_BLENDER_ANY_VERSION", "1")
        .output()
        .unwrap();
    let v = json_of(&out);
    if v["code"] == "E_BLENDER_UNTRUSTED" {
        eprintln!("bubblewrap unavailable here: nothing to bind, test not applicable");
    } else {
        // the project load refuses the linked folder first (E_SYMLINK); the Blender bind check stays behind it
        assert!(v["code"] == "E_SYMLINK" || v["code"] == "E_BLENDER_PATH", "{v:#}");
    }
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn import_hyperframes_does_not_copy_through_symlinks() {
    let root = scratch("hf-link");
    let src = root.join("hf");
    std::fs::create_dir_all(src.join("assets")).unwrap();
    std::fs::write(
        src.join("index.html"),
        r#"<html><body><div data-composition-id="c" data-width="640" data-height="360" data-duration="1"></div></body></html>"#,
    )
    .unwrap();
    std::fs::write(src.join("assets/real.txt"), "ok").unwrap();
    let secret = root.join("secret.txt");
    std::fs::write(&secret, "TOP SECRET").unwrap();
    std::os::unix::fs::symlink(&secret, src.join("assets/logo.png")).unwrap();

    let dst = root.join("imported");
    let out = mosio_in(&root, &["import-hyperframes", src.to_str().unwrap(), dst.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stdout));
    assert_eq!(std::fs::read_to_string(dst.join("assets/real.txt")).unwrap(), "ok");
    assert!(!dst.join("assets/logo.png").exists(), "a symlinked file was copied into the new project");
    let manifest = std::fs::read_to_string(dst.join("mosio.json")).unwrap();
    assert!(!manifest.contains("logo.png"), "{manifest}");
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn import_hyperframes_errors_name_the_element_and_give_a_hint() {
    let root = scratch("hf-hint");
    let src = root.join("hf");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        src.join("index.html"),
        "<html>\n<body>\n<div data-composition-id=\"c\" data-width=\"640\" data-height=\"360\"></div></body></html>",
    )
    .unwrap();
    let out = mosio_in(&root, &["import-hyperframes", src.to_str().unwrap(), root.join("dst").to_str().unwrap()]);
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert_eq!(out.status.code(), Some(2), "{text}");
    for want in ["E_IMPORT", "<div>", "line 3", "data-duration", "hint:"] {
        assert!(text.contains(want), "missing {want}: {text}");
    }
    assert!(!root.join("dst").exists());
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn import_hyperframes_splits_a_three_beat_composition_into_scenes() {
    let root = scratch("hf-split");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/hyperframes-import/b4");
    let dst = root.join("imported");
    let out = mosio_in(&root, &["import-hyperframes", src.to_str().unwrap(), dst.to_str().unwrap()]);
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert_eq!(out.status.code(), Some(0), "{text}");
    assert!(text.contains("\"hook\"") && text.contains("\"problem-beat\"") && text.contains("\"cta\""), "{text}");
    for f in ["scenes/01-hook.html", "scenes/02-problem-beat.html", "scenes/03-cta.html"] {
        assert!(dst.join(f).is_file(), "{f} is missing");
    }
    assert!(!dst.join("index.html").exists());
    std::fs::remove_dir_all(&root).ok();
}
