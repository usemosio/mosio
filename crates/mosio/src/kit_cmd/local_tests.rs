//! The local-first parts of `mosio kit`: templates, `init`, the library, `use` and `use --none`, the lock without a
//! cloud, and the cloud commands without a login. Nothing here reaches the network except the mock on 127.0.0.1.

use super::init::{self, Dest, Opts};
use super::library;
use super::local::{self, BASE, BASE_CSS, DOC, LOCK, Lock, Source};
use super::remote::{self, Gate};
use super::tests::{KIT, cloud, project, serve, write};
use super::{At, Work, sync, usekit};
use crate::login::IssuerArgs;
use crate::safefs::Root;
use mosio_tools::{kit, tokens};
use serde_json::{Value, json};
use std::path::Path;

fn opts<'a>(name: &'a str, template: &'a str) -> Opts<'a> {
    Opts { name: Some(name), template: Some(template), from: None, force: false, fetch_fonts: false }
}

fn read(dir: &Path, rel: &str) -> String {
    std::fs::read_to_string(dir.join(rel)).unwrap()
}

fn css_of(dir: &Path) -> String {
    std::fs::read_to_string(dir.join(BASE_CSS)).unwrap_or_default()
}

#[test]
fn every_template_parses_and_validates_with_no_issues() {
    assert!(init::TEMPLATES.len() >= 3);
    assert!(init::template(init::DEFAULT_TEMPLATE).is_ok());
    for (name, text) in init::TEMPLATES {
        for kit_name in ["Studio Biru", "Kopi \"Senja\": #1", "Rina's brand", "日本 Kit"] {
            let doc = kit::parse(&init::render(text, kit_name)).unwrap_or_else(|i| panic!("{name}: {i:?}"));
            let issues = kit::validate(&doc);
            assert!(issues.is_empty(), "{name} / {kit_name}: {issues:?}");
            let core = doc.core();
            assert_eq!(core.name, kit_name, "{name}");
            assert!(core.brand().is_some(), "{name} has a theme");
            // fonts come from the seven Mosio fonts
            for f in core.fonts.values() {
                assert!(tokens::BRAND_FONTS.contains(&f.as_str()), "{name}: {f}");
            }
            assert!(doc.section("about").is_some() && doc.section("style").is_some() && doc.section("rules").is_some(), "{name}");
        }
    }
    assert!(init::template("nope").unwrap_err().to_string().starts_with("E_KIT_TEMPLATE"));
    assert!(init::clean_name("  ").is_err() && init::clean_name("a\nb").is_err() && init::clean_name(&"x".repeat(81)).is_err());
}

