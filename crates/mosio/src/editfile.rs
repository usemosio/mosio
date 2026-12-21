//! `mosio edit P write-file REL`: replace the text of one project source file and record the result as a revision, as
//! one transaction under the project lock (`revision::guarded`: lock, verify the base, write, commit, release).
//!
//! This is what the Studio code editor saves through. The Core, not the caller, owns the file write, so it can never
//! land in the middle of a render or a rollback that holds the lock.
//!
//! Scope: scene HTML, shared and asset text (`.html .css .js .mjs`) below `scenes/`, `shared/` or `assets/`, and the
//! params file of a recipe project, which must already exist and stay a valid `mosio.recipe-lock/1` document. Hidden
//! names and every name the revision store ignores (`node_modules` at any depth, editor swap files) are refused,
//! because a file the store ignores would be written but never recorded. A symlink anywhere on the path is refused
//! (the write is `O_NOFOLLOW` throughout, via `safefs`). A base (`--base-tree` or `--base-rev`) is required.
//! Errors name the project-relative path only, never a host path.

use crate::revision::{self, Base, CommitMeta};
use crate::safefs;
use anyhow::{Result, anyhow, bail, ensure};
use serde_json::{Value, json};
use std::io::Read;
use std::path::Path;

/// largest file the op reads or writes, in bytes
pub const MAX_BYTES: usize = 1 << 20;
const DIRS: [&str; 3] = ["scenes", "shared", "assets"];
const EXTENSIONS: [&str; 4] = ["html", "css", "js", "mjs"];
/// the recipe lock that holds a recipe project's params
pub const PARAMS_FILE: &str = "recipe.lock.json";

/// `rel` as a checked project-relative path, or why it is refused (`E_PATH`).
pub fn check_path(rel: &str) -> Result<&Path> {
    ensure!(!rel.is_empty() && rel.len() <= 256, "E_PATH: the path is empty or longer than 256 bytes");
    ensure!(!rel.contains('\\') && !rel.contains('\0'), "E_PATH: {rel:?} has a backslash or a NUL");
    let p = Path::new(rel);
    ensure!(safefs::plain_relative(p), "E_PATH: {rel} must be a plain project-relative path");
    let parts: Vec<&str> = rel.split('/').collect();
    for seg in &parts {
        ensure!(!seg.starts_with('.'), "E_PATH: {rel}: hidden files and directories are not editable");
        ensure!(!revision::ignored(seg), "E_PATH: {rel}: the revision store ignores {seg}, so a change there would not be recorded");
    }
    if rel == PARAMS_FILE {
        return Ok(p);
    }
    ensure!(
        parts.len() >= 2 && DIRS.contains(&parts[0]),
        "E_PATH: {rel}: only files below scenes/, shared/ or assets/ (and {PARAMS_FILE}) are editable"
    );
    let ext = parts[parts.len() - 1].rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    ensure!(EXTENSIONS.contains(&ext.as_str()), "E_PATH: {rel}: only .html, .css, .js and .mjs files are editable");
    Ok(p)
}

/// The recipe lock must stay JSON with the lock schema; it can be updated, never created.
fn check_params(bytes: &[u8]) -> Result<()> {
    let v: Value = serde_json::from_slice(bytes).map_err(|_| anyhow!("E_PARAMS: {PARAMS_FILE} is not valid JSON"))?;
    ensure!(
        v["schema"] == "mosio.recipe-lock/1" && v["params"].is_object(),
        "E_PARAMS: {PARAMS_FILE} must keep schema mosio.recipe-lock/1 and a params object"
    );
    Ok(())
}

/// Write `bytes` to `rel` (atomically, no link followed). The caller holds the project lock. Returns whether the
/// file changed and its previous content (`None` for a new file) so a failed commit can put it back.
fn write(project: &Path, rel: &str, bytes: &[u8]) -> Result<(bool, Option<Vec<u8>>)> {
    let p = check_path(rel)?;
    ensure!(bytes.len() <= MAX_BYTES, "E_TOO_LARGE: {rel} is {} bytes; the limit is {MAX_BYTES}", bytes.len());
    ensure!(std::str::from_utf8(bytes).is_ok(), "E_ENCODING: {rel} is not valid UTF-8 text");
    let root = safefs::Root::open(project).map_err(|_| anyhow!("E_PATH: cannot open the project directory"))?;
    let prev = root
        .read(p, MAX_BYTES as u64)
        .map_err(|_| anyhow!("E_PATH: {rel} is not a regular file, is larger than {MAX_BYTES} bytes, or passes through a symbolic link"))?;
    if rel == PARAMS_FILE {
        ensure!(prev.is_some(), "E_PATH: {PARAMS_FILE} can be updated, not created");
        check_params(bytes)?;
    }
    if prev.as_deref() == Some(bytes) {
        return Ok((false, prev));
    }
    root.write_atomic(p, bytes, false)
        .map_err(|_| anyhow!("E_PATH: cannot write {rel} (a symbolic link on the path or a file that is not regular)"))?;
    Ok((true, prev))
}

