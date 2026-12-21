use super::fonts;
use super::local::{self, BASE, BASE_CSS, DOC, LOCK, Lock, LockFile};
use super::remote::{self, Cloud, Gate, PullOpts};
use crate::login::Http;
use crate::safefs::Root;
use mosio_tools::kit;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

pub(super) const KIT: &str = "---\nmosio_kit: 1\nname: Kopi Senja\nkind: brand\ncolors: { background: \"#1a1410\", primary: \"#e8a33d\", accent: \"#7bd389\" }\nfonts: { heading: Space Grotesk, body: Noto Sans }\nmotion: tenang\n---\n\n# Kopi Senja\n\n## Tentang\nKopi susu dari Bandung.\n\n## Gaya bicara\nHangat dan santai.\n";

pub(super) fn project() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let manifest = json!({ "mosio": 1, "name": "t", "width": 360, "height": 640, "fps": 30,
        "scenes": [{ "id": "a", "src": "scenes/a.html", "frames": 30 }] });
    std::fs::write(d.path().join("mosio.json"), serde_json::to_string_pretty(&manifest).unwrap()).unwrap();
    std::fs::create_dir_all(d.path().join("scenes")).unwrap();
    std::fs::write(
        d.path().join("scenes/a.html"),
        "<html><head><link rel=\"stylesheet\" href=\"/shared/base.css\"></head><body></body></html>",
    )
    .unwrap();
    d
}

fn lock(sha: &str) -> Lock {
    Lock {
        format: kit::FORMAT.into(),
        kit_id: Some("kit_0123456789abcdef".into()),
        name: "Kopi Senja".into(),
        revision: Some(4),
        issuer: Some("http://127.0.0.1/api/auth".into()),
        pulled_at: "2026-12-15T00:00:00.000Z".into(),
        document_sha256: sha.into(),
        proposed_sha256: None,
        source: None,
        files: vec![LockFile { path: "logo.png".into(), sha256: "ab".repeat(32), bytes: 3 }],
        fonts: vec![],
    }
}

pub(super) fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

#[test]
fn the_lock_reads_back_what_was_written_and_refuses_another_format() {
    let d = project();
    let root = Root::open(d.path()).unwrap();
    assert_eq!(local::read_lock(&root).unwrap(), None);
    let l = lock(&local::sha256_hex(KIT.as_bytes()));
    local::write_lock(&root, &l).unwrap();
    assert_eq!(local::read_lock(&root).unwrap(), Some(l));
    let text = std::fs::read_to_string(d.path().join(LOCK)).unwrap();
    for k in ["format", "kit_id", "name", "revision", "issuer", "pulled_at", "document_sha256", "files"] {
        assert!(text.contains(&format!("\"{k}\"")), "{k} in {text}");
    }
    write(d.path(), LOCK, &text.replace(kit::FORMAT, "mosio.kit@9"));
    assert!(local::read_lock(&root).unwrap_err().to_string().starts_with("E_KIT_LOCK"));
    write(d.path(), LOCK, "{");
    assert!(local::read_lock(&root).unwrap_err().to_string().starts_with("E_KIT_LOCK"));
}

#[test]
fn status_tells_none_unlinked_clean_and_modified_with_the_changed_sections() {
    let d = project();
    let root = Root::open(d.path()).unwrap();
    let state = |root: &Root| local::status_value(&local::local_state(root).unwrap());
    assert_eq!(state(&root)["state"], "none");
    write(d.path(), DOC, KIT);
    assert_eq!(state(&root)["state"], "unlinked");
    write(d.path(), BASE, KIT);
    local::write_lock(&root, &lock(&local::sha256_hex(KIT.as_bytes()))).unwrap();
    let v = state(&root);
    assert_eq!((v["state"].as_str(), v["revision"].as_u64()), (Some("clean"), Some(4)));
    assert_eq!(v["changes"], json!([]));
    write(d.path(), DOC, &KIT.replace("Hangat dan santai.", "Hangat, kalimat pendek.").replace("#e8a33d", "#ff0000"));
    let v = state(&root);
    assert_eq!(v["state"], "modified");
    assert_eq!(v["changes"], json!(["~ colors", "~ ## Gaya bicara"]));
    // an edited base is no base: still modified, but which sections is unknown
    write(d.path(), BASE, "---\nname: X\n---\n");
    let v = state(&root);
    assert_eq!((v["state"].as_str(), v["changes"].is_null()), (Some("modified"), true));
    std::fs::remove_file(d.path().join(DOC)).unwrap();
    assert_eq!(state(&root)["state"], "missing");
}