#[test]
fn init_writes_the_library_layout_and_refuses_to_overwrite() {
    let lib = tempfile::tempdir().unwrap();
    let v = init::init(lib.path(), &opts("Studio Biru", "bold"), &Dest::Library, "t").unwrap();
    assert_eq!((v["slug"].as_str(), v["template"].as_str()), (Some("studio-biru"), Some("bold")));
    let doc = lib.path().join("studio-biru/kit/kit.md");
    assert!(doc.is_file());
    assert!(!lib.path().join("studio-biru/kit/kit.lock.json").exists(), "a new library Kit has no lock");
    let text = std::fs::read_to_string(&doc).unwrap();
    assert!(local::check_text(&text).1.is_empty());
    assert!(init::text(&v).contains("mosio kit check studio-biru") && init::text(&v).contains("mosio kit use studio-biru"));
    // refuses without --force, and keeps the hand edits
    std::fs::write(&doc, format!("{text}\nmine\n")).unwrap();
    let err = init::init(lib.path(), &opts("Studio Biru", "bold"), &Dest::Library, "t").unwrap_err().to_string();
    assert!(err.starts_with("E_KIT_EXISTS"), "{err}");
    assert!(std::fs::read_to_string(&doc).unwrap().ends_with("mine\n"));
    let forced = Opts { force: true, ..opts("Studio Biru", "soft") };
    init::init(lib.path(), &forced, &Dest::Library, "t").unwrap();
    assert!(!std::fs::read_to_string(&doc).unwrap().contains("mine"));
    // a Kit anywhere, from a file
    let anywhere = tempfile::tempdir().unwrap();
    let from = anywhere.path().join("brand.md");
    std::fs::write(&from, KIT).unwrap();
    let o = Opts { name: Some("Kopi"), template: None, from: Some(&from), force: false, fetch_fonts: false };
    let v = init::init(lib.path(), &o, &Dest::Dir(anywhere.path().join("out")), "t").unwrap();
    assert_eq!(v["where"], "dir");
    assert_eq!(read(anywhere.path(), "out/kit/kit.md"), KIT);
    // a document with problems is not written
    std::fs::write(&from, "---\ncolors: { primary: red }\n---\n").unwrap();
    let bad = Opts { from: Some(&from), ..o };
    assert!(
        init::init(lib.path(), &bad, &Dest::Dir(anywhere.path().join("bad")), "t").unwrap_err().to_string().starts_with("E_KIT_INVALID")
    );
    assert!(!anywhere.path().join("bad").exists());
    // no name: a default one
    let v = init::init(lib.path(), &Opts { name: None, template: None, ..opts("", "") }, &Dest::Library, "t").unwrap();
    assert_eq!(v["slug"], "my-kit");
}

#[test]
fn init_here_writes_the_projects_kit_and_applies_it() {
    let d = project();
    let v = init::init(Path::new(""), &opts("Demo", "plain"), &Dest::Here(d.path().to_path_buf()), "2026-12-16T00:00:00.000Z").unwrap();
    assert_eq!(v["where"], "project");
    assert!(css_of(d.path()).starts_with("/* mosio-kit:start Demo */"));
    let s = local::status_value(&local::local_state(&Root::open(d.path()).unwrap()).unwrap());
    assert_eq!((s["state"].as_str(), s["linked"].as_bool()), (Some("local"), Some(false)));
}

#[test]
fn the_library_lists_kits_and_finds_them_by_name_or_path() {
    let lib = tempfile::tempdir().unwrap();
    assert!(library::list(&lib.path().join("missing")).unwrap().is_empty());
    init::init(lib.path(), &opts("Zeta", "plain"), &Dest::Library, "t").unwrap();
    init::init(lib.path(), &opts("Alpha Kit", "elegant"), &Dest::Library, "t").unwrap();
    write(lib.path(), "broken/kit/kit.md", "no front matter");
    std::fs::create_dir_all(lib.path().join("empty-folder")).unwrap();
    let all = library::list(lib.path()).unwrap();
    let got: Vec<(&str, &str, bool)> = all.iter().map(|e| (e.slug.as_str(), e.name.as_str(), e.valid)).collect();
    assert_eq!(got, [("alpha-kit", "Alpha Kit", true), ("broken", "broken", false), ("zeta", "Zeta", true)]);
    assert!(all.iter().all(|e| e.kit_id.is_none() && e.revision.is_none()));
    let j = library::list_json(lib.path(), &all);
    assert_eq!((j["kits"][0]["linked"].as_bool(), j["kits"].as_array().map(Vec::len)), (Some(false), Some(3)));

    let by_name = library::resolve(lib.path(), "Alpha Kit").unwrap();
    assert_eq!((by_name.slug.as_deref(), by_name.doc.ends_with("alpha-kit/kit/kit.md")), (Some("alpha-kit"), true));
    let folder = lib.path().join("zeta");
    let by_dir = library::resolve(lib.path(), folder.to_str().unwrap()).unwrap();
    assert_eq!((by_dir.slug, by_dir.root.as_deref()), (None, Some(folder.as_path())));
    let file = folder.join("kit/kit.md");
    assert_eq!(library::resolve(lib.path(), file.to_str().unwrap()).unwrap().root.as_deref(), Some(folder.as_path()));
    write(lib.path(), "loose/notes.md", KIT);
    let loose = library::resolve(lib.path(), lib.path().join("loose/notes.md").to_str().unwrap()).unwrap();
    assert!(loose.root.is_none());
    assert!(library::resolve(lib.path(), "nope").unwrap_err().to_string().starts_with("E_KIT_NOT_FOUND"));
}