/// The whole operation: require a base, then under the project lock verify it, write and commit. The JSON is the CLI
/// result. If the commit fails the file is put back before the lock is released.
pub fn run(project: &Path, rel: &str, bytes: &[u8], message: &str, base: &Base, meta: &CommitMeta) -> Result<Value> {
    ensure!(
        base.tree.is_some() || base.rev.is_some(),
        "E_BASE_REQUIRED: write-file needs --base-tree or --base-rev (read the file and its tree token, then retry)"
    );
    check_path(rel)?;
    ensure!(bytes.len() <= MAX_BYTES, "E_TOO_LARGE: {rel} is {} bytes; the limit is {MAX_BYTES}", bytes.len());
    let (changed, rev, created, tree) = revision::guarded(project, base, |st| {
        let (changed, prev) = write(project, rel, bytes)?;
        match st.commit_with(message, meta) {
            Ok((rev, created)) => {
                revision::note_op(project, json!({ "op": "write-file", "path": rel })).ok();
                Ok((changed, rev, created, revision::tree_token(project)?))
            }
            Err(e) => {
                if changed {
                    let root = safefs::Root::open(project)?;
                    match prev {
                        Some(old) => root.write_atomic(Path::new(rel), &old, false)?,
                        None => root.remove_file(Path::new(rel))?,
                    }
                }
                Err(e)
            }
        }
    })?;
    Ok(json!({ "ok": true, "path": rel, "changed": changed, "revision": rev.id, "created": created, "tree": tree }))
}

