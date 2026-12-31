//! `mosio render` and a stand-in for the mnext program: what mosio hands it and what it passes on.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A project of one scene that shows `assets/a.woff2`, and `mnext`, a script that runs `body` with `$out` set to its
/// `--out` file.
/// What the stand-in answers to `mnext gl-info`: mosio asks it before a render for which a card is named.
const GL_INFO: &str = r#"[ "$1" = gl-info ] && { echo '{"webgl": "gpu", "renderer": "Iris", "adapters": []}'; exit 0; }"#;

fn project(body: &str) -> (tempfile::TempDir, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("p");
    std::fs::create_dir_all(p.join("assets")).unwrap();
    std::fs::write(
        p.join("mosio.json"),
        r#"{"mosio": 1, "name": "t", "width": 64, "height": 64, "fps": 30, "scenes": [{"id": "a", "src": "a.html", "frames": 3}], "assets": ["assets/a.woff2"]}"#,
    )
    .unwrap();
    std::fs::write(p.join("a.html"), "<!doctype html><html><body></body></html>").unwrap();
    std::fs::write(p.join("assets/a.woff2"), "font").unwrap();
    let bin = d.path().join("mnext");
    std::fs::write(&bin, format!("#!/bin/sh\n{GL_INFO}\nout=$4\n{body}\n")).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    (d, p)
}

fn render(p: &Path, env: &[(&str, &str)]) -> Output {
    render_with(p, env, &[])
}

fn render_with(p: &Path, env: &[(&str, &str)], more: &[&str]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_mosio"));
    // what a machine sets for its own renders must not decide this one (CI sets a quality mnext leaves to Chromium)
    for k in [
        "MOSIO_ENGINE",
        "MOSIO_DAEMON",
        "MOSIO_QUALITY",
        "MOSIO_CAPTURE",
        "MOSIO_WORKERS",
        "MNEXT_GL",
        "MNEXT_GL_DEVICE",
        "MNEXT_GL_ADAPTER",
        "MNEXT_GL_INFO",
    ] {
        c.env_remove(k);
    }
    c.env("MOSIO_LOCK", Path::new(env!("CARGO_MANIFEST_DIR")).join("../../toolchain.lock.json"));
    c.args(["render", "--no-cache"]).arg(p).arg("-o").arg(p.join("out/v.mp4")).args(more);
    // no browser here: what mnext does not render stops with Chromium's error
    c.env("MOSIO_HOME", p.join("home")).env("MOSIO_MNEXT", p.with_file_name("mnext")).envs(env.iter().copied()).output().unwrap()
}

#[test]
fn mnext_gets_its_gl_settings_and_what_it_says_of_them_is_passed_on() {
    let (_d, p) = project(
        r#"echo "gl renderer: $MNEXT_GL_DEVICE $MNEXT_GL_ADAPTER ${OPENAI_API_KEY:-no key}" >&2; echo video > "$out"
echo '{"rendered": true, "frames": 3, "scene_stats": [{"webgl": "gpu", "webgl_renderer": "Iris"}]}'"#,
    );
    let env = [("MNEXT_GL_DEVICE", "gpu"), ("MNEXT_GL_ADAPTER", "nvidia"), ("OPENAI_API_KEY", "sk-not-real")];
    let line = "gl renderer: gpu nvidia no key";
    let o = render(&p, &env);
    let (out, err) = (String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert!(o.status.success(), "{out}{err}");
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["execution"]["renderer"]["webgl_renderer"], "Iris");
    assert!(!err.contains("gl renderer"), "only when asked for: {err}");
    let o = render(&p, &[&env[..], &[("MNEXT_GL_INFO", "1")]].concat());
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success() && err.lines().any(|l| l == line), "{err}");
}

#[test]
fn the_gl_option_wins_over_the_environment() {
    let (_d, p) =
        project(r#"echo "device $MNEXT_GL_DEVICE" >&2; echo video > "$out"; echo '{"rendered": true, "frames": 3, "scene_stats": []}'"#);
    let env = [("MNEXT_GL_DEVICE", "gpu"), ("MNEXT_GL_INFO", "1")];
    for (more, want) in [(&[][..], "device gpu"), (&["--gl", "cpu"], "device cpu"), (&["--gl", "auto"], "device auto")] {
        let o = render_with(&p, &env, more);
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(o.status.success() && err.lines().any(|l| l == want), "{want}: {err}");
    }
}

#[test]
fn a_missing_project_file_is_named_when_mnext_gives_the_video_up() {
    let (_d, p) = project(r#"echo '{"rendered": false, "unsupported": ["scene a: missing file: /assets/a.woff2"]}'; exit 3"#);
    std::fs::remove_file(p.join("assets/a.woff2")).unwrap();
    let o = render(&p, &[]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(!o.status.success(), "there is no browser");
    assert!(err.contains("the project does not have assets/a.woff2") && !err.contains("nothing is wrong"), "{err}");
}