#[test]
fn use_copies_the_kit_and_files_writes_a_local_lock_and_applies_the_theme() {
    let lib = tempfile::tempdir().unwrap();
    init::init(lib.path(), &opts("Demo", "bold"), &Dest::Library, "t").unwrap();
    write(lib.path(), "demo/assets/kit/logo.png", "PNG");
    write(lib.path(), "demo/assets/kit/fonts/x.css", "@font-face {}");
    let found = library::resolve(lib.path(), "demo").unwrap();
    let d = project();
    write(d.path(), BASE_CSS, "body { margin: 0 }\n");
    let root = Root::open(d.path()).unwrap();
    let v = usekit::use_in(&root, &found, false, "2026-12-16T00:00:00.000Z", false).unwrap();
    assert_eq!((v["used"].as_str(), v["apply"]["applied"].as_bool(), v["linked"].as_bool()), (Some("Demo"), Some(true), Some(false)));
    let doc = read(lib.path(), "demo/kit/kit.md");
    assert_eq!((read(d.path(), DOC), read(d.path(), BASE)), (doc.clone(), doc.clone()));
    assert_eq!(read(d.path(), "assets/kit/logo.png"), "PNG");
    assert!(css_of(d.path()).starts_with("/* mosio-kit:start Demo */") && css_of(d.path()).ends_with("body { margin: 0 }\n"));
    let l = local::read_lock(&root).unwrap().unwrap();
    assert_eq!((l.kit_id.as_deref(), l.revision, l.issuer.as_deref()), (None, None, None));
    let src = l.source.clone().unwrap();
    assert_eq!((src.kind.as_str(), src.name.as_str(), src.sha256.as_str()), ("local", "demo", local::sha256_hex(doc.as_bytes()).as_str()));
    assert!(Path::new(&src.path).is_absolute() && src.path.ends_with("kit.md"), "{}", src.path);
    assert_eq!(l.document_sha256, local::sha256_hex(doc.as_bytes()));
    assert_eq!(l.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["logo.png"]);
    assert_eq!(l.fonts.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["fonts/x.css"]);
    let manifest: Value = serde_json::from_str(&read(d.path(), "mosio.json")).unwrap();
    assert_eq!(manifest["shared"], json!([BASE_CSS]));
    let st = local::status_value(&local::local_state(&root).unwrap());
    assert_eq!((st["state"].as_str(), st["source"]["name"].as_str(), st["linked"].as_bool()), (Some("local"), Some("demo"), Some(false)));

    // edit the library Kit, use again: the copy is refreshed; an edit in the project is not overwritten
    write(lib.path(), "demo/kit/kit.md", &doc.replace("#ff3b30", "#00ff88"));
    usekit::use_in(&root, &found, false, "t", false).unwrap();
    assert!(css_of(d.path()).contains("#00ff88") && !css_of(d.path()).contains("#ff3b30"));
    write(d.path(), DOC, &read(d.path(), DOC).replace("#00ff88", "#112233"));
    let err = usekit::use_in(&root, &found, false, "t", false).unwrap_err().to_string();
    assert!(err.starts_with("E_KIT_LOCAL_CHANGES"), "{err}");
    assert!(read(d.path(), DOC).contains("#112233"));
    usekit::use_in(&root, &found, true, "t", false).unwrap();
    assert!(read(d.path(), DOC).contains("#00ff88"));
    // a file the Kit no longer has leaves the project
    std::fs::remove_file(lib.path().join("demo/assets/kit/logo.png")).unwrap();
    usekit::use_in(&root, &found, false, "t", false).unwrap();
    assert!(!d.path().join("assets/kit/logo.png").exists());
}