/// File content from stdin, at most [`MAX_BYTES`].
pub fn read_stdin() -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    std::io::stdin().take(MAX_BYTES as u64 + 1).read_to_end(&mut buf)?;
    if buf.len() > MAX_BYTES {
        bail!("E_TOO_LARGE: the content is larger than {MAX_BYTES} bytes");
    }
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;

    fn project(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mosio-editfile-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("scenes")).unwrap();
        std::fs::create_dir_all(d.join("shared")).unwrap();
        std::fs::write(
            d.join("mosio.json"),
            r#"{"mosio":0,"name":"t","width":64,"height":64,"fps":30,"scenes":[{"id":"a","src":"scenes/a.html","frames":3}]}"#,
        )
        .unwrap();
        std::fs::write(d.join("scenes/a.html"), "<h1 data-mosio-id=\"a/title\">Hello</h1>").unwrap();
        d
    }
    fn tree(d: &Path) -> Base {
        Base { tree: Some(revision::tree_token(d).unwrap()), rev: None }
    }
    fn code(e: anyhow::Error) -> String {
        e.to_string().split(':').next().unwrap().to_string()
    }
    fn go(d: &Path, rel: &str, body: &str, base: &Base) -> Result<Value> {
        run(d, rel, body.as_bytes(), "Edit", base, &CommitMeta::default())
    }

    #[test]
    fn writes_the_file_and_records_a_revision() {
        let d = project("ok");
        let r = go(&d, "scenes/a.html", "<h1 data-mosio-id=\"a/title\">Changed</h1>", &tree(&d)).unwrap();
        assert_eq!(r["changed"], true);
        assert_eq!(r["created"], true);
        assert!(std::fs::read_to_string(d.join("scenes/a.html")).unwrap().contains("Changed"));
        assert_eq!(r["tree"], revision::tree_token(&d).unwrap());
        // the revision holds the new text: a second identical write changes nothing
        let again = go(&d, "scenes/a.html", "<h1 data-mosio-id=\"a/title\">Changed</h1>", &tree(&d)).unwrap();
        assert_eq!(
            (again["changed"].clone(), again["created"].clone(), again["revision"].clone()),
            (json!(false), json!(false), r["revision"].clone())
        );
    }

    #[test]
    fn a_base_is_required_and_a_stale_base_is_a_conflict() {
        let d = project("base");
        let e = go(&d, "scenes/a.html", "x", &Base::default()).unwrap_err();
        assert_eq!(code(e), "E_BASE_REQUIRED");
        let stale = tree(&d);
        std::fs::write(d.join("shared/b.css"), "a{}").unwrap(); // another writer changes the tree
        let e = go(&d, "scenes/a.html", "mine", &stale).unwrap_err();
        assert_eq!(code(e), "E_REVISION_CONFLICT");
        assert!(std::fs::read_to_string(d.join("scenes/a.html")).unwrap().contains("Hello"), "a refused write leaves the file alone");
        let e = go(&d, "scenes/a.html", "mine", &Base { tree: None, rev: Some("deadbeefdeadbeef".into()) }).unwrap_err();
        assert_eq!(code(e), "E_REVISION_CONFLICT");
    }

    #[cfg(unix)] // plants a symlink
    #[test]
    fn symlinks_are_refused_and_nothing_outside_the_project_changes() {
        let d = project("link");
        let out = std::env::temp_dir().join(format!("mosio-editfile-outside-{}", std::process::id()));
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("secret.html"), "secret").unwrap();
        symlink(out.join("secret.html"), d.join("scenes/link.html")).unwrap();
        symlink(&out, d.join("scenes/dir")).unwrap();
        for rel in ["scenes/link.html", "scenes/dir/secret.html", "scenes/dir/new.html"] {
            let e = go(&d, rel, "pwned", &tree(&d)).unwrap_err();
            assert_eq!(code(e), "E_PATH", "{rel}");
        }
        assert_eq!(std::fs::read_to_string(out.join("secret.html")).unwrap(), "secret");
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn ignored_hidden_and_out_of_scope_paths_are_refused() {
        let d = project("paths");
        std::fs::create_dir_all(d.join("scenes/node_modules")).unwrap();
        for rel in [
            "scenes/node_modules/x.js",
            "node_modules/x.js",
            "scenes/.a.html",
            "scenes/a.html~",
            "scenes/.tmp-x.html",
            ".mosio/lock",
            "mosio.json",
            "../x.html",
            "/etc/passwd",
            "scenes//a.html",
            "scenes/a.png",
            "out/a.html",
            "other/a.html",
            "a.html",
            "recipe.lock.json", // absent: it can be updated, never created
        ] {
            let e = go(&d, rel, "x", &tree(&d)).unwrap_err();
            assert_eq!(code(e), "E_PATH", "{rel}");
        }
        assert!(!d.join("scenes/node_modules/x.js").exists());
    }

    #[test]
    fn size_and_encoding_are_capped() {
        let d = project("size");
        let big = "x".repeat(MAX_BYTES + 1);
        assert_eq!(code(go(&d, "scenes/a.html", &big, &tree(&d)).unwrap_err()), "E_TOO_LARGE");
        let e = run(&d, "scenes/a.html", &[0xff, 0xfe], "m", &tree(&d), &CommitMeta::default()).unwrap_err();
        assert_eq!(code(e), "E_ENCODING");
        assert!(go(&d, "scenes/a.html", &"x".repeat(MAX_BYTES), &tree(&d)).is_ok());
    }

    #[test]
    fn the_params_file_is_updated_in_place_and_stays_a_recipe_lock() {
        let d = project("params");
        let lock = r#"{"schema":"mosio.recipe-lock/1","recipe":{"id":"r","version":"1"},"params":{"name":"a"}}"#;
        std::fs::write(d.join(PARAMS_FILE), lock).unwrap();
        let next = lock.replace("\"a\"", "\"b\"");
        assert_eq!(go(&d, PARAMS_FILE, &next, &tree(&d)).unwrap()["changed"], true);
        assert_eq!(code(go(&d, PARAMS_FILE, "not json", &tree(&d)).unwrap_err()), "E_PARAMS");
        assert_eq!(code(go(&d, PARAMS_FILE, r#"{"schema":"other","params":{}}"#, &tree(&d)).unwrap_err()), "E_PARAMS");
    }

    #[cfg(unix)] // plants a symlink
    #[test]
    fn errors_never_name_a_host_path() {
        let d = project("leak");
        symlink("/etc/hostname", d.join("scenes/l.html")).unwrap();
        let e = go(&d, "scenes/l.html", "x", &tree(&d)).unwrap_err().to_string();
        assert!(!e.contains(d.to_str().unwrap()) && !e.contains("/tmp"), "{e}");
    }
}