#[test]
fn apply_writes_the_theme_once_declares_base_css_and_keeps_the_projects_rules() {
    let d = project();
    let root = Root::open(d.path()).unwrap();
    write(d.path(), DOC, KIT);
    write(d.path(), BASE_CSS, "body { margin: 0 }\n");
    let first = local::apply_in(&root).unwrap().unwrap();
    assert_eq!((first["changed"].as_bool(), first["declared"].as_bool()), (Some(true), Some(true)));
    let codes = |v: &Value| -> Vec<String> {
        v["warnings"].as_array().unwrap().iter().filter_map(|w| w["code"].as_str().map(str::to_string)).collect()
    };
    assert_eq!(codes(&first), ["W_KIT_FONT_MISSING"], "the scene links base.css; the two bundled fonts are not in the project");
    let css = std::fs::read_to_string(d.path().join(BASE_CSS)).unwrap();
    assert!(
        css.starts_with("/* mosio-kit:start Kopi Senja */") && css.contains("--utama: #e8a33d") && css.contains("--tempo: 1.25"),
        "{css}"
    );
    assert!(css.ends_with("body { margin: 0 }\n"), "{css}");
    let manifest: Value = serde_json::from_str(&std::fs::read_to_string(d.path().join("mosio.json")).unwrap()).unwrap();
    assert_eq!(manifest["shared"], json!([BASE_CSS]));
    let mtime = |p: &str| std::fs::metadata(d.path().join(p)).unwrap().modified().unwrap();
    let (css_t, json_t) = (mtime(BASE_CSS), mtime("mosio.json"));
    let again = local::apply_in(&root).unwrap().unwrap();
    assert_eq!((again["changed"].as_bool(), again["declared"].as_bool()), (Some(false), Some(false)));
    assert_eq!(std::fs::read_to_string(d.path().join(BASE_CSS)).unwrap(), css, "idempotent");
    assert_eq!((mtime(BASE_CSS), mtime("mosio.json")), (css_t, json_t), "nothing rewritten");
    // the lock's revision goes into the marker; a new colour replaces the block in place
    local::write_lock(&root, &lock("00")).unwrap();
    write(d.path(), DOC, &KIT.replace("#e8a33d", "#112233"));
    local::apply_in(&root).unwrap().unwrap();
    let css2 = std::fs::read_to_string(d.path().join(BASE_CSS)).unwrap();
    assert!(css2.starts_with("/* mosio-kit:start Kopi Senja r4 */") && css2.contains("#112233") && !css2.contains("#e8a33d"), "{css2}");
    assert_eq!(css2.matches(kit::CSS_START).count(), 1);
    // no colours: nothing to write; a scene without the link is warned about
    write(d.path(), DOC, "---\nname: Polos\n---\n");
    assert!(local::apply_in(&root).unwrap().is_none());
    write(d.path(), "scenes/a.html", "<html></html>");
    write(d.path(), DOC, &KIT.replace("Space Grotesk", "Lora"));
    let w = local::apply_in(&root).unwrap().unwrap();
    assert_eq!(codes(&w), ["W_KIT_NOT_LINKED", "W_KIT_FONT_IMPORT", "W_KIT_FONT_MISSING"]);
}