#[test]
fn a_kit_that_is_not_valid_is_not_used_and_a_hand_written_project_kit_is_protected() {
    let d = project();
    let root = Root::open(d.path()).unwrap();
    let lib = tempfile::tempdir().unwrap();
    write(lib.path(), "bad/kit/kit.md", "---\ncolors: { primary: red }\n---\n");
    let bad = library::resolve(lib.path(), "bad").unwrap();
    assert!(usekit::use_in(&root, &bad, false, "t", false).unwrap_err().to_string().starts_with("E_KIT_INVALID"));
    assert!(!d.path().join(DOC).exists() && !d.path().join(LOCK).exists());
    init::init(lib.path(), &opts("Ok", "plain"), &Dest::Library, "t").unwrap();
    let ok = library::resolve(lib.path(), "ok").unwrap();
    write(d.path(), DOC, KIT);
    assert!(usekit::use_in(&root, &ok, false, "t", false).unwrap_err().to_string().starts_with("E_KIT_LOCAL_CHANGES"));
    assert_eq!(read(d.path(), DOC), KIT);
    usekit::use_in(&root, &ok, true, "t", false).unwrap();
}

#[test]
fn use_none_removes_the_theme_and_the_kit_files_and_keeps_the_rest() {
    let lib = tempfile::tempdir().unwrap();
    init::init(lib.path(), &opts("Demo", "soft"), &Dest::Library, "t").unwrap();
    write(lib.path(), "demo/assets/kit/logo.png", "PNG");
    write(lib.path(), "demo/assets/kit/fonts/caveat/400.woff2", "wOF2");
    let found = library::resolve(lib.path(), "demo").unwrap();
    let d = project();
    let own = "@import url(\"x.css\");\nbody { margin: 0 }\n.a { color: red }\n";
    write(d.path(), BASE_CSS, own);
    let root = Root::open(d.path()).unwrap();
    // nothing to drop yet
    assert_eq!(usekit::drop_in(&root, false).unwrap()["dropped"], false);
    assert_eq!(css_of(d.path()), own);
    usekit::use_in(&root, &found, false, "t", false).unwrap();
    // the fonts of the Kit are declared in mosio.json by `apply` when the project holds their stylesheet
    write(d.path(), "assets/kit/fonts/caveat.css", "@font-face {}");
    local::apply_in(&root).unwrap();
    let m: Value = serde_json::from_str(&read(d.path(), "mosio.json")).unwrap();
    assert!(m["assets"].as_array().unwrap().iter().any(|a| a == "assets/kit/fonts/caveat.css"), "{m}");
    assert!(css_of(d.path()).contains(kit::CSS_START));

    let v = usekit::drop_in(&root, false).unwrap();
    assert_eq!((v["dropped"].as_bool(), v["theme_removed"].as_bool(), v["name"].as_str()), (Some(true), Some(true), Some("Demo")));
    assert_eq!(css_of(d.path()), own, "the project's own CSS is as it was");
    for gone in ["kit", "assets/kit", DOC, BASE, LOCK] {
        assert!(!d.path().join(gone).exists(), "{gone}");
    }
    let m: Value = serde_json::from_str(&read(d.path(), "mosio.json")).unwrap();
    assert!(m.get("assets").is_none_or(|a| a.as_array().unwrap().iter().all(|x| !x.as_str().unwrap().starts_with("assets/kit/"))), "{m}");
    assert_eq!(m["scenes"][0]["src"], "scenes/a.html", "the rest of the manifest stays");
    assert!(d.path().join("scenes/a.html").is_file());
    assert_eq!(local::status_value(&local::local_state(&root).unwrap())["state"], "none");
    // unsaved edits are not dropped silently
    usekit::use_in(&root, &found, false, "t", false).unwrap();
    write(d.path(), DOC, &read(d.path(), DOC).replace("#e8806a", "#123456"));
    assert!(usekit::drop_in(&root, false).unwrap_err().to_string().starts_with("E_KIT_LOCAL_CHANGES"));
    assert!(css_of(d.path()).contains(kit::CSS_START));
    assert_eq!(usekit::drop_in(&root, true).unwrap()["dropped"], true);
}

