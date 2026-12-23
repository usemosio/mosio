//! Where a project keeps its scene documents: below `scenes/`, the folder the Studio and `mosio edit write-file` write
//! to. `mosio import-hyperframes` used to leave a composition with no scene boundaries as one scene at the project root
//! (`index.html`), outside every folder the editor may write and without element ids. [`migrate`] moves such a scene
//! into `scenes/` once, as a recorded revision, when the Studio opens the project (usemosio/mosio#39).

use crate::revision::{self, Author, Base, CommitMeta};
use anyhow::Result;
use regex::Regex;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::LazyLock;

/// The folder scene documents live in.
pub const DIR: &str = "scenes";

static REL_ATTR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\b(src|href)="(?:\./)?([^"/:#?][^":]*)""#).unwrap());
static REL_URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"url\((['"]?)(?:\./)?([^/'")#:][^'")]*)(['"]?)\)"#).unwrap());

/// Relative `src`/`href` attributes and CSS `url()`s made root-absolute: a document written at the project root keeps
/// resolving them to the same files once it sits in `scenes/`.
pub fn root_absolute(html: &str) -> String {
    let doc = REL_ATTR.replace_all(html, r#"$1="/$2""#);
    REL_URL.replace_all(&doc, "url($1/$2$3)").into_owned()
}

/// The file of the `n`th scene (counted from 1) with id `id`: `scenes/01-main.html`.
pub fn file_for(n: usize, id: &str) -> String {
    format!("{DIR}/{n:02}-{id}.html")
}

/// A scene document directly at the project root (`index.html`), which the editor cannot write.
fn at_root(src: &str) -> bool {
    !src.contains('/') && !src.contains('\\') && src.to_ascii_lowercase().ends_with(".html")
}

/// `(position, id, src)` of every scene of the manifest whose document sits at the project root.
fn root_scenes(manifest: &Value) -> Vec<(usize, String, String)> {
    manifest["scenes"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(i, s)| {
            let src = s["src"].as_str().filter(|s| at_root(s))?;
            Some((i, s["id"].as_str()?.to_string(), src.to_string()))
        })
        .collect()
}

const MAX_BYTES: u64 = 16 << 20;

/// Move every scene document at the project root into `scenes/` (relative URLs made root-absolute), point
/// `mosio.json` at the new files, add `data-mosio-id`s to text elements that have none, and record it all as one
/// revision. `Ok(None)` when there is nothing to move, or when the working tree has changes that are not recorded
/// yet (the move would sweep them into its own revision; it waits for a clean tree instead). Takes the project lock.
pub fn migrate(dir: &Path) -> Result<Option<Value>> {
    let read_manifest = || -> Option<(String, Value)> {
        let text = std::fs::read_to_string(dir.join("mosio.json")).ok()?;
        let v = serde_json::from_str(&text).ok()?;
        Some((text, v))
    };
    // the common case, a project already laid out, costs one manifest read and no lock
    if read_manifest().is_none_or(|(_, m)| root_scenes(&m).is_empty()) {
        return Ok(None);
    }
    revision::guarded(dir, &Base::default(), |st| {
        let Some((text, manifest)) = read_manifest() else { return Ok(None) };
        let todo = root_scenes(&manifest);
        if todo.is_empty() {
            return Ok(None);
        }
        if st.head_tree().is_some_and(|head| revision::tree_token(dir).is_ok_and(|now| now != head)) {
            return Ok(Some(json!({ "moved": [], "skipped": "the working tree has changes that are not recorded yet" })));
        }
        let root = crate::safefs::Root::open(dir)?;
        // every file this may change, as it was (None: did not exist), put back if the revision cannot be recorded;
        // the id pass may touch any scene
        let mut before: Vec<(String, Option<Vec<u8>>)> = vec![("mosio.json".into(), Some(text.as_bytes().to_vec()))];
        for s in manifest["scenes"].as_array().into_iter().flatten().filter_map(|s| s["src"].as_str()) {
            if crate::safefs::plain_relative(Path::new(s)) && !before.iter().any(|(f, _)| f == s) {
                before.push((s.to_string(), root.read(Path::new(s), MAX_BYTES)?));
            }
        }
        let mut new_text = text;
        let mut moved = Vec::new();
        for (i, id, src) in &todo {
            let to = file_for(i + 1, id);
            let Some(html) = root.read(Path::new(src), MAX_BYTES)?.and_then(|b| String::from_utf8(b).ok()) else { continue };
            // the manifest names the scene as written, `"src": "index.html"`, exactly once
            let pat = Regex::new(&format!(r#""src"(\s*):(\s*)"{}""#, regex::escape(src)))?;
            if root.read(Path::new(&to), MAX_BYTES)?.is_some() || pat.find_iter(&new_text).count() != 1 {
                continue;
            }
            before.push((to.clone(), None));
            new_text = pat.replace(&new_text, format!(r#""src"$1:$2"{to}""#).as_str()).into_owned();
            moved.push((id.clone(), src.clone(), to, html));
        }
        if moved.is_empty() {
            return Ok(None);
        }
        let result = (|| -> Result<Value> {
            root.mkdir_all(Path::new(DIR))?;
            for (_, _, to, html) in &moved {
                root.write_atomic(Path::new(to), root_absolute(html).as_bytes(), false)?;
            }
            root.write_atomic(Path::new("mosio.json"), new_text.as_bytes(), false)?;
            let now: Value = serde_json::from_str(&new_text)?;
            for (_, from, _, _) in &moved {
                if !now["scenes"].as_array().is_some_and(|l| l.iter().any(|s| s["src"] == from.as_str())) {
                    root.remove_file(Path::new(from))?;
                }
            }
            // what the importer now does for every scene: give text elements an id an inline edit can address
            crate::compile::ids(&crate::project::Project::load(dir)?, dir, true)?;
            let meta = CommitMeta { author: Some(Author::parse("system:mosio")?), ..CommitMeta::default() };
            let (rev, _) = st.commit_with("Move the scene into scenes/ so the Studio can edit it", &meta)?;
            let moved: Vec<Value> = moved.iter().map(|(id, from, to, _)| json!({ "scene": id, "from": from, "to": to })).collect();
            Ok(json!({ "moved": moved, "revision": rev.id }))
        })();
        result.map(Some).inspect_err(|_| {
            for (f, old) in &before {
                let _ = match old {
                    Some(b) => root.write_atomic(Path::new(f), b, false),
                    None => root.remove_file(Path::new(f)),
                };
            }
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const OLD: &str = r#"<!doctype html><html><head><link rel="stylesheet" href="style.css"><style>.b{background:url('./bg.png')}</style></head>
<body><div data-composition-id="main" data-width="640" data-height="360" data-duration="2"><h1 class="b">Hello</h1><img src="logo.png">
<a href="https://example.com/x">link</a></div><script>document.title = "<span>not an element</span>";</script></body></html>"#;

    /// a project as `mosio import-hyperframes` laid it out before #39: the one scene at the root, recorded in history
    fn old_project() -> (tempfile::TempDir, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("p");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(
            d.join("mosio.json"),
            r#"{
  "mosio": 1,
  "name": "p",
  "width": 640,
  "height": 360,
  "fps": 30,
  "assets": ["bg.png", "logo.png", "style.css"],
  "scenes": [
    {
      "id": "main",
      "src": "index.html",
      "frames": 60
    }
  ]
}"#,
        )
        .unwrap();
        std::fs::write(d.join("index.html"), OLD).unwrap();
        for f in ["bg.png", "logo.png", "style.css"] {
            std::fs::write(d.join(f), "x").unwrap();
        }
        revision::guarded(&d, &Base::default(), |st| st.commit("Import")).unwrap();
        (t, d)
    }

    #[test]
    fn an_old_root_scene_moves_into_scenes_with_ids_as_one_revision() {
        let (_t, d) = old_project();
        let r = migrate(&d).unwrap().unwrap();
        assert_eq!(r["moved"], json!([{ "scene": "main", "from": "index.html", "to": "scenes/01-main.html" }]));
        assert!(!d.join("index.html").exists());
        let m: Value = serde_json::from_str(&std::fs::read_to_string(d.join("mosio.json")).unwrap()).unwrap();
        assert_eq!(m["scenes"][0]["src"], "scenes/01-main.html");
        assert_eq!(m["assets"], json!(["bg.png", "logo.png", "style.css"]), "the rest of the manifest is left as written");
        let html = std::fs::read_to_string(d.join("scenes/01-main.html")).unwrap();
        for want in [r#"href="/style.css""#, "url('/bg.png')", r#"src="/logo.png""#, r#"href="https://example.com/x""#] {
            assert!(html.contains(want), "{want} in {html}");
        }
        assert!(html.contains(r#"<h1 data-mosio-id="main/h1-1" class="b">Hello</h1>"#), "{html}");
        assert!(html.contains(r#""<span>not an element</span>""#), "markup inside a script is left alone: {html}");
        // recorded: the tree is clean, HEAD is the new revision, and the Studio's save path now accepts the scene
        let st = revision::Store::open(&d).unwrap();
        assert_eq!(st.head().as_deref(), r["revision"].as_str());
        assert_eq!(st.head_tree(), Some(revision::tree_token(&d).unwrap()));
        crate::editfile::check_path("scenes/01-main.html").unwrap();
        let base = Base { tree: Some(revision::tree_token(&d).unwrap()), rev: None };
        let saved =
            crate::editfile::run(&d, "scenes/01-main.html", html.replace("Hello", "Hi").as_bytes(), "Edit", &base, &CommitMeta::default())
                .unwrap();
        assert_eq!(saved["changed"], true);
        // once is enough
        assert!(migrate(&d).unwrap().is_none());
    }

    #[test]
    fn a_tree_with_unrecorded_changes_is_left_alone() {
        let (_t, d) = old_project();
        std::fs::write(d.join("index.html"), OLD.replace("Hello", "Draft")).unwrap();
        let r = migrate(&d).unwrap().unwrap();
        assert_eq!(r["moved"], json!([]));
        assert!(d.join("index.html").exists() && !d.join("scenes").exists());
    }

    #[test]
    fn a_project_laid_out_already_is_not_touched() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        std::fs::create_dir_all(d.join("scenes")).unwrap();
        std::fs::write(
            d.join("mosio.json"),
            r#"{"mosio":1,"name":"p","width":64,"height":64,"fps":30,"scenes":[{"id":"a","src":"scenes/a.html","frames":3}]}"#,
        )
        .unwrap();
        std::fs::write(d.join("scenes/a.html"), "<h1>Hi</h1>").unwrap();
        assert!(migrate(d).unwrap().is_none());
        assert!(!d.join(".mosio").exists(), "no lock, no history: only the manifest was read");
        assert_eq!(std::fs::read_to_string(d.join("scenes/a.html")).unwrap(), "<h1>Hi</h1>");
    }
}
