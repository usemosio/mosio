//! `mosio merge` through the real binary, without a browser: disjoint element edits merge, the same field edited two
//! ways conflicts with `{file, id, field}`, a move combines with an edit, a delete conflicts with an edit, a malformed
//! result is never written, conflict markers never reach a file, resolutions answer conflicts, `take keep` merges a
//! diverged take, and a criss-cross history merges through a virtual base. Scripted end to end by
//! scripts/acceptance/revisions.sh (revisions-31).

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

const SCENE: &str = "<!doctype html>\n<html>\n<body>\n<div data-mosio-id=\"card\" class=\"c\" style=\"left:1px; top:2px\">\n<h1 data-mosio-id=\"title\">Hello</h1>\n<p data-mosio-id=\"sub\">World</p>\n<img data-mosio-id=\"pic\" src=\"a.png\">\n</div>\n<div data-mosio-id=\"other\"></div>\n</body>\n</html>\n";

fn project(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("mosio-merge-cli-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("scenes")).unwrap();
    std::fs::write(d.join("scenes/a.html"), SCENE).unwrap();
    std::fs::write(d.join("scenes/b.html"), "<p>no ids\n</p>\n<p>here</p>\n").unwrap();
    let m = json!({ "mosio": 1, "name": "m", "width": 1920, "height": 1080, "fps": 30,
        "scenes": [{ "id": "a", "src": "scenes/a.html", "frames": 60 }, { "id": "b", "src": "scenes/b.html", "frames": 30 }] });
    std::fs::write(d.join("mosio.json"), serde_json::to_vec_pretty(&m).unwrap()).unwrap();
    assert_eq!(mosio(&["commit", p(&d), "--message=base"]).0, 0);
    d
}

fn mosio(args: &[&str]) -> (i32, Value) {
    let out = Command::new(env!("CARGO_BIN_EXE_mosio")).args(args).env_remove("MOSIO_LOCK").env_remove("MOSIO_HOME").output().unwrap();
    let v =
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("non-JSON output ({e}): {}", String::from_utf8_lossy(&out.stdout)));
    (out.status.code().unwrap(), v)
}

fn p(d: &Path) -> &str {
    d.to_str().unwrap()
}

fn read(d: &Path, f: &str) -> String {
    std::fs::read_to_string(d.join(f)).unwrap()
}

fn write(d: &Path, f: &str, s: &str) {
    std::fs::write(d.join(f), s).unwrap();
}

fn commit(d: &Path, msg: &str) -> String {
    let (c, v) = mosio(&["commit", p(d), &format!("--message={msg}")]);
    assert_eq!(c, 0, "{v}");
    v["revision"].as_str().unwrap().to_string()
}

fn ok(args: &[&str]) -> Value {
    let (c, v) = mosio(args);
    assert_eq!(c, 0, "{args:?}: {v}");
    v
}

/// main and `feat` fork at the base; each gets one commit made by `edit_main` / `edit_feat`. Current take: main.
fn fork(tag: &str, edit_main: impl Fn(&str) -> String, edit_feat: impl Fn(&str) -> String) -> PathBuf {
    let d = project(tag);
    ok(&["take", "new", p(&d), "feat"]);
    write(&d, "scenes/a.html", &edit_main(&read(&d, "scenes/a.html")));
    commit(&d, "main work");
    ok(&["take", "switch", p(&d), "feat"]);
    write(&d, "scenes/a.html", &edit_feat(&read(&d, "scenes/a.html")));
    commit(&d, "feat work");
    ok(&["take", "switch", p(&d), "main"]);
    d
}

fn no_markers(d: &Path) {
    for f in ["scenes/a.html", "scenes/b.html", "mosio.json"] {
        let t = read(d, f);
        assert!(!t.contains("<<<<<<<") && !t.contains(">>>>>>>") && !t.contains("======="), "{f} has conflict markers:\n{t}");
    }
}

fn tree(d: &Path) -> String {
    ok(&["status", p(d)])["tree"].as_str().unwrap().to_string()
}

fn head(d: &Path) -> String {
    ok(&["status", p(d)])["head"].as_str().unwrap().to_string()
}

fn fsck_ok(d: &Path) {
    let (c, v) = mosio(&["fsck", p(d), "--json"]);
    assert_eq!((c, v["ok"].clone()), (0, json!(true)), "{v}");
}