#[test]
fn old_locks_still_read_and_a_local_only_lock_round_trips_without_cloud_fields() {
    let d = project();
    let root = Root::open(d.path()).unwrap();
    let old = r#"{
  "format": "mosio.kit@1",
  "kit_id": "kit_00aa11bb22cc33dd",
  "name": "Kopi Senja",
  "revision": 3,
  "issuer": "https://app.mosio.me/api/auth",
  "pulled_at": "2026-12-15T17:03:33.173Z",
  "document_sha256": "6f39",
  "files": [{ "path": "logo.png", "sha256": "5a08", "bytes": 22 }]
}"#;
    write(d.path(), LOCK, old);
    let l = local::read_lock(&root).unwrap().unwrap();
    assert_eq!(
        (l.kit_id.as_deref(), l.revision, l.issuer.as_deref()),
        (Some("kit_00aa11bb22cc33dd"), Some(3), Some("https://app.mosio.me/api/auth"))
    );
    assert!(l.source.is_none() && l.fonts.is_empty());

    let src =
        Source { kind: "local".into(), name: "demo".into(), path: "/home/u/.mosio/kits/demo/kit/kit.md".into(), sha256: "ab".repeat(32) };
    let local_only = Lock::local("Demo", "2026-12-16T00:00:00.000Z", "cd".repeat(32), Some(src));
    local::write_lock(&root, &local_only).unwrap();
    let text = read(d.path(), LOCK);
    for absent in ["kit_id", "revision", "issuer"] {
        assert!(!text.contains(&format!("\"{absent}\"")), "{absent} in {text}");
    }
    assert!(text.contains("\"source\"") && text.contains("\"kind\": \"local\""), "{text}");
    assert_eq!(local::read_lock(&root).unwrap(), Some(local_only));
}

#[test]
fn pull_names_a_kit_or_fails_before_any_network_call() {
    assert!(remote::pull_id(None, None).unwrap_err().to_string().starts_with("E_KIT_NONE_NAMED"));
    assert!(remote::pull_id(Some("  "), None).is_err());
    let local_lock = Lock::local("Demo", "t", "00".into(), None);
    assert!(remote::pull_id(None, Some(&local_lock)).unwrap_err().to_string().contains("mosio kit list --cloud"));
    assert_eq!(remote::pull_id(Some("default"), None).unwrap(), "default");
    assert_eq!(remote::pull_id(Some("brd_1"), Some(&local_lock)).unwrap(), "brd_1");
    let linked = Lock { kit_id: Some("brd_9".into()), ..local_lock };
    assert_eq!(remote::pull_id(None, Some(&linked)).unwrap(), "brd_9");
    // the cloud is unreachable (nothing listens on port 1): the error is about the missing name, not the network
    let d = project();
    let root = Root::open(d.path()).unwrap();
    let c = cloud("http://127.0.0.1:1");
    let err = remote::pull_in(d.path(), &root, &c, &remote::PullOpts::default(), "t").unwrap_err().to_string();
    assert!(err.starts_with("E_KIT_NONE_NAMED"), "{err}");
    assert!(remote::is_cloud_id("brd_0123") && remote::is_cloud_id("default") && !remote::is_cloud_id("my-kit"));
}