#[test]
fn a_new_project_links_base_css_and_takes_its_colours_from_the_kit_variables() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("p");
    crate::cli::init_cmd(&dir, Some("Demo"), 360, 640, 30, 1, false).unwrap();
    let scene = std::fs::read_to_string(dir.join("scenes/main.html")).unwrap();
    assert!(scene.contains("<link rel=\"stylesheet\" href=\"/shared/base.css\">"), "{scene}");
    assert!(scene.contains("var(--latar, #0b0b0f)") && scene.contains("var(--teks, #f5f5f7)"), "{scene}");
    assert!(dir.join(BASE_CSS).is_file(), "a neutral shared/base.css exists before any Kit is used");
    let root = Root::open(&dir).unwrap();
    write(&dir, DOC, KIT);
    let v = local::apply_in(&root).unwrap().unwrap();
    assert_eq!((v["scenes_linked"].as_u64(), v["scenes"].as_u64()), (Some(1), Some(1)), "{v}");
    assert!(!v["warnings"].as_array().unwrap().iter().any(|w| w["code"] == "W_KIT_NOT_LINKED"), "{v}");
    let css = std::fs::read_to_string(dir.join(BASE_CSS)).unwrap();
    assert!(css.contains("--latar: #1a1410") && css.contains("--teks:"), "the Kit's variables are what the scene reads: {css}");
    let manifest: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("mosio.json")).unwrap()).unwrap();
    assert_eq!(manifest["shared"], json!([BASE_CSS]), "declared once");
}

#[test]
fn a_kit_with_only_a_primary_colour_gets_a_theme_derived_from_it() {
    let d = project();
    let root = Root::open(d.path()).unwrap();
    write(d.path(), DOC, "---\nmosio_kit: 1\nname: Solo\ncolors: { primary: \"#e8a33d\" }\n---\n");
    let v = local::apply_in(&root).unwrap().expect("a primary colour is enough for a theme");
    assert_eq!(v["applied"], json!(true), "{v}");
    let css = std::fs::read_to_string(d.path().join(BASE_CSS)).unwrap();
    assert!(css.contains("--utama: #e8a33d") && css.contains("--latar: #15212e") && css.contains("--teks: #"), "{css}");
    // the document itself is not rewritten, and an explicit background still wins
    assert!(!std::fs::read_to_string(d.path().join(DOC)).unwrap().contains("background"));
    write(d.path(), DOC, "---\nmosio_kit: 1\nname: Solo\ncolors: { primary: \"#e8a33d\", background: \"#101010\" }\n---\n");
    local::apply_in(&root).unwrap().unwrap();
    assert!(std::fs::read_to_string(d.path().join(BASE_CSS)).unwrap().contains("--latar: #101010"));
}

#[test]
fn a_font_held_in_the_project_is_imported_locally_declared_and_not_downloaded_again() {
    let d = project();
    let root = Root::open(d.path()).unwrap();
    let kit = KIT.replace("Space Grotesk", "Lora").replace("Noto Sans", "Lora");
    write(d.path(), DOC, &kit);
    write(
        d.path(),
        "assets/kit/fonts/lora.css",
        "@font-face { font-family: 'Lora'; src: url(/assets/kit/fonts/lora/400.woff2) format('woff2'); }\n",
    );
    write(d.path(), "assets/kit/fonts/lora/400.woff2", "wOF2....");
    let v = local::apply_in(&root).unwrap().unwrap();
    assert_eq!(v["warnings"], json!([]), "{v}");
    let css = std::fs::read_to_string(d.path().join(BASE_CSS)).unwrap();
    assert!(css.contains("@import url(\"/assets/kit/fonts/lora.css\");") && !css.contains("googleapis"), "{css}");
    let manifest: Value = serde_json::from_str(&std::fs::read_to_string(d.path().join("mosio.json")).unwrap()).unwrap();
    assert_eq!(manifest["assets"], json!(["assets/kit/fonts/lora.css", "assets/kit/fonts/lora/400.woff2"]));
    assert_eq!(manifest["shared"], json!([BASE_CSS]));
    let again = local::apply_in(&root).unwrap().unwrap();
    assert_eq!(again["changed"], json!(false), "nothing to rewrite the second time: {again}");
    // the files the lock lists are there and intact: nothing is downloaded (an agent would be needed to try)
    let core = local::parse(&kit, DOC).unwrap().core();
    let mut l = lock(&local::sha256_hex(kit.as_bytes()));
    l.fonts = ["lora.css", "lora/400.woff2"]
        .map(|f| {
            let b = std::fs::read(d.path().join("assets/kit/fonts").join(f)).unwrap();
            LockFile { path: format!("fonts/{f}"), sha256: local::sha256_hex(&b), bytes: b.len() as u64 }
        })
        .to_vec();
    let mut held = Some(l);
    let report = fonts::bring(&root, &core, &mut held).unwrap();
    assert_eq!(report, fonts::Report::default());
}

