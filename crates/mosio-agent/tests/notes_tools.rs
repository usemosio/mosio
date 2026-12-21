//! The review-note tools over the real `mosio` Core: list, get (with the capture as image content), reply and resolve.
//! Needs the Core binary like the other e2e tests (`cargo build --workspace` first, or MOSIO_BIN); no Chromium.
#![expect(clippy::disallowed_methods, reason = "integration tests set up projects in temp dirs")]

use mosio_agent::core::{Cancel, Core};
use mosio_agent::notes_tools::{agent_author, call, defs};
use mosio_agent::permission::Class;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

fn mosio_bin() -> PathBuf {
    std::env::var_os("MOSIO_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/mosio"))
}

fn core_cli(args: &[&str]) -> Value {
    let o = Command::new(mosio_bin()).args(args).output().unwrap();
    serde_json::from_slice(&o.stdout).unwrap_or_else(|_| panic!("mosio {args:?}: {}", String::from_utf8_lossy(&o.stdout)))
}

fn project() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("p");
    std::fs::create_dir_all(p.join("scenes")).unwrap();
    std::fs::write(
        p.join("mosio.json"),
        r#"{"mosio":1,"name":"t","width":640,"height":360,"fps":30,"scenes":[{"id":"a","src":"scenes/a.html","frames":90}]}"#,
    )
    .unwrap();
    std::fs::write(p.join("scenes/a.html"), "<h1 data-mosio-id=\"a/title\">Hello</h1>").unwrap();
    (dir, p)
}

const PNG_1X1: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
    0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63,
    0xf8, 0xcf, 0xc0, 0xf0, 0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44,
    0xae, 0x42, 0x60, 0x82,
];

#[tokio::test]
#[ignore = "needs the Core binary (cargo build --workspace)"]
async fn the_agent_lists_reads_replies_and_resolves_notes_through_the_core() {
    assert!(mosio_bin().is_file(), "build the Core first (missing {})", mosio_bin().display());
    let (_dir, p) = project();
    let ps = p.to_str().unwrap();
    core_cli(&["commit", ps, "--message=base"]);
    let added = core_cli(&[
        "notes",
        "add",
        ps,
        "--time",
        "1.0",
        "--box",
        "5,5,100,40",
        "--text",
        "Make this bigger",
        "--no-capture",
        "--author",
        "human:ana",
    ]);
    assert_eq!(added["ok"], true, "{added:#}");
    // give the note a capture, as `notes add` does with a browser: the file and the field, recorded as a revision
    std::fs::create_dir_all(p.join("review/captures")).unwrap();
    std::fs::write(p.join("review/captures/n1.png"), PNG_1X1).unwrap();
    let mut doc: Value = serde_json::from_slice(&std::fs::read(p.join("review/notes.json")).unwrap()).unwrap();
    doc["notes"][0]["capture"] = json!({ "path": "review/captures/n1.png", "width": 1, "height": 1 });
    std::fs::write(p.join("review/notes.json"), serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
    core_cli(&["commit", ps, "--message=capture"]);

    let core = Core::discover(Some(mosio_bin()), None);
    let cancel = Cancel::default();
    let author = agent_author("sess_test1");
    let run = |name: &'static str, args: Value| {
        let (core, p, a, c) = (core.clone(), p.clone(), author.clone(), cancel.clone());
        async move { call(&core, &p, name, &args, &a, &c).await }
    };

    let list = run("list_review_notes", json!({ "status": "open" })).await.unwrap();
    assert_eq!((list.result["counts"]["open"].clone(), list.result["notes"][0]["id"].clone()), (json!(1), json!("n1")));
    assert!(list.images.is_empty());

    let got = run("get_review_note", json!({ "id": "n1" })).await.unwrap();
    assert_eq!(got.images.len(), 1, "the capture comes back as image content");
    assert_eq!((got.images[0].mime, got.images[0].data.as_slice()), ("image/png", PNG_1X1));
    assert_eq!(got.result["note"]["text"], "Make this bigger");
    assert!(got.result.get("capture_file").is_none(), "no host path in the result");
    assert!(!got.result.to_string().contains(ps), "{}", got.result);

    let r = run("reply_review_note", json!({ "id": "n1", "text": "-20% bigger, on it" })).await.unwrap();
    assert_eq!(r.result["note"]["replies"][0]["author"], json!({ "kind": "agent", "id": "sess_test1" }));
    assert_eq!(r.result["note"]["replies"][0]["text"], "-20% bigger, on it");

    // arguments are checked before the Core runs; the Core refuses a revision it does not know
    for (name, args) in [
        ("get_review_note", json!({ "id": "n1; rm -rf" })),
        ("reply_review_note", json!({ "id": "n1", "text": "" })),
        ("resolve_review_note", json!({ "id": "n1" })),
        ("resolve_review_note", json!({ "id": "n1", "revision": "--help" })),
        ("resolve_review_note", json!({ "id": "n1", "revision": "HEAD", "status": "open" })),
    ] {
        assert!(run(name, args.clone()).await.is_err(), "{name} {args}");
    }
    let e = run("resolve_review_note", json!({ "id": "n1", "revision": "feedfacefeedface" })).await.unwrap_err();
    assert!(
        e.to_string().contains("E_NOTE_REVISION") || e.details.as_ref().is_some_and(|d| d.to_string().contains("E_NOTE_REVISION")),
        "{e}"
    );

    let head = core_cli(&["status", ps])["head"].as_str().unwrap().to_string();
    let done = run("resolve_review_note", json!({ "id": "n1", "revision": head, "text": "Done" })).await.unwrap();
    assert_eq!(
        (done.result["note"]["status"].as_str(), done.result["note"]["resolution"]["revision"].as_str()),
        (Some("resolved"), Some(head.as_str()))
    );
    let after = run("list_review_notes", json!({})).await.unwrap();
    assert_eq!(after.result["counts"], json!({ "open": 0, "resolved": 1, "wont-fix": 0 }));
    let log = core_cli(&["log", ps]);
    assert_eq!(log["revisions"].as_array().unwrap().last().unwrap()["author"], json!({ "kind": "agent", "id": "sess_test1" }));
    // a notes.json that names another file as the capture never makes that file an image for the model
    std::fs::write(p.join(".env"), "SECRET=1").unwrap();
    std::fs::write(p.join("review/captures/n9.png"), "not a png").unwrap();
    for planted in [".env", "mosio.json", "review/captures/n9.png", "../p/.env"] {
        let mut doc: Value = serde_json::from_slice(&std::fs::read(p.join("review/notes.json")).unwrap()).unwrap();
        doc["notes"][0]["capture"]["path"] = json!(planted);
        std::fs::write(p.join("review/notes.json"), serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
        let got = run("get_review_note", json!({ "id": "n1" })).await.unwrap();
        assert!(got.images.is_empty(), "{planted} must not be served as an image");
        assert!(!got.result.to_string().contains("SECRET"));
    }
}

#[test]
fn only_the_write_tools_need_the_humans_approval() {
    let d = defs();
    let class = |n: &str| d.iter().find(|t| t.name == n).unwrap().class;
    assert_eq!([class("list_review_notes"), class("get_review_note")], [Class::Read, Class::Read]);
    assert_eq!([class("reply_review_note"), class("resolve_review_note")], [Class::WriteProject, Class::WriteProject]);
    let registry: Vec<&str> = mosio_agent::tools::registry().iter().map(|t| t.name).collect();
    assert!(["list_review_notes", "get_review_note", "reply_review_note", "resolve_review_note"].iter().all(|n| registry.contains(n)));
}
