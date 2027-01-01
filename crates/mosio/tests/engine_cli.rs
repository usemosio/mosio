//! `mosio render` and a stand-in for the mnext program: what mosio hands it and what it passes on.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// What the stand-in answers to `mnext gl-info`: mosio asks it before a render for which a card is named.
const GL_INFO: &str = r#"here=$(dirname "$0")
card=$(cat "$here/card" 2>/dev/null || echo Iris)
[ "$1" = gl-info ] && { echo '{"webgl": "gpu", "renderer": "'"$card"'", "adapters": []}'; exit 0; }"#;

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

/// Two scenes with a transition between them and sound, and a stand-in that does with `--units` what mnext does: it says
/// in `made` (beside it) what it had to make, takes the rest from have.json, and looks at the frames the transition blends.
fn units_project() -> (tempfile::TempDir, PathBuf) {
    let (d, p) = project(
        r#"[ -e "$2/refuse" ] && { echo '{"rendered": false, "unsupported": ["scene a: css x"]}'; exit 3; }
made=""; units=""; prev=""
for a in "$@"; do [ "$prev" = --units ] && units=$a; prev=$a; done
mp4() { { printf '\000\000\000\030ftypisom'; echo "$1"; } > "$2"; }
# one frame of 64x64 BGRA after the other
frames() { for k in $2; do head -c 16384 /dev/zero | tr '\0' "$k" > "$1/$k.bgra"; done; }
if [ -n "$units" ]; then
  have=$(cat "$units/have.json"); scenes=$(echo "$have" | sed 's/.*"scenes":{\([^}]*\)}.*/\1/')
  for s in a b; do
    case "$scenes" in *"\"$s\":\"/"*) continue;; esac
    made="$made $s"; mkdir -p "$units/$s"; mp4 "$s" "$units/$s/video.mp4"
    [ $s = a ] && frames "$units/a" "7 8 9" || frames "$units/b" "0 1 2"
  done
  case "$have" in *'"transitions":{"a":"/'*) ;; *)
    made="$made a>b"; mp4 next "$units/a/next.mp4"
    for f in a/7 a/8 a/9 b/0 b/1 b/2; do
      [ "$(tr -d "${f#*/}" < "$units/$f.bgra" | wc -c)" -eq 0 ] && [ "$(wc -c < "$units/$f.bgra")" -eq 16384 ] || { echo "no frame $f" >&2; exit 4; }
    done;;
  esac
  case "$have" in *'"sound":"/'*) ;; *) made="$made sound"; lufs='"audio_lufs": -20.5,'; mp4 sound "$units/sound.m4a";; esac
fi
b='{"reused": true}'
case "$made" in *" b"*) b='{"webgl": "gpu", "webgl_renderer": "'"$card"'"}';; esac
echo "$made" > "$here/made"; echo video > "$out"
echo '{"rendered": true, "frames": 17, '"$lufs"' "scene_stats": [{"webgl": "none"}, '"$b"']}'"#,
    );
    std::fs::write(
        p.join("mosio.json"),
        r#"{"mosio": 1, "name": "t", "width": 64, "height": 64, "fps": 30, "assets": ["m.wav"],
 "scenes": [{"id": "a", "src": "a.html", "frames": 10}, {"id": "b", "src": "b.html", "frames": 10}],
 "transitions": [{"from": "a", "to": "b", "kind": "crossfade", "frames": 3}], "audio": [{"id": "m", "src": "m.wav"}]}"#,
    )
    .unwrap();
    std::fs::write(p.join("b.html"), "<!doctype html><html><body>b</body></html>").unwrap();
    std::fs::write(p.join("m.wav"), "a sound").unwrap();
    (d, p)
}

/// Renders with the cache: what the stand-in had to make, and the result.
fn render_cached(p: &Path, options: &[&str]) -> (String, serde_json::Value) {
    let made = p.with_file_name("made");
    let _ = std::fs::remove_file(&made);
    let o = units_command(p, options).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(!String::from_utf8_lossy(&o.stderr).contains("W_CACHE_STORE"), "{}", String::from_utf8_lossy(&o.stderr));
    (std::fs::read_to_string(made).unwrap().trim().into(), serde_json::from_slice(&o.stdout).unwrap())
}

fn units_command(p: &Path, options: &[&str]) -> Command {
    let given = command(p, "../out/v.mp4", &[]);
    let mut c = Command::new(given.get_program());
    for (k, v) in given.get_envs() {
        match v {
            Some(v) => c.env(k, v),
            None => c.env_remove(k),
        };
    }
    c.args(given.get_args().filter(|a| *a != "--no-cache")).args(["--engine", "mnext"]).args(options);
    c
}

fn status(v: &serde_json::Value) -> Vec<(String, String)> {
    let of = |s: &serde_json::Value, k: &str| s[k].as_str().unwrap().to_string();
    v["segments"].as_array().unwrap().iter().map(|s| (of(s, "id"), of(s, "status"))).collect()
}

