//! `mosio fix` through the real binary against a local web server standing in for the internet (`MOSIO_FETCH_LOCAL=1`
//! lets it fetch loopback): pinned libraries, a Google-Fonts-style stylesheet with its font, an image, a relative path,
//! a manifest made from scene files, idempotence (nothing downloaded twice), and a refused URL.

mod common;

use serde_json::Value;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A server that answers `/s.css` (naming `/f.woff2`), `/f.woff2`, `/p.png` and 404 for the rest; counts requests.
fn server() -> (String, Arc<AtomicUsize>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let counter = counter.clone();
            std::thread::spawn(move || {
                let mut s = s;
                let mut buf = [0u8; 2048];
                let n = s.read(&mut buf).unwrap_or(0);
                let line = String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or_default().to_string();
                counter.fetch_add(1, Ordering::SeqCst);
                let (status, ctype, body): (&str, &str, Vec<u8>) = if line.contains(" /s.css") {
                    ("200 OK", "text/css", b"@font-face{font-family:X;src:url(/f.woff2) format('woff2')}".to_vec())
                } else if line.contains(" /f.woff2") {
                    ("200 OK", "font/woff2", vec![1, 2, 3, 4])
                } else if line.contains(" /p.png") {
                    ("200 OK", "image/png", vec![137, 80, 78, 71])
                // an ES module graph as jsDelivr `+esm` and esm.sh serve it: relative, root-relative and cyclic imports
                } else if line.contains(" /m/entry.js") {
                    ("200 OK", "application/javascript", br#"import{b as x}from"./b.js";export*from"/m/c.js";export const a=x;"#.to_vec())
                } else if line.contains(" /m/b.js") {
                    ("200 OK", "application/javascript", b"import \"./entry.js\";export const b=2;".to_vec())
                } else if line.contains(" /m/c.js") {
                    ("200 OK", "text/javascript", b"export const c=3;".to_vec())
                // a classic (UMD) library whose text looks like an import: loaded as a plain script, it is not followed
                } else if line.contains(" /u.js") {
                    ("200 OK", "application/javascript", b"var s='import x from \"./nope.js\"';window.U=1;".to_vec())
                } else {
                    ("404 Not Found", "text/plain", b"no".to_vec())
                };
                let _ =
                    write!(s, "HTTP/1.1 {status}\r\ncontent-type: {ctype}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
                let _ = s.write_all(&body);
            });
        }
    });
    (base, hits)
}

fn project(tag: &str, scene: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("mosio-fix-cli-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("scenes")).unwrap();
    std::fs::create_dir_all(d.join("assets")).unwrap();
    std::fs::write(d.join("assets/x.svg"), "<svg xmlns=\"http://www.w3.org/2000/svg\"/>").unwrap();
    std::fs::write(d.join("scenes/01-a.html"), scene).unwrap();
    d
}

fn fix(dir: &Path) -> (i32, Value, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_mosio"))
        .args(["fix", dir.to_str().unwrap()])
        .env("MOSIO_FETCH_LOCAL", "1")
        .env_remove("MOSIO_LOCK")
        .env_remove("MOSIO_HOME")
        .output()
        .unwrap();
    let v = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("non-JSON ({e}): {}", String::from_utf8_lossy(&out.stdout)));
    (out.status.code().unwrap(), v, String::from_utf8_lossy(&out.stderr).into_owned())
}

