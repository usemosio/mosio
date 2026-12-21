use super::*;

mod cache;
mod edits;
mod migration;
mod rollback;
mod store;

fn project() -> PathBuf {
    let d = std::env::temp_dir().join(format!("mosio-rev-test-{}-{:?}", std::process::id(), std::thread::current().id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("scenes")).unwrap();
    std::fs::write(
        d.join("mosio.json"),
        r#"{"mosio":0,"name":"t","width":64,"height":64,"fps":30,"scenes":[{"id":"a","src":"scenes/a.html","frames":3}]}"#,
    )
    .unwrap();
    std::fs::write(d.join("scenes/a.html"), r#"<html><body><h1 data-mosio-id="a/title">Hello</h1></body></html>"#).unwrap();
    d
}

fn title(inner: &str) -> PathBuf {
    let d = project();
    std::fs::write(d.join("scenes/a.html"), format!(r#"<html><body><h1 data-mosio-id="a/title">{inner}</h1></body></html>"#)).unwrap();
    d
}
fn h1(d: &Path) -> String {
    let s = std::fs::read_to_string(d.join("scenes/a.html")).unwrap();
    s.split("a/title\">").nth(1).unwrap().split("</h1>").next().unwrap().to_string()
}
const HL: &str = r#"Make <span class="hl" data-mosio-id="a/hl">videos</span> faster"#;
fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// Rewrite the `files` map of a stored revision record (a project-owned file an attacker can edit).
fn tamper_files(d: &Path, id: &str, f: impl FnOnce(&mut serde_json::Map<String, Value>)) {
    // the record is rewritten in the flat `files` form (as an old store holds it), which has no tree to check
    let r = Store::open_locked(d).unwrap().load(id).unwrap();
    let mut files: serde_json::Map<String, Value> = r.files.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
    f(&mut files);
    let rec = json!({ "id": id, "parent": r.parents.first(), "message": r.message, "created_unix": r.created_unix, "files": files });
    std::fs::write(d.join(format!(".mosio/revs/{id}.json")), serde_json::to_vec(&rec).unwrap()).unwrap();
}

/// a, then b (both `mosio.json` and the scene differ), HEAD at b with a dirty-free tree.
fn two_revs() -> (PathBuf, Store, Revision, Revision) {
    let d = project();
    let st = Store::open(&d).unwrap();
    let (a, _) = st.commit("a").unwrap();
    edit_text(&d, "a/title", "B").unwrap();
    std::fs::write(d.join("extra.txt"), b"extra").unwrap();
    let (b, _) = st.commit("b").unwrap();
    (d, st, a, b)
}