#[test]
fn disjoint_element_edits_merge_clean_and_dry_run_writes_nothing() {
    let d = fork("clean", |s| s.replace(">Hello<", ">Hello there<"), |s| s.replace(">World<", ">Everyone<").replace("a.png", "b.png"));
    let (h, t) = (head(&d), tree(&d));
    let dry = ok(&["merge", p(&d), "feat", "--dry-run"]);
    assert_eq!((dry["merge"].as_str(), dry["dry_run"].as_bool(), dry["conflicts"].clone()), (Some("clean"), Some(true), json!([])));
    assert!(dry["clean"].as_array().unwrap().iter().any(|c| c["id"] == "sub" && c["field"] == "text" && c["from"] == "theirs"), "{dry}");
    assert_eq!((head(&d), tree(&d)), (h.clone(), t), "a dry run writes nothing");
    let m = ok(&["merge", p(&d), "feat"]);
    assert_eq!(m["merge"], "clean");
    let parents = m["parents"].as_array().unwrap();
    assert_eq!(parents.len(), 2);
    assert_eq!(parents[0], h.as_str(), "ours first");
    let a = read(&d, "scenes/a.html");
    assert_eq!(a, SCENE.replace(">Hello<", ">Hello there<").replace(">World<", ">Everyone<").replace("a.png", "b.png"));
    no_markers(&d);
    fsck_ok(&d);
    assert_eq!(head(&d), m["revision"].as_str().unwrap());
    // merging again is a no-op
    assert_eq!(ok(&["merge", p(&d), "feat"])["merge"], "up_to_date");
}

#[test]
fn the_same_field_edited_two_ways_conflicts_and_nothing_is_written() {
    let d = fork(
        "conflict",
        |s| s.replace(">Hello<", ">Hi<").replace("left:1px", "left:5px"),
        |s| s.replace(">Hello<", ">Hey<").replace("left:1px", "left:9px"),
    );
    let (h, t) = (head(&d), tree(&d));
    let (code, v) = mosio(&["merge", p(&d), "feat"]);
    assert_eq!(code, 2, "{v}");
    assert_eq!(v["code"], "E_MERGE_CONFLICT");
    let c = v["conflicts"].as_array().unwrap();
    assert_eq!(c.len(), 2, "{v}");
    let title = c.iter().find(|x| x["id"] == "title").unwrap();
    assert_eq!(
        (title["kind"].as_str(), title["file"].as_str(), title["field"].as_str(), title["key"].as_str()),
        (Some("edit_edit"), Some("scenes/a.html"), Some("text"), Some("scenes/a.html#title.text"))
    );
    assert_eq!((title["base"].clone(), title["ours"].clone(), title["theirs"].clone()), (json!("Hello"), json!("Hi"), json!("Hey")));
    let style = c.iter().find(|x| x["id"] == "card").unwrap();
    assert_eq!(style["field"], "style:left");
    assert_eq!((head(&d), tree(&d)), (h, t), "nothing was written");
    no_markers(&d);
    // the dry run reports the same conflicts and exits 0
    let (code, dry) = mosio(&["merge", p(&d), "feat", "--dry-run"]);
    assert_eq!((code, dry["merge"].as_str()), (0, Some("conflict")));
    assert_eq!(dry["conflicts"], v["conflicts"]);
}

#[test]
fn resolutions_pick_a_side_or_a_value_and_record_one_two_parent_revision() {
    let d = fork(
        "resolve",
        |s| s.replace(">Hello<", ">Hi<").replace("left:1px", "left:5px"),
        |s| s.replace(">Hello<", ">Hey<").replace("left:1px", "left:9px"),
    );
    let h = head(&d);
    // a resolution that answers nothing is an error, and writes nothing
    let (code, v) = mosio(&["merge", p(&d), "feat", "--resolve", "scenes/a.html#nope.text=ours"]);
    assert_eq!((code, v["code"].as_str()), (2, Some("E_MERGE_RESOLVE")));
    // one conflict answered, one left: still a conflict
    let (code, v) = mosio(&["merge", p(&d), "feat", "--resolve", "scenes/a.html#title.text=theirs"]);
    assert_eq!((code, v["code"].as_str()), (2, Some("E_MERGE_CONFLICT")));
    assert_eq!(v["conflicts"].as_array().unwrap().len(), 1);
    assert_eq!(head(&d), h);
    let m =
        ok(&["merge", p(&d), "feat", "--resolve", "scenes/a.html#title.text=theirs", "--resolve", "scenes/a.html#card.style:left=\"7px\""]);
    assert_eq!(m["parents"].as_array().unwrap().len(), 2);
    let a = read(&d, "scenes/a.html");
    assert!(a.contains(">Hey<") && a.contains("left:7px"), "{a}");
    assert!(!a.contains("left:5px") && !a.contains("left:9px"));
    no_markers(&d);
    fsck_ok(&d);
    let rev = ok(&["log", p(&d)]);
    assert_eq!(rev["revisions"].as_array().unwrap().last().unwrap()["id"], m["revision"], "the log lists the oldest first");
}