#[test]
fn only_what_changed_is_made_again_by_mnext() {
    let (_d, p) = units_project();
    let all = "a b a>b sound";
    let (made, v) = render_cached(&p, &[]);
    assert_eq!(made, all);
    let of = |a: &str, t: &str, b: &str| {
        [("body:a", a), ("transition:a>b", t), ("body:b", b)].map(|(i, s)| (i.to_string(), s.to_string())).to_vec()
    };
    assert_eq!(status(&v), of("miss", "miss", "miss"));
    assert_eq!((&v["segments_total"], &v["segments_reused"], &v["frames_rendered"]), (&3.into(), &0.into(), &17.into()));
    assert!(v["cache_bytes"].as_u64().unwrap() > 0);

    let (made, v) = render_cached(&p, &[]);
    assert_eq!((made.as_str(), status(&v)), ("", of("hit", "hit", "hit")));
    assert_eq!((&v["segments_reused"], &v["frames_rendered"], &v["frames_reused"]), (&3.into(), &0.into(), &17.into()));
    // what the cache knows of the pieces is in the result as if they had been made
    assert_eq!(v["execution"]["renderer"]["webgl_renderer"], "Iris");
    assert_eq!(v["execution"]["stats"]["audio_lufs"], -20.5);

    // the transition needs the frames of the scene that did not change (the stand-in looks at every byte of them)
    std::fs::write(p.join("a.html"), "<!doctype html><html><body>other</body></html>").unwrap();
    let (made, v) = render_cached(&p, &[]);
    assert_eq!((made.as_str(), status(&v)), ("a a>b", of("miss", "miss", "hit")));
    assert!(v["segments"][0]["reason"].as_str().unwrap().contains("a.html changed"), "{v}");
    std::fs::write(p.join("m.wav"), "another sound").unwrap();
    assert_eq!(render_cached(&p, &[]).0, "sound");

    // WebGL that another card drew is drawn again, with the transition it is in
    std::fs::write(p.with_file_name("card"), "Arc").unwrap();
    let (made, v) = render_cached(&p, &[]);
    assert_eq!((made.as_str(), status(&v)), ("b a>b", of("hit", "miss", "miss")));
    assert_eq!(render_cached(&p, &[]).0, "");

    // another program makes everything again, --fresh too; --no-cache neither reads nor writes
    assert_eq!(render_cached(&p, &["--fresh"]).0, all);
    let (made, v) = render_cached(&p, &["--no-cache"]);
    assert_eq!((made.as_str(), status(&v)), ("", of("miss", "miss", "miss")), "no units are asked for");
    let bin = p.with_file_name("mnext");
    let was = std::fs::read(&bin).unwrap();
    std::fs::write(&bin, [&was[..], b"# another build\n"].concat()).unwrap();
    assert_eq!(render_cached(&p, &[]).0, all);
    std::fs::write(&bin, was).unwrap();
    assert_eq!(render_cached(&p, &[]).0, "", "the entries of the first one are still there");
    let other = p.with_file_name("other cache");
    let dir = ["--cache-dir", other.to_str().unwrap()];
    assert_eq!(render_cached(&p, &dir).0, all);
    assert_eq!(render_cached(&p, &dir).0, "");
}

#[test]
fn a_scene_mnext_refuses_stays_refused_and_damaged_entries_are_made_again() {
    let (_d, p) = units_project();
    render_cached(&p, &[]);
    let entries = || walk(&p.join(".mosio/cache/ac")).len();
    let before = entries();
    std::fs::write(p.join("a.html"), "<!doctype html><html><body>new</body></html>").unwrap();
    std::fs::write(p.join("refuse"), "").unwrap();
    for _ in 0..2 {
        let o = units_command(&p, &[]).output().unwrap();
        let err = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        assert!(!o.status.success() && err.contains("E_ENGINE_REFUSED") && err.contains("scene a: css x"), "{err}");
    }
    assert_eq!(entries(), before, "nothing of a refused render is kept");
    std::fs::remove_file(p.join("refuse")).unwrap();
    assert_eq!(render_cached(&p, &[]).0, "a a>b");
    // the frames of scene b are gone: it is drawn again when a transition needs them, and not before
    for f in walk(&p.join(".mosio/cache/cas")).iter().filter(|f| std::fs::read(f).unwrap().starts_with(&[0x28, 0xb5, 0x2f, 0xfd])) {
        std::fs::remove_file(f).unwrap();
    }
    assert_eq!(render_cached(&p, &[]).0, "");
    std::fs::write(p.join("a.html"), "<!doctype html><html><body>newer</body></html>").unwrap();
    assert_eq!(render_cached(&p, &[]).0, "a b a>b");
    for f in walk(&p.join(".mosio/cache/cas")).iter().filter(|f| std::fs::read(f).unwrap().get(4..8) == Some(b"ftyp")) {
        std::fs::write(f, "cut").unwrap();
    }
    assert_eq!(render_cached(&p, &[]).0, "a b a>b sound");
}

fn walk(d: &Path) -> Vec<PathBuf> {
    let all = std::fs::read_dir(d).into_iter().flatten().map(|e| e.unwrap().path());
    all.flat_map(|f| if f.is_dir() { walk(&f) } else { vec![f] }).collect()
}