#[test]
fn without_a_login_the_cloud_commands_say_so_and_other_errors_pass_through() {
    let e = remote::login_required("push", anyhow::anyhow!("E_NOT_LOGGED_IN: not signed in"));
    let t = e.to_string();
    assert!(t.starts_with("E_KIT_LOGIN") && t.contains("`mosio kit push` syncs with Mosio Cloud; run `mosio login` first."), "{t}");
    assert!(t.contains("Everything else in `mosio kit` works offline without an account."));
    let other = remote::login_required("push", anyhow::anyhow!("E_LOGIN_INSECURE: nope"));
    assert!(other.to_string().starts_with("E_LOGIN_INSECURE"));
}

#[test]
fn status_of_a_local_kit_needs_no_login_and_says_it_is_not_linked() {
    let lib = tempfile::tempdir().unwrap();
    init::init(lib.path(), &opts("Demo", "plain"), &Dest::Library, "t").unwrap();
    let found = library::resolve(lib.path(), "demo").unwrap();
    let d = project();
    let at = At { project: Some(d.path().to_path_buf()), json: true };
    let w = Work { dir: d.path().to_path_buf(), library: false };
    let issuer = IssuerArgs { issuer: None };
    // no Kit at all
    let o = sync::status(&at, &w, &issuer, false).unwrap();
    assert_eq!(o.doc["state"], "none");
    assert!(o.text.contains("recipes' own defaults"), "{}", o.text);
    // a local Kit: local state and no cloud call (no credential is looked for)
    usekit::use_in(&Root::open(d.path()).unwrap(), &found, false, "t", false).unwrap();
    let o = sync::status(&at, &w, &issuer, false).unwrap();
    assert_eq!((o.doc["state"].as_str(), o.doc["cloud"]["linked"].as_bool()), (Some("local"), Some(false)));
    assert!(o.text.contains("not linked to Mosio Cloud") && o.text.contains("local source: demo"), "{}", o.text);
    write(d.path(), DOC, &read(d.path(), DOC).replace("#4f8cff", "#4f8cfe"));
    let o = sync::status(&at, &w, &issuer, false).unwrap();
    assert_eq!(o.doc["state"], "modified");
    assert_eq!(o.doc["changes"], json!(["~ colors"]));
    // the library Kit folder itself
    let lw = Work { dir: lib.path().join("demo"), library: true };
    let o = sync::status(&at, &lw, &issuer, false).unwrap();
    assert_eq!(o.doc["state"], "unlinked");
    // and the local diff works without a lock being linked
    let o = sync::diff(&at, &w, &issuer, None, None).unwrap();
    assert!(o.text.starts_with("base (as copied) -> kit/kit.md") && o.text.contains("colors"), "{}", o.text);
    // cloud revisions need a linked Kit (checked before any login)
    let err = sync::diff(&at, &w, &issuer, Some(1), None).map(|_| ()).unwrap_err().to_string();
    assert!(err.starts_with("E_KIT_NOT_PULLED"), "{err}");
}