#[test]
fn a_move_and_an_edit_of_the_same_element_combine() {
    let d = fork(
        "move",
        |s| {
            s.replace("<p data-mosio-id=\"sub\">World</p>\n", "")
                .replace("<div data-mosio-id=\"other\"></div>", "<div data-mosio-id=\"other\"><p data-mosio-id=\"sub\">World</p></div>")
        },
        |s| s.replace(">World<", ">Everyone<").replace("<p data-mosio-id=\"sub\"", "<p class=\"big\" data-mosio-id=\"sub\""),
    );
    let m = ok(&["merge", p(&d), "feat"]);
    assert_eq!(m["merge"], "clean", "{m}");
    let a = read(&d, "scenes/a.html");
    assert!(a.contains("<div data-mosio-id=\"other\"><p data-mosio-id=\"sub\" class=\"big\">Everyone</p></div>"), "{a}");
    assert!(!a.contains("World"));
    assert!(m["clean"].as_array().unwrap().iter().any(|c| c["id"] == "sub" && c["field"] == "parent" && c["from"] == "ours"), "{m}");
}

#[test]
fn deleting_an_edited_element_conflicts() {
    let d = fork("delete", |s| s.replace("<h1 data-mosio-id=\"title\">Hello</h1>\n", ""), |s| s.replace(">Hello<", ">Hey<"));
    let (code, v) = mosio(&["merge", p(&d), "feat"]);
    assert_eq!((code, v["code"].as_str()), (2, Some("E_MERGE_CONFLICT")));
    let c = &v["conflicts"][0];
    assert_eq!((c["kind"].as_str(), c["id"].as_str(), c["field"].as_str()), (Some("delete_edit"), Some("title"), Some("exists")));
    assert!(c["ours"].is_null() && c["theirs"]["text"] == "Hey" && c["base"]["text"] == "Hello", "{c}");
    // keeping the edited element is a resolution
    let m = ok(&["merge", p(&d), "feat", "--resolve", "scenes/a.html#title.exists=theirs"]);
    assert_eq!(m["merge"], "clean");
    let a = read(&d, "scenes/a.html");
    assert!(a.contains("<h1 data-mosio-id=\"title\">Hey</h1>"), "{a}");
    no_markers(&d);
    // and deleting it is the other
    let d2 = fork("delete2", |s| s.replace("<h1 data-mosio-id=\"title\">Hello</h1>\n", ""), |s| s.replace(">Hello<", ">Hey<"));
    ok(&["merge", p(&d2), "feat", "--resolve", "scenes/a.html#title.exists=ours"]);
    assert!(!read(&d2, "scenes/a.html").contains("title"));
}

#[test]
fn a_result_that_is_not_well_formed_is_never_written() {
    // no ids: a line merge. Ours unwraps the div, theirs splits it in two; each is fine alone, together they are not.
    let base = "<div>\n<span>a</span>\n<span>b</span>\n<span>c</span>\n</div>\n";
    let d = project("malformed");
    write(&d, "scenes/b.html", base);
    commit(&d, "b base");
    ok(&["take", "new", p(&d), "feat"]);
    write(&d, "scenes/b.html", "<span>a</span>\n<span>b</span>\n<span>c</span>\n");
    commit(&d, "unwrap");
    ok(&["take", "switch", p(&d), "feat"]);
    write(&d, "scenes/b.html", "<div>\n<span>a</span>\n</div>\n<div>\n<span>b</span>\n<span>c</span>\n</div>\n");
    commit(&d, "split");
    ok(&["take", "switch", p(&d), "main"]);
    let (h, t) = (head(&d), tree(&d));
    let (code, v) = mosio(&["merge", p(&d), "feat"]);
    assert_eq!((code, v["code"].as_str()), (2, Some("E_MERGE_CONFLICT")), "{v}");
    let c = &v["conflicts"][0];
    assert_eq!(
        (c["kind"].as_str(), c["file"].as_str(), c["fallback"].as_bool()),
        (Some("parse"), Some("scenes/b.html"), Some(true)),
        "{v}"
    );
    assert_eq!((head(&d), tree(&d)), (h, t));
    no_markers(&d);
}