#[test]
fn plain_scene_files_become_a_renderable_project_and_a_second_run_changes_nothing() {
    let (base, hits) = server();
    let scene = format!(
        r#"<link rel="stylesheet" href="{base}/s.css"><script src="https://cdn.jsdelivr.net/npm/gsap@3.12.5/dist/gsap.min.js"></script>
<img src="{base}/p.png"><img src="../assets/x.svg"><script>gsap.to("img",{{x:1}})</script>"#
    );
    let dir = project("plain", &scene);
    let (code, v, _) = fix(&dir);
    assert_eq!(code, 0, "{v:#}");
    assert_eq!(v["changed"], true, "{v:#}");
    let m: Value = serde_json::from_slice(&std::fs::read(dir.join("mosio.json")).unwrap()).unwrap();
    assert_eq!(m["scenes"][0]["src"], "scenes/01-a.html", "{m:#}");
    assert_eq!(m["libraries"][0], "gsap@3.15.1", "{m:#}");
    let html = std::fs::read_to_string(dir.join("scenes/01-a.html")).unwrap();
    assert!(html.contains("/_lib/gsap@3.15.1/gsap.min.js") && !html.contains("jsdelivr") && !html.contains(&base), "{html}");
    assert!(html.contains(r#"src="/assets/x.svg""#), "{html}");
    let ext: Vec<String> =
        std::fs::read_dir(dir.join("assets/ext")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(ext.len(), 4, "the stylesheet, its font, the image and PINS.json: {ext:?}");
    let css = ext.iter().find(|n| n.ends_with(".css")).unwrap();
    let css = std::fs::read_to_string(dir.join("assets/ext").join(css)).unwrap();
    assert!(css.contains("url(/assets/ext/") && !css.contains("/f.woff2"), "the sheet points at the stored font: {css}");
    for a in m["assets"].as_array().unwrap() {
        assert!(dir.join(a.as_str().unwrap()).is_file(), "{a}");
    }
    assert!(m["assets"].as_array().unwrap().iter().any(|a| a == "assets/x.svg"), "{m:#}");

    let before = hits.load(Ordering::SeqCst);
    let snapshot = std::fs::read(dir.join("scenes/01-a.html")).unwrap();
    let (code, v, err) = fix(&dir);
    assert_eq!(code, 0, "{v:#}");
    assert_eq!(v["changed"], false, "{v:#}");
    assert!(err.is_empty(), "nothing to warn about: {err}");
    assert_eq!(hits.load(Ordering::SeqCst), before, "nothing is downloaded twice");
    assert_eq!(std::fs::read(dir.join("scenes/01-a.html")).unwrap(), snapshot);
}

#[test]
fn any_library_from_any_cdn_is_pinned_with_its_module_imports_and_loads_offline() {
    let (base, hits) = server();
    let scene = format!(
        r#"<script type="importmap">{{"imports":{{"lib":"{base}/m/c.js","dir/":"{base}/m/"}}}}</script>
<script src="{base}/u.js"></script>
<script type="module">import {{ a }} from "{base}/m/entry.js"; import {{ c }} from "lib"; window.A = a + c;</script>"#
    );
    let dir = project("esm", &scene);
    let (code, v, _) = fix(&dir);
    assert_eq!(code, 0, "{v:#}");
    let html = std::fs::read_to_string(dir.join("scenes/01-a.html")).unwrap();
    // every file URL now names the project's copy; a prefix mapping names a folder and is left for the check
    assert_eq!(html.matches(&base).count(), 1, "{html}");
    assert!(html.contains(&format!(r#""dir/":"{base}/m/""#)), "{html}");
    let pins: Value = serde_json::from_slice(&std::fs::read(dir.join("assets/ext/PINS.json")).unwrap()).unwrap();
    let pinned = pins.as_object().unwrap();
    assert_eq!(pinned.len(), 4, "u.js, entry.js and the two modules it imports: {pins:#}");
    assert!(!pinned.keys().any(|u| u.contains("nope")), "a classic script's text is not followed: {pins:#}");
    let path_of = |u: &str| pins[format!("{base}{u}")]["path"].as_str().unwrap().to_string();
    for (url, pin) in pinned {
        let bytes = std::fs::read(dir.join(pin["path"].as_str().unwrap())).unwrap();
        let sha: String = <sha2::Sha256 as sha2::Digest>::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(pin["sha256"].as_str().unwrap(), sha, "{url}");
        assert_eq!(pin["bytes"].as_u64().unwrap() as usize, bytes.len(), "{url}");
    }
    let entry = std::fs::read_to_string(dir.join(path_of("/m/entry.js"))).unwrap();
    assert!(
        entry.contains(&format!("/{}", path_of("/m/b.js")))
            && entry.contains(&format!("/{}", path_of("/m/c.js")))
            && !entry.contains("./b.js"),
        "the module imports the stored copies: {entry}"
    );
    let b = std::fs::read_to_string(dir.join(path_of("/m/b.js"))).unwrap();
    assert!(b.contains(&format!("/{}", path_of("/m/entry.js"))), "a cycle resolves to the same copy: {b}");
    assert!(html.contains(&format!("/{}", path_of("/m/entry.js"))) && html.contains(&format!("\"/{}\"", path_of("/m/c.js"))), "{html}");
    // declared, and the pin file is not an asset
    let m: Value = serde_json::from_slice(&std::fs::read(dir.join("mosio.json")).unwrap()).unwrap();
    let assets: Vec<&str> = m["assets"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(assets.contains(&path_of("/m/c.js").as_str()) && !assets.contains(&"assets/ext/PINS.json"), "{m:#}");
    // a second run downloads nothing and changes nothing
    let before = hits.load(Ordering::SeqCst);
    let (_, again, _) = fix(&dir);
    assert_eq!(again["changed"], false, "{again:#}");
    assert_eq!(hits.load(Ordering::SeqCst), before);
}

#[test]
fn a_url_that_cannot_be_fetched_is_e_fetch_naming_it() {
    let (base, _) = server();
    let dir = project("refused", &format!(r#"<img src="{base}/missing.png">"#));
    let (code, v, _) = fix(&dir);
    assert_ne!(code, 0);
    let text = v.to_string();
    assert!(v["code"] == "E_FETCH" && text.contains("missing.png"), "{text}");
}

#[test]
fn a_private_address_is_refused_unless_the_test_switch_is_on() {
    let dir = project("ssrf", r#"<img src="http://127.0.0.1:9/x.png">"#);
    let out =
        Command::new(env!("CARGO_BIN_EXE_mosio")).args(["fix", dir.to_str().unwrap()]).env_remove("MOSIO_FETCH_LOCAL").output().unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(v["code"] == "E_FETCH" && v.to_string().contains("not a public"), "{v:#}");
}

#[test]
fn check_reports_what_was_changed_with_a_code_and_a_fix_line() {
    let dir = project("report", r#"<h1>Hi</h1><script>gsap.timeline()</script>"#);
    let out = Command::new(env!("CARGO_BIN_EXE_mosio"))
        .args(["check", dir.to_str().unwrap()])
        .env_remove("MOSIO_LOCK")
        .env_remove("MOSIO_HOME")
        .output()
        .unwrap();
    let v: Value =
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("non-JSON ({e}): {}", String::from_utf8_lossy(&out.stdout)));
    let warnings = v["reports"][0]["warnings"].as_array().unwrap();
    for code in ["W_NORMALIZED_MANIFEST", "W_NORMALIZED_LIBRARIES"] {
        let w = warnings.iter().find(|w| w["code"] == code).unwrap_or_else(|| panic!("{code} missing: {v:#}"));
        assert!(!w["fix"].as_str().unwrap().is_empty(), "{w}");
    }
    assert!(dir.join("mosio.json").is_file(), "check fixed the project first");
    let again = Command::new(env!("CARGO_BIN_EXE_mosio"))
        .args(["check", dir.to_str().unwrap()])
        .env_remove("MOSIO_LOCK")
        .env_remove("MOSIO_HOME")
        .output()
        .unwrap();
    assert!(!String::from_utf8_lossy(&again.stdout).contains("W_NORMALIZED"), "a second run has nothing to report");
}
