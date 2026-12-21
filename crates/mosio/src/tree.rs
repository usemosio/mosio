//! `mosio.tree/1`: a directory listing stored as an object in the blob store.
//!
//! A tree is `{"schema":"mosio.tree/1","entries":[{"name","kind","id"}, ...]}` in compact JSON with the entries sorted
//! by the bytes of their names, and its id is the BLAKE3-256 of exactly those bytes (the same keyspace as file blobs,
//! so one store, one gc). `kind` is `blob` (a file: `id` is the BLAKE3 of its bytes, the digest the render cache uses)
//! or `tree` (a subdirectory). Identical directories share an object, and a change to one file rewrites only the
//! objects on its path. Empty directories are not representable (the project tree never had them).
//!
//! A tree that is not in exactly this canonical form is refused when read, so an id names one tree and one only.

use crate::revision::TREE_SCHEMA;
use crate::store::{BlobStore, is_digest};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Deepest directory nesting a tree may have.
pub const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub name: String,
    pub kind: String,
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tree {
    pub schema: String,
    pub entries: Vec<Entry>,
}

#[derive(Default)]
struct Node {
    files: BTreeMap<String, String>,
    dirs: BTreeMap<String, Node>,
}

fn insert(node: &mut Node, parts: &[&str], digest: &str, whole: &str) -> Result<()> {
    match parts {
        [] => bail!("E_TREE: empty path"),
        [name] => {
            ensure!(!node.dirs.contains_key(*name), "E_TREE: {whole:?} is both a file and a directory");
            node.files.insert((*name).to_string(), digest.to_string());
        }
        [dir, rest @ ..] => {
            ensure!(!node.files.contains_key(*dir), "E_TREE: {whole:?} is below a file");
            insert(node.dirs.entry((*dir).to_string()).or_default(), rest, digest, whole)?;
        }
    }
    Ok(())
}

pub fn encode(mut entries: Vec<Entry>) -> Result<Vec<u8>> {
    entries.sort_by(|a, b| a.name.as_bytes().cmp(b.name.as_bytes()));
    Ok(serde_json::to_vec(&Tree { schema: TREE_SCHEMA.into(), entries })?)
}

fn put(store: &dyn BlobStore, node: &Node) -> Result<String> {
    let mut entries: Vec<Entry> = node.files.iter().map(|(n, d)| Entry { name: n.clone(), kind: "blob".into(), id: d.clone() }).collect();
    for (n, child) in &node.dirs {
        entries.push(Entry { name: n.clone(), kind: "tree".into(), id: put(store, child)? });
    }
    let bytes = encode(entries)?;
    let id = blake3::hash(&bytes).to_hex().to_string();
    store.put(&id, &bytes)?;
    Ok(id)
}

/// Write the tree objects of a flat `path -> digest` map into `store`; returns the root tree's id.
pub fn write(store: &dyn BlobStore, files: &BTreeMap<String, String>) -> Result<String> {
    let mut root = Node::default();
    for (path, digest) in files {
        ensure!(is_digest(digest), "E_TREE: {path:?} has no valid blob digest");
        let parts: Vec<&str> = path.split('/').collect();
        ensure!(parts.iter().all(|p| valid_name(p)), "E_TREE: {path:?} is not a plain relative path");
        insert(&mut root, &parts, digest, path)?;
    }
    put(store, &root)
}

fn valid_name(n: &str) -> bool {
    !n.is_empty() && n != "." && n != ".." && !n.contains(['/', '\\', '\0'])
}

/// One tree object, verified: its bytes hash to `id`, it parses, it is in canonical form, every name is plain and
/// sorted without duplicates, every id is a digest.
pub fn read(store: &dyn BlobStore, id: &str) -> Result<Tree> {
    ensure!(is_digest(id), "E_TREE: {id:?} is not a tree id");
    let bytes = store.get(id).map_err(|e| anyhow::anyhow!("E_TREE: tree object {id} is unusable: {e}"))?;
    let t: Tree = serde_json::from_slice(&bytes).map_err(|e| anyhow::anyhow!("E_TREE: tree object {id} is not a tree: {e}"))?;
    ensure!(t.schema == TREE_SCHEMA, "E_TREE: tree object {id} has schema {:?}, this engine reads {TREE_SCHEMA}", t.schema);
    ensure!(
        encode(t.entries.clone())? == bytes,
        "E_TREE: tree object {id} is not in canonical form (entries must be sorted, compact JSON)"
    );
    let mut last: Option<&str> = None;
    for e in &t.entries {
        ensure!(valid_name(&e.name), "E_TREE: tree object {id} has the entry name {:?}", e.name);
        ensure!(last != Some(e.name.as_str()), "E_TREE: tree object {id} lists {:?} twice", e.name);
        ensure!(matches!(e.kind.as_str(), "blob" | "tree"), "E_TREE: tree object {id} has an entry of kind {:?}", e.kind);
        ensure!(is_digest(&e.id), "E_TREE: tree object {id} has an entry with a bad id");
        last = Some(&e.name);
    }
    Ok(t)
}