#[test]
fn files_without_ids_merge_by_lines_and_are_flagged() {
    let d = project("lines");
    ok(&["take", "new", p(&d), "feat"]);
    write(&d, "scenes/b.html", "<p>NO ids\n</p>\n<p>here</p>\n");
    commit(&d, "main");
    ok(&["take", "switch", p(&d), "feat"]);
    write(&d, "scenes/b.html", "<p>no ids\n</p>\n<p>here</p>\n<p>more</p>\n");
    commit(&d, "feat");
    ok(&["take", "switch", p(&d), "main"]);
    let m = ok(&["merge", p(&d), "feat"]);
    assert_eq!(m["fallback"], json!(["scenes/b.html"]));
    assert_eq!(read(&d, "scenes/b.html"), "<p>NO ids\n</p>\n<p>here</p>\n<p>more</p>\n");
}

#[test]
fn json_merges_by_value_and_binary_files_conflict() {
    let d = project("json");
    write(&d, "assets.bin", "base");
    write(&d, "data.json", "{\n  \"a\": 1,\n  \"items\": [{\"id\": \"x\", \"v\": 1}, {\"id\": \"y\", \"v\": 2}]\n}\n");
    commit(&d, "data");
    ok(&["take", "new", p(&d), "feat"]);
    write(&d, "data.json", "{\n  \"a\": 5,\n  \"items\": [{\"id\": \"x\", \"v\": 1}, {\"id\": \"y\", \"v\": 2}]\n}\n");
    write(&d, "assets.bin", "main");
    commit(&d, "main");
    ok(&["take", "switch", p(&d), "feat"]);
    write(&d, "data.json", "{\n  \"a\": 1,\n  \"items\": [{\"id\": \"x\", \"v\": 1}, {\"id\": \"y\", \"v\": 3}]\n}\n");
    write(&d, "assets.bin", "feat");
    commit(&d, "feat");
    ok(&["take", "switch", p(&d), "main"]);
    let (code, v) = mosio(&["merge", p(&d), "feat"]);
    assert_eq!(code, 2);
    let c = v["conflicts"].as_array().unwrap();
    assert_eq!(c.len(), 1, "only the binary file conflicts: {v}");
    assert_eq!((c[0]["kind"].as_str(), c[0]["file"].as_str(), c[0]["field"].as_str()), (Some("binary"), Some("assets.bin"), Some("file")));
    assert!(v["clean"].as_array().unwrap().iter().any(|x| x["file"] == "data.json" && x["id"] == "/a"), "{v}");
    ok(&["merge", p(&d), "feat", "--resolve", "assets.bin#.file=theirs"]);
    assert_eq!(read(&d, "assets.bin"), "feat");
    let j: Value = serde_json::from_str(&read(&d, "data.json")).unwrap();
    assert_eq!((j["a"].clone(), j["items"][1]["v"].clone()), (json!(5), json!(3)));
}

#[test]
fn keeping_a_diverged_take_merges_it() {
    let d = fork("keep", |s| s.replace(">Hello<", ">Hello there<"), |s| s.replace(">World<", ">Everyone<"));
    let main_before = head(&d);
    let k = ok(&["take", "keep", p(&d), "feat", "--into", "main"]);
    assert_eq!((k["merged"].as_bool(), k["moved"].as_bool()), (Some(true), Some(true)), "{k}");
    assert_ne!(head(&d), main_before);
    let a = read(&d, "scenes/a.html");
    assert!(a.contains("Hello there") && a.contains("Everyone"));
    fsck_ok(&d);
    // a conflicting one reports the conflicts and moves nothing
    let d2 = fork("keep2", |s| s.replace(">Hello<", ">Hi<"), |s| s.replace(">Hello<", ">Hey<"));
    let before = head(&d2);
    let (code, v) = mosio(&["take", "keep", p(&d2), "feat", "--into", "main"]);
    assert_eq!((code, v["code"].as_str()), (2, Some("E_MERGE_CONFLICT")));
    assert_eq!(head(&d2), before);
    ok(&["take", "keep", p(&d2), "feat", "--into", "main", "--resolve", "scenes/a.html#title.text=ours"]);
    assert!(read(&d2, "scenes/a.html").contains(">Hi<"));
}

