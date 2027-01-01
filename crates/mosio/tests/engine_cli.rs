//! `mosio render` and a stand-in for the mnext program: what mosio hands it and what it passes on.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// What the stand-in answers to `mnext gl-info`: mosio asks it before a render for which a card is named.
const GL_INFO: &str = r#"[ "$1" = gl-info ] && { echo '{"webgl": "gpu", "renderer": "Iris", "adapters": []}'; exit 0; }"#;

/// A project of one scene that shows `assets/a.woff2`, and `mnext`, a script that runs `body` with `$out` set to its
/// `--out` file.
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
    command(p, "out/v.mp4", env).output().unwrap()
}

fn command(p: &Path, out: &str, env: &[(&str, &str)]) -> Command {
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
    c.args(["render", "--no-cache"]).arg(p).arg("-o").arg(p.join(out));
    // no browser here: what mnext does not render stops with Chromium's error
    c.env("MOSIO_HOME", p.join("home")).env("MOSIO_MNEXT", p.with_file_name("mnext")).envs(env.iter().copied());
    c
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
fn a_missing_project_file_is_named_when_mnext_gives_the_video_up() {
    let (_d, p) = project(r#"echo '{"rendered": false, "unsupported": ["scene a: missing file: /assets/a.woff2"]}'; exit 3"#);
    std::fs::remove_file(p.join("assets/a.woff2")).unwrap();
    let o = render(&p, &[]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(!o.status.success(), "there is no browser");
    assert!(err.contains("the project does not have assets/a.woff2") && !err.contains("nothing is wrong"), "{err}");
}

#[test]
fn a_render_takes_away_the_folder_of_one_that_was_killed_and_leaves_that_of_one_that_runs() {
    use std::os::unix::process::CommandExt;
    // a render that begins while `slow` is there draws on until `go` is
    let (_d, p) = project(
        r#"echo parts > "$out.parts"; if [ -e "$2/slow" ]; then until [ -e "$2/go" ]; do sleep 0.05; done; fi
echo video > "$out"; echo '{"rendered": true, "frames": 3}'"#,
    );
    std::fs::write(p.join("slow"), "").unwrap();
    let out = p.join("out");
    let folders = || {
        let names = std::fs::read_dir(&out).into_iter().flatten().map(|e| e.unwrap().file_name().into_string().unwrap());
        names.filter(|n| n.starts_with(".tmp-mosio-mnext-")).collect::<Vec<_>>()
    };
    // the folder a render that was just started works in, once mnext writes there
    let start = |name: &str, known: &[String]| {
        let mut c = command(&p, name, &[]);
        let mut child = c.process_group(0).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
        let began = std::time::Instant::now();
        let mut new = None;
        while new.is_none() && began.elapsed().as_secs() < 60 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            new = folders().into_iter().find(|f| !known.contains(f) && out.join(f).join("video.mp4.parts").exists());
        }
        if new.is_none() {
            child.kill().unwrap();
            child.wait().unwrap();
        }
        (child, new.unwrap_or_else(|| panic!("{name} did not start")))
    };
    let (mut running, kept) = start("out/slow.mp4", &[]);
    let (mut killed, left) = start("out/killed.mp4", std::slice::from_ref(&kept));
    // kill -9 to mosio and to the stand-in, which is in a group of its own: nobody is left to clean up
    killed.kill().unwrap();
    killed.wait().unwrap();
    let ps = Command::new("ps").args(["-axww", "-o", "pid=", "-o", "args="]).output().unwrap();
    for l in String::from_utf8_lossy(&ps.stdout).lines().filter(|l| l.contains(&left)) {
        // (it may have ended by itself by now)
        let _ = Command::new("kill").args(["-KILL", l.split_whitespace().next().unwrap()]).output();
    }
    let mut both = vec![kept.clone(), left];
    both.sort();
    let mut now = folders();
    now.sort();
    assert_eq!(now, both, "the killed render could not take its folder away");

    std::fs::remove_file(p.join("slow")).unwrap();
    let o = render(&p, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(folders(), [kept], "the killed render's folder goes, the running one's stays");
    std::fs::write(p.join("go"), "").unwrap();
    assert!(running.wait().unwrap().success(), "the render that was running ends as if nothing had happened");
    assert!(out.join("slow.mp4").is_file() && folders().is_empty());
}