/// Walk the tree under `root`: every tree object id met (the root first) in `trees`, every file as `path -> digest`.
pub fn walk(store: &dyn BlobStore, root: &str, trees: &mut Vec<String>, files: &mut BTreeMap<String, String>) -> Result<()> {
    fn go(
        store: &dyn BlobStore,
        id: &str,
        prefix: &str,
        depth: usize,
        trees: &mut Vec<String>,
        files: &mut BTreeMap<String, String>,
    ) -> Result<()> {
        ensure!(depth <= MAX_DEPTH, "E_TREE: tree {id} is nested deeper than {MAX_DEPTH} directories");
        trees.push(id.to_string());
        for e in read(store, id)?.entries {
            let path = if prefix.is_empty() { e.name.clone() } else { format!("{prefix}/{}", e.name) };
            if e.kind == "tree" {
                go(store, &e.id, &path, depth + 1, trees, files)?;
            } else {
                files.insert(path, e.id);
            }
        }
        Ok(())
    }
    go(store, root, "", 0, trees, files)
}

/// The flat `path -> digest` map of the tree under `root`.
pub fn flatten(store: &dyn BlobStore, root: &str) -> Result<BTreeMap<String, String>> {
    let (mut trees, mut files) = (Vec::new(), BTreeMap::new());
    walk(store, root, &mut trees, &mut files)?;
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::safefs::Root;
    use crate::store::FsBlobStore;

    fn store(tag: &str) -> (FsBlobStore, std::path::PathBuf) {
        let d = std::env::temp_dir().join(format!("mosio-tree-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        (FsBlobStore::new(Root::open(&d).unwrap(), d.clone()), d)
    }

    fn dg(s: &str) -> String {
        blake3::hash(s.as_bytes()).to_hex().to_string()
    }

    fn files() -> BTreeMap<String, String> {
        [("mosio.json", "m"), ("scenes/a.html", "a"), ("scenes/b.html", "b"), ("assets/img/x.png", "x"), ("assets/y.mp4", "y")]
            .into_iter()
            .map(|(p, c)| (p.to_string(), dg(c)))
            .collect()
    }

    #[test]
    fn a_tree_round_trips_and_is_nested_by_directory() {
        let (s, d) = store("round");
        let root = write(&s, &files()).unwrap();
        assert_eq!(flatten(&s, &root).unwrap(), files());
        let t = read(&s, &root).unwrap();
        let names: Vec<&str> = t.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["assets", "mosio.json", "scenes"]);
        assert_eq!(t.entries[0].kind, "tree");
        // the same files give the same root; the root is the hash of its bytes
        assert_eq!(write(&s, &files()).unwrap(), root);
        assert_eq!(blake3::hash(&s.get(&root).unwrap()).to_hex().as_str(), root);
        // a change to one file leaves the other directory's object alone
        let mut f2 = files();
        f2.insert("scenes/a.html".into(), dg("a2"));
        let root2 = write(&s, &f2).unwrap();
        assert_ne!(root2, root);
        let (a, b) = (read(&s, &root).unwrap(), read(&s, &root2).unwrap());
        assert_eq!(a.entries[0], b.entries[0], "assets/ is the same object in both");
        assert_ne!(a.entries[2], b.entries[2]);
        // no files at all is a tree too
        assert!(flatten(&s, &write(&s, &BTreeMap::new()).unwrap()).unwrap().is_empty());
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn a_tree_that_is_not_canonical_or_not_a_tree_is_refused() {
        let (s, d) = store("bad");
        let put = |b: &[u8]| {
            let id = dg(std::str::from_utf8(b).unwrap());
            s.put(&id, b).unwrap();
            id
        };
        let e = |n: &str| format!(r#"{{"name":"{n}","kind":"blob","id":"{}"}}"#, dg("c"));
        let unsorted = put(format!(r#"{{"schema":"mosio.tree/1","entries":[{},{}]}}"#, e("b"), e("a")).as_bytes());
        let spaced = put(format!(r#"{{ "schema":"mosio.tree/1","entries":[{}]}}"#, e("a")).as_bytes());
        let dup = put(format!(r#"{{"schema":"mosio.tree/1","entries":[{},{}]}}"#, e("a"), e("a")).as_bytes());
        let dotdot = put(format!(r#"{{"schema":"mosio.tree/1","entries":[{}]}}"#, e("..")).as_bytes());
        let slash = put(format!(r#"{{"schema":"mosio.tree/1","entries":[{}]}}"#, e("a/b")).as_bytes());
        let other = put(br#"{"schema":"mosio.tree/9","entries":[]}"#);
        let junk = put(b"not json");
        for (what, id) in [
            ("unsorted", unsorted),
            ("spaced", spaced),
            ("dup", dup),
            ("dotdot", dotdot),
            ("slash", slash),
            ("schema", other),
            ("junk", junk),
        ] {
            let err = read(&s, &id).unwrap_err().to_string();
            assert!(err.starts_with("E_TREE"), "{what}: {err}");
        }
        assert!(read(&s, &dg("never stored")).unwrap_err().to_string().starts_with("E_TREE"), "missing");
        assert!(read(&s, "../x").unwrap_err().to_string().starts_with("E_TREE"));
        // a file and a directory of the same name cannot be built
        let clash: BTreeMap<String, String> = [("a".to_string(), dg("1")), ("a/b".to_string(), dg("2"))].into();
        assert!(write(&s, &clash).unwrap_err().to_string().starts_with("E_TREE"));
        let outside: BTreeMap<String, String> = [("../x".to_string(), dg("1"))].into();
        assert!(write(&s, &outside).is_err());
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn a_deep_tree_is_bounded() {
        let (s, d) = store("deep");
        let path = vec!["d"; MAX_DEPTH + 2].join("/") + "/f";
        let f: BTreeMap<String, String> = [(path, dg("1"))].into();
        let root = write(&s, &f).unwrap();
        assert!(flatten(&s, &root).unwrap_err().to_string().contains("deeper"));
        std::fs::remove_dir_all(d).ok();
    }
}