#[test]
fn a_dirty_tree_refuses_a_real_merge_but_not_a_dry_run() {
    let d = fork("dirty", |s| s.replace(">Hello<", ">Hello there<"), |s| s.replace(">World<", ">Everyone<"));
    write(&d, "scenes/a.html", &read(&d, "scenes/a.html").replace("a.png", "z.png"));
    let (code, v) = mosio(&["merge", p(&d), "feat"]);
    assert_eq!((code, v["code"].as_str()), (2, Some("E_TAKE_DIRTY")));
    assert_eq!(ok(&["merge", p(&d), "feat", "--dry-run"])["merge"], "clean");
}

#[test]
fn a_criss_cross_history_merges_through_a_virtual_base() {
    let d = project("criss");
    ok(&["take", "new", p(&d), "side"]);
    // main and side each make one commit
    write(&d, "scenes/a.html", &SCENE.replace(">Hello<", ">Main1<"));
    commit(&d, "main1");
    ok(&["take", "switch", p(&d), "side"]);
    write(&d, "scenes/a.html", &SCENE.replace(">World<", ">Side1<"));
    commit(&d, "side1");
    // each merges the other: two merge revisions with the same parents, the criss-cross
    ok(&["merge", p(&d), "main"]);
    ok(&["take", "switch", p(&d), "main"]);
    ok(&["merge", p(&d), "side@{1}"]);
    // each moves on with its own edit
    write(&d, "scenes/a.html", &read(&d, "scenes/a.html").replace("a.png", "main2.png"));
    commit(&d, "main2");
    ok(&["take", "switch", p(&d), "side"]);
    write(&d, "scenes/a.html", &read(&d, "scenes/a.html").replace("class=\"c\"", "class=\"side2\""));
    commit(&d, "side2");
    ok(&["take", "switch", p(&d), "main"]);
    let dry = ok(&["merge", p(&d), "side", "--dry-run"]);
    assert_eq!(dry["base"].as_array().unwrap().len(), 2, "two merge bases: {dry}");
    assert_eq!(dry["merge"], "clean", "{dry}");
    ok(&["merge", p(&d), "side"]);
    let a = read(&d, "scenes/a.html");
    assert!(a.contains("Main1") && a.contains("Side1") && a.contains("main2.png") && a.contains("side2"), "{a}");
    fsck_ok(&d);
}

#[test]
fn merge_file_merges_three_files_for_the_agent_host() {
    let d = std::env::temp_dir().join(format!("mosio-merge-file-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let f = |n: &str, s: &str| {
        let p = d.join(n);
        std::fs::write(&p, s).unwrap();
        p.to_str().unwrap().to_string()
    };
    let (b, o, t) = (f("b", SCENE), f("o", &SCENE.replace(">Hello<", ">Hi<")), f("t", &SCENE.replace(">World<", ">All<")));
    let out = d.join("out");
    let (code, v) =
        mosio(&["merge-file", "--path", "scenes/a.html", "--base", &b, "--ours", &o, "--theirs", &t, "--out", out.to_str().unwrap()]);
    assert_eq!((code, v["merge"].as_str()), (0, Some("clean")), "{v}");
    assert_eq!(std::fs::read_to_string(&out).unwrap(), SCENE.replace(">Hello<", ">Hi<").replace(">World<", ">All<"));
    let t2 = f("t2", &SCENE.replace(">Hello<", ">Yo<"));
    let (code, v) =
        mosio(&["merge-file", "--path", "scenes/a.html", "--base", &b, "--ours", &o, "--theirs", &t2, "--out", out.to_str().unwrap()]);
    assert_eq!((code, v["code"].as_str(), v["conflicts"][0]["id"].as_str()), (2, Some("E_MERGE_CONFLICT"), Some("title")));
}