#[test]
fn a_new_kit_is_created_in_the_cloud_and_the_lock_links_to_it() {
    assert_eq!(remote::create_body("doc", " Pertama ", true), json!({ "document": "doc", "reason": "Pertama", "apply": true }));
    assert_eq!(remote::create_body("doc", "", false), json!({ "document": "doc", "apply": false }));
    let status = std::sync::Arc::new(std::sync::Mutex::new(201u16));
    let st = status.clone();
    let (base, seen) = serve(move |s, _| {
        assert_eq!((s.method.as_str(), s.path.as_str()), ("POST", "/v1/kits"));
        let body = match *st.lock().unwrap() {
            201 => json!({ "kit": { "id": "brd_0123456789abcdef", "name": "Demo" }, "revision": { "n": 1, "via": "cli" } }),
            _ => json!({ "suggestion": { "id": "sug_0123456789abcdef", "status": "pending" }, "approval_required": true }),
        };
        (*st.lock().unwrap(), body.to_string().into_bytes())
    });
    let lib = tempfile::tempdir().unwrap();
    init::init(lib.path(), &opts("Demo", "plain"), &Dest::Library, "t").unwrap();
    let kit_dir = lib.path().join("demo");
    let root = Root::open(&kit_dir).unwrap();
    let c = cloud(&base);
    let p = remote::prepare_push(&root).unwrap().unwrap();
    assert!(p.creates() && !p.diff.is_empty());

    // the workspace requires approval: apply was sent, the answer is a suggestion; nothing local changes
    *status.lock().unwrap() = 202;
    let v = remote::send(&root, &c, &p, "", true).unwrap();
    assert_eq!((v["saved"].as_bool(), v["approval_required"].as_bool()), (Some(false), Some(true)));
    assert!(v["approve_at"].as_str().unwrap().ends_with("/kit?suggestion=sug_0123456789abcdef"), "{v}");
    assert!(super::text::push_text(&v).starts_with("Waiting for approval in the dashboard: "));
    assert!(!kit_dir.join(LOCK).exists(), "the Kit stays local");
    // a suggestion that was asked for (apply false) is not "waiting for approval"
    let v = remote::send(&root, &c, &p, "", false).unwrap();
    assert_eq!(v["approval_required"], false);
    assert!(super::text::push_text(&v).starts_with("Sent as a suggestion"));

    *status.lock().unwrap() = 201;
    let v = remote::send(&root, &c, &p, "Pertama", true).unwrap();
    assert_eq!(
        (v["saved"].as_bool(), v["created"].as_bool(), v["kit_id"].as_str()),
        (Some(true), Some(true), Some("brd_0123456789abcdef"))
    );
    assert!(v["apply"].is_null(), "a library Kit has no project to apply a theme to");
    let l = local::read_lock(&root).unwrap().unwrap();
    assert_eq!((l.kit_id.as_deref(), l.revision), (Some("brd_0123456789abcdef"), Some(1)));
    assert_eq!(l.issuer.as_deref(), Some(format!("{base}/api/auth").as_str()));
    assert_eq!(l.document_sha256, local::sha256_hex(read(&kit_dir, DOC).as_bytes()));
    assert_eq!(read(&kit_dir, BASE), read(&kit_dir, DOC));
    assert!(remote::prepare_push(&root).unwrap().is_none(), "nothing more to push");
    let sent: Value = serde_json::from_slice(&seen.lock().unwrap().last().unwrap().body).unwrap();
    assert_eq!((sent["apply"].as_bool(), sent["reason"].as_str(), sent.get("base_rev")), (Some(true), Some("Pertama"), None));
    assert_eq!(library::list(lib.path()).unwrap()[0].kit_id.as_deref(), Some("brd_0123456789abcdef"));
    assert_eq!(remote::gate(false, false, true), Gate::Suggest);
}

#[test]
fn an_approval_required_answer_to_a_revision_leaves_the_lock_alone() {
    let (base, _) =
        serve(|_, _| (202, json!({ "suggestion": { "id": "sug_0123456789abcdef" }, "approval_required": true }).to_string().into_bytes()));
    let d = project();
    let root = Root::open(d.path()).unwrap();
    write(d.path(), DOC, KIT);
    write(d.path(), BASE, KIT);
    local::write_lock(
        &root,
        &Lock {
            kit_id: Some("brd_0123456789abcdef".into()),
            revision: Some(4),
            ..Lock::local("Kopi Senja", "t", local::sha256_hex(KIT.as_bytes()), None)
        },
    )
    .unwrap();
    write(d.path(), DOC, &KIT.replace("tenang", "enerjik"));
    let p = remote::prepare_push(&root).unwrap().unwrap();
    assert!(!p.creates());
    let v = remote::send(&root, &cloud(&base), &p, "", true).unwrap();
    assert_eq!((v["saved"].as_bool(), v["approval_required"].as_bool()), (Some(false), Some(true)));
    assert_eq!(local::read_lock(&root).unwrap().unwrap().revision, Some(4));
}