#[test]
fn an_old_lock_without_fonts_still_reads_and_a_font_less_lock_does_not_write_the_key() {
    let d = project();
    let root = Root::open(d.path()).unwrap();
    let l = lock("00");
    local::write_lock(&root, &l).unwrap();
    let text = std::fs::read_to_string(d.path().join(LOCK)).unwrap();
    assert!(!text.contains("\"fonts\""), "{text}");
    assert_eq!(local::read_lock(&root).unwrap(), Some(l));
}

#[test]
fn only_a_person_at_a_terminal_saves_a_revision() {
    assert_eq!(remote::gate(true, true, false), Gate::Ask);
    assert_eq!(remote::gate(true, true, true), Gate::Apply);
    for (i, o) in [(false, true), (true, false), (false, false)] {
        assert_eq!(remote::gate(i, o, false), Gate::Suggest);
        assert_eq!(remote::gate(i, o, true), Gate::Suggest, "--yes does not turn an agent's push into a revision");
    }
    for a in ["y", "Y\n", " yes ", "YES"] {
        assert!(remote::confirmed(a), "{a:?}");
    }
    for a in ["", "\n", "n", "no", "yep", "ya"] {
        assert!(!remote::confirmed(a), "{a:?}");
    }
}

#[test]
fn the_push_body_is_the_contracts() {
    assert_eq!(
        remote::push_body(4, "doc", " Warna baru ", true),
        json!({ "base_rev": 4, "document": "doc", "reason": "Warna baru", "apply": true })
    );
    assert_eq!(remote::push_body(4, "doc", "", false), json!({ "base_rev": 4, "document": "doc", "apply": false }));
}

#[test]
fn kit_file_paths_stay_under_assets_kit() {
    assert_eq!(local::file_path("logo.png").unwrap(), Path::new("assets/kit/logo.png"));
    assert_eq!(local::file_path("fonts/Brand Sans.woff2").unwrap(), Path::new("assets/kit/fonts/Brand Sans.woff2"));
    for bad in ["", "../x", "a/../../b", "/etc/passwd", ".hidden", "a//b", "a\\b", "c:x"] {
        assert!(local::file_path(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn a_diff_shows_changed_keys_and_lines_with_context() {
    let a = kit::parse(KIT).unwrap();
    let b = kit::parse(&KIT.replace("motion: tenang", "motion: enerjik").replace("Hangat dan santai.", "Hangat.")).unwrap();
    let t = super::diff_text(&kit::diff(&a, &b), false);
    assert!(t.contains("front matter: motion\n- motion: \"tenang\"\n+ motion: \"enerjik\"\n"), "{t}");
    assert!(t.contains("## Gaya bicara (changed)\n  ## Gaya bicara\n- Hangat dan santai.\n+ Hangat.\n"), "{t}");
    assert!(!t.contains('\x1b'));
    assert!(super::diff_text(&kit::diff(&a, &b), true).contains("\x1b[32m+ Hangat.\x1b[0m"));
}

// ------------------------------------------------------------------------------------------------- mock cloud

#[derive(Debug, Clone)]
pub(super) struct Seen {
    pub(super) method: String,
    pub(super) path: String,
    pub(super) headers: Vec<(String, String)>,
    pub(super) body: Vec<u8>,
}

/// A mock of Mosio Cloud and its storage on 127.0.0.1: one request per connection, answered by `reply`.
pub(super) fn serve(reply: impl Fn(&Seen, &str) -> (u16, Vec<u8>) + Send + 'static) -> (String, Arc<Mutex<Vec<Seen>>>) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (log, me) = (seen.clone(), base.clone());
    std::thread::spawn(move || {
        for c in l.incoming() {
            let Ok(mut c) = c else { continue };
            let mut r = BufReader::new(c.try_clone().unwrap());
            let mut line = String::new();
            r.read_line(&mut line).unwrap();
            let mut parts = line.split_whitespace();
            let (method, path) = (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string());
            let mut headers = Vec::new();
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap() <= 2 {
                    break;
                }
                if let Some((k, v)) = h.trim_end().split_once(':') {
                    headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
                }
            }
            let len = headers.iter().find(|(k, _)| k == "content-length").and_then(|(_, v)| v.parse::<usize>().ok()).unwrap_or(0);
            let mut body = vec![0u8; len];
            r.read_exact(&mut body).unwrap();
            let s = Seen { method, path, headers, body };
            let (code, data) = reply(&s, &me);
            log.lock().unwrap().push(s);
            let head = format!(
                "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                data.len()
            );
            let _ = c.write_all(head.as_bytes()).and_then(|()| c.write_all(&data));
        }
    });
    (base, seen)
}

const LOGO: &[u8] = b"\x89PNG fake logo";

fn kit_answer(me: &str, rev: u64, doc: &str) -> Vec<u8> {
    json!({
        "kit": { "id": "kit_0123456789abcdef", "name": "Kopi Senja", "kind": "brand", "is_default": true, "head_rev": 5, "pending": 1 },
        "revision": { "n": rev, "via": "dashboard", "reason": "", "summary": [] },
        "document": doc,
        "files": [{ "path": "logo.png", "sha256": local::sha256_hex(LOGO), "url": format!("{me}/store/logo.png?sig=secret"),
                    "content_type": "image/png", "bytes": LOGO.len() }],
    })
    .to_string()
    .into_bytes()
}

pub(super) fn cloud(base: &str) -> Cloud {
    Cloud::new(Http::new(), base.to_string(), format!("{base}/api/auth"), "tok-secret".into())
}

#[test]
fn pull_writes_the_document_files_lock_and_theme_and_guards_local_edits() {
    let head = KIT.replace("Kopi susu dari Bandung.", "Kopi susu dan roti dari Bandung.");
    let (r4, r5) = (KIT.to_string(), head.clone());
    let (base, seen) = serve(move |s, me| match (s.method.as_str(), s.path.as_str()) {
        ("GET", "/v1/kits/default") | ("GET", "/v1/kits/kit_0123456789abcdef") => (200, kit_answer(me, 5, &r5)),
        ("GET", "/v1/kits/default?rev=4") => (200, kit_answer(me, 4, &r4)),
        ("GET", "/store/logo.png?sig=secret") => (200, LOGO.to_vec()),
        _ => (404, json!({ "error": "not_found", "message": "no route" }).to_string().into_bytes()),
    });
    let d = project();
    let root = Root::open(d.path()).unwrap();
    let c = cloud(&base);
    let v = remote::pull_in(
        d.path(),
        &root,
        &c,
        &PullOpts { kit: Some("default".into()), rev: Some(4), ..Default::default() },
        "2026-12-15T01:02:03.000Z",
    )
    .unwrap();
    assert_eq!((v["revision"].as_u64(), v["downloaded"].as_u64(), v["kit_id"].as_str()), (Some(4), Some(1), Some("kit_0123456789abcdef")));
    assert_eq!(v["apply"]["applied"], true);
    assert!(!v.to_string().contains("secret"), "no token or signed URL in the answer: {v}");
    assert_eq!(std::fs::read(d.path().join("assets/kit/logo.png")).unwrap(), LOGO);
    assert_eq!(std::fs::read_to_string(d.path().join(DOC)).unwrap(), KIT);
    assert_eq!(std::fs::read_to_string(d.path().join(BASE)).unwrap(), KIT);
    let l = local::read_lock(&root).unwrap().unwrap();
    assert_eq!(
        (l.revision, l.document_sha256.as_str(), l.pulled_at.as_str()),
        (Some(4), local::sha256_hex(KIT.as_bytes()).as_str(), "2026-12-15T01:02:03.000Z")
    );
    assert_eq!(l.files, [LockFile { path: "logo.png".into(), sha256: local::sha256_hex(LOGO), bytes: LOGO.len() as u64 }]);
    assert!(std::fs::read_to_string(d.path().join(BASE_CSS)).unwrap().starts_with("/* mosio-kit:start Kopi Senja r4 */"));
    let reqs = seen.lock().unwrap().clone();
    assert_eq!(reqs[0].headers.iter().find(|(k, _)| k == "authorization").map(|(_, v)| v.as_str()), Some("Bearer tok-secret"));
    assert!(reqs[1].headers.iter().all(|(k, _)| k != "authorization"), "the storage never gets the token");

    // an unpushed edit is not overwritten
    let mine = KIT.replace("Hangat dan santai.", "Hangat, kalimat pendek.");
    write(d.path(), DOC, &mine);
    let err = remote::pull_in(d.path(), &root, &c, &PullOpts::default(), "t").unwrap_err().to_string();
    assert!(err.starts_with("E_KIT_LOCAL_CHANGES"), "{err}");
    assert_eq!(std::fs::read_to_string(d.path().join(DOC)).unwrap(), mine);
    // --merge keeps it and takes the cloud's other section; the logo is not downloaded again
    let v = remote::pull_in(d.path(), &root, &c, &PullOpts { merge: true, ..Default::default() }, "t").unwrap();
    assert_eq!((v["revision"].as_u64(), v["merged"].as_bool(), v["downloaded"].as_u64()), (Some(5), Some(true), Some(0)));
    let merged = kit::parse(&std::fs::read_to_string(d.path().join(DOC)).unwrap()).unwrap();
    assert_eq!(merged.section("speaking").as_deref(), Some("Hangat, kalimat pendek."));
    assert_eq!(merged.section("about").as_deref(), Some("Kopi susu dan roti dari Bandung."));
    assert_eq!(std::fs::read_to_string(d.path().join(BASE)).unwrap(), head);
    assert_eq!(local::status_value(&local::local_state(&root).unwrap())["changes"], json!(["~ ## Gaya bicara"]));
    // --force drops it
    remote::pull_in(d.path(), &root, &c, &PullOpts { force: true, ..Default::default() }, "t").unwrap();
    assert_eq!(std::fs::read_to_string(d.path().join(DOC)).unwrap(), head);
    // the cloud head moved past the lock
    write(d.path(), LOCK, &std::fs::read_to_string(d.path().join(LOCK)).unwrap().replace("\"revision\": 5", "\"revision\": 3"));
    let h = remote::cloud_head(&c, &local::read_lock(&root).unwrap().unwrap()).unwrap();
    assert_eq!((h["head_rev"].as_u64(), h["behind"].as_u64(), h["pending"].as_u64()), (Some(5), Some(2), Some(1)));
}

#[test]
fn an_approved_push_is_pulled_without_refusing_and_status_says_it_waits_for_approval() {
    let edited = KIT.replace("motion: tenang", "motion: enerjik");
    let (head, approved) = (edited.clone(), Arc::new(Mutex::new(false)));
    let ap = approved.clone();
    let (base, _) = serve(move |s, me| match (s.method.as_str(), s.path.as_str()) {
        ("POST", "/v1/kits/kit_0123456789abcdef/revisions") => (
            202,
            json!({ "suggestion": { "id": "sug_0123456789abcdef", "status": "pending" }, "approval_required": true })
                .to_string()
                .into_bytes(),
        ),
        ("GET", "/v1/kits/kit_0123456789abcdef") => (200, kit_answer(me, if *ap.lock().unwrap() { 5 } else { 4 }, &head)),
        ("GET", "/store/logo.png?sig=secret") => (200, LOGO.to_vec()),
        _ => (404, json!({ "error": "not_found", "message": "no route" }).to_string().into_bytes()),
    });
    let d = project();
    let root = pulled(d.path());
    let c = cloud(&base);
    write(d.path(), DOC, &edited);
    let st = |root: &Root| local::local_state(root).unwrap();
    assert!(super::text::status_text(&local::status_value(&st(&root)), &st(&root)).contains("edited, not pushed"));
    let p = remote::prepare_push(&root).unwrap().unwrap();
    let v = remote::send(&root, &c, &p, "", true).unwrap();
    assert_eq!((v["saved"].as_bool(), v["approval_required"].as_bool()), (Some(false), Some(true)));
    let s = st(&root);
    let sv = local::status_value(&s);
    assert_eq!((sv["state"].as_str(), sv["pending_approval"].as_bool()), (Some("modified"), Some(true)));
    let text = super::text::status_text(&sv, &s);
    assert!(text.contains("pushed, waiting for approval") && !text.contains("edited, not pushed"), "{text}");
    // a further edit is no longer what was proposed
    write(d.path(), DOC, &format!("{edited}more\n"));
    assert_eq!(local::status_value(&st(&root))["pending_approval"], json!(false));
    write(d.path(), DOC, &edited);

    // a person approves it: the cloud's r5 is exactly what was pushed, so pull moves on without --merge or --force
    *approved.lock().unwrap() = true;
    let v = remote::pull_in(d.path(), &root, &c, &PullOpts::default(), "2026-12-16T00:00:00.000Z").unwrap();
    assert_eq!((v["revision"].as_u64(), v["merged"].as_bool()), (Some(5), Some(false)));
    assert_eq!(std::fs::read_to_string(d.path().join(DOC)).unwrap(), edited);
    assert_eq!(std::fs::read_to_string(d.path().join(BASE)).unwrap(), edited);
    let l = local::read_lock(&root).unwrap().unwrap();
    assert_eq!((l.revision, l.proposed_sha256), (Some(5), None));
    let sv = local::status_value(&st(&root));
    assert_eq!((sv["state"].as_str(), sv["pending_approval"].as_bool()), (Some("clean"), Some(false)));
}

#[test]
fn a_file_that_does_not_match_its_hash_is_not_written() {
    let (base, _) = serve(move |s, me| match s.path.as_str() {
        "/v1/kits/default" => (200, kit_answer(me, 5, KIT)),
        _ => (200, b"something else".to_vec()),
    });
    let d = project();
    let root = Root::open(d.path()).unwrap();
    let err = remote::pull_in(d.path(), &root, &cloud(&base), &PullOpts { kit: Some("default".into()), ..Default::default() }, "t")
        .unwrap_err()
        .to_string();
    assert!(err.starts_with("E_KIT_FILE_HASH") && !err.contains("secret"), "{err}");
    assert!(!d.path().join("assets/kit/logo.png").exists() && !d.path().join(DOC).exists() && !d.path().join(LOCK).exists());
}

fn pulled(d: &Path) -> Root {
    let root = Root::open(d).unwrap();
    write(d, DOC, KIT);
    write(d, BASE, KIT);
    let mut l = lock(&local::sha256_hex(KIT.as_bytes()));
    l.files.clear();
    local::write_lock(&root, &l).unwrap();
    root
}

#[test]
fn push_saves_a_revision_or_leaves_a_suggestion_and_reports_a_conflict() {
    let status = Arc::new(Mutex::new(201u16));
    let st = status.clone();
    let (base, seen) = serve(move |s, _| {
        let code = *st.lock().unwrap();
        let body = match code {
            201 => json!({ "revision": { "n": 5, "via": "cli" } }),
            202 => json!({ "suggestion": { "id": "sug_0123456789abcdef", "status": "pending" } }),
            409 => json!({ "error": "kit_conflict", "message": "stale", "details": { "head_rev": 7 } }),
            _ => {
                json!({ "error": "invalid_input", "message": "bad", "details": { "issues": [{ "path": "front.name", "code": "kit_name", "message": "Kit perlu nama" }] } })
            }
        };
        assert_eq!((s.method.as_str(), s.path.as_str()), ("POST", "/v1/kits/kit_0123456789abcdef/revisions"));
        (code, body.to_string().into_bytes())
    });
    let d = project();
    let root = pulled(d.path());
    let c = cloud(&base);
    assert!(remote::prepare_push(&root).unwrap().is_none(), "nothing to push");
    let edited = KIT.replace("motion: tenang", "motion: enerjik");
    write(d.path(), DOC, &edited);
    let p = remote::prepare_push(&root).unwrap().unwrap();
    assert_eq!(p.diff.summary(), ["~ motion"]);

    // an agent: a suggestion, nothing local changes
    *status.lock().unwrap() = 202;
    let v = remote::send(&root, &c, &p, "Lebih cepat", false).unwrap();
    assert_eq!((v["saved"].as_bool(), v["suggestion"].as_str()), (Some(false), Some("sug_0123456789abcdef")));
    assert!(v["approve_at"].as_str().unwrap().ends_with("/kit/kit_0123456789abcdef?suggestion=sug_0123456789abcdef"));
    assert_eq!(local::read_lock(&root).unwrap().unwrap().revision, Some(4));
    let body: Value = serde_json::from_slice(&seen.lock().unwrap()[0].body).unwrap();
    assert_eq!(body, json!({ "base_rev": 4, "document": edited, "reason": "Lebih cepat", "apply": false }));

    *status.lock().unwrap() = 409;
    let err = remote::send(&root, &c, &p, "", true).unwrap_err().to_string();
    assert!(err.starts_with("E_KIT_CONFLICT") && err.contains("r7") && err.contains("pull --merge"), "{err}");
    *status.lock().unwrap() = 422;
    assert!(remote::send(&root, &c, &p, "", true).unwrap_err().to_string().contains("front.name"));

    // a person who confirmed: a revision; the lock, base and theme follow
    *status.lock().unwrap() = 201;
    let v = remote::send(&root, &c, &p, "", true).unwrap();
    assert_eq!((v["saved"].as_bool(), v["revision"].as_u64()), (Some(true), Some(5)));
    let l = local::read_lock(&root).unwrap().unwrap();
    assert_eq!((l.revision, l.document_sha256), (Some(5), local::sha256_hex(edited.as_bytes())));
    assert_eq!(std::fs::read_to_string(d.path().join(BASE)).unwrap(), edited);
    assert!(std::fs::read_to_string(d.path().join(BASE_CSS)).unwrap().contains("--tempo: 0.8"));
    assert_eq!(local::status_value(&local::local_state(&root).unwrap())["state"], "clean");
    // a document with problems is never sent
    write(d.path(), DOC, "---\ncolors: { primary: red }\n---\n");
    assert!(remote::prepare_push(&root).unwrap_err().to_string().starts_with("E_KIT_INVALID"));
}

#[test]
fn restore_sends_an_old_revision_as_the_next_one() {
    let old = KIT.replace("Kopi susu dari Bandung.", "Kopi dari dulu.");
    let o = old.clone();
    let (base, seen) = serve(move |s, me| match (s.method.as_str(), s.path.as_str()) {
        ("GET", "/v1/kits/kit_0123456789abcdef?rev=2") => (200, kit_answer(me, 2, &o)),
        ("POST", _) => (201, json!({ "revision": { "n": 5 } }).to_string().into_bytes()),
        _ => (404, b"{}".to_vec()),
    });
    let d = project();
    let root = pulled(d.path());
    let c = cloud(&base);
    write(d.path(), DOC, &KIT.replace("tenang", "playful"));
    assert!(remote::prepare_restore(&root, &c, 2, false).unwrap_err().to_string().starts_with("E_KIT_LOCAL_CHANGES"));
    let p = remote::prepare_restore(&root, &c, 2, true).unwrap().unwrap();
    assert_eq!(p.diff.summary(), ["~ ## Tentang"]);
    remote::send(&root, &c, &p, "Restore r2", true).unwrap();
    assert_eq!(std::fs::read_to_string(d.path().join(DOC)).unwrap(), old);
    let body: Value = serde_json::from_slice(&seen.lock().unwrap().last().unwrap().body).unwrap();
    assert_eq!((body["reason"].as_str(), body["base_rev"].as_u64()), (Some("Restore r2"), Some(4)));
}
