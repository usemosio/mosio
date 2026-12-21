//! Dedupe measurement for the chunked store (not run by default).
//!
//! `scripts/dedupe-report.sh` builds pairs of project trees (`<dir>/<case>/a/` and `<dir>/<case>/b/`: a trim with
//! stream copy, a re-encode, a png swap, a glb edit) and runs this test with `MOSIO_DEDUPE_DIR=<dir>`. For each case
//! the `a` tree is stored in an empty store, then the `b` tree, and the report says how much of `b` was already there:
//! `shared` is the share of `b`'s bytes that lives in chunks (or whole blobs) the `a` tree already stored, `new_bytes`
//! what the `b` tree added on disk. The result is printed as JSON lines and, with `MOSIO_DEDUPE_OUT=<file>`, written there.
//!
//! The numbers depend on the material, so they are only meaningful on the footage a user really records.
//! TODO: re-measure on real phone recordings before the ADR is amended.

use crate::store::{BlobStore, FsBlobStore};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
    v.sort();
    v
}

fn stored_bytes(s: &FsBlobStore) -> u64 {
    s.list().unwrap().iter().map(|b| b.size).sum::<u64>() + s.list_chunks().unwrap().iter().map(|c| c.size).sum::<u64>()
}

/// `(logical bytes, bytes of it already stored)` for one file about to be stored.
fn put_measured(s: &FsBlobStore, f: &Path, have: &mut BTreeSet<String>) -> (u64, u64) {
    let len = std::fs::metadata(f).unwrap().len();
    let id = s.put_tracked(f, None).unwrap();
    match s.manifest_of(&id) {
        Some(m) => {
            let mut shared = 0;
            for (c, n) in &m.chunks {
                if !have.insert(c.clone()) {
                    shared += n;
                }
            }
            (len, shared)
        }
        None => (len, if have.insert(id) { 0 } else { len }),
    }
}

#[test]
#[ignore = "needs MOSIO_DEDUPE_DIR (see scripts/dedupe-report.sh)"]
fn dedupe_report() {
    let Ok(root) = std::env::var("MOSIO_DEDUPE_DIR") else { panic!("set MOSIO_DEDUPE_DIR") };
    let mut cases: Vec<PathBuf> = std::fs::read_dir(&root).unwrap().flatten().map(|e| e.path()).filter(|p| p.join("a").is_dir()).collect();
    cases.sort();
    let mut lines = Vec::new();
    for c in cases {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path().to_path_buf();
        let s = FsBlobStore::new(crate::safefs::Root::open(&d).unwrap(), d.clone());
        let mut have = BTreeSet::new();
        let a_total: u64 = files(&c.join("a")).iter().map(|f| put_measured(&s, f, &mut have).0).sum();
        let before = stored_bytes(&s);
        let (mut total, mut shared) = (0u64, 0u64);
        for f in files(&c.join("b")) {
            let (t, sh) = put_measured(&s, &f, &mut have);
            total += t;
            shared += sh;
        }
        let new_bytes = stored_bytes(&s) - before;
        let v = serde_json::json!({
            "case": c.file_name().unwrap().to_string_lossy(),
            "a_bytes": a_total, "b_bytes": total, "b_shared_bytes": shared,
            "shared": (shared as f64 / total.max(1) as f64 * 1000.0).round() / 1000.0,
            "new_bytes_on_disk": new_bytes,
        });
        eprintln!("{v}");
        lines.push(v.to_string());
    }
    if let Ok(out) = std::env::var("MOSIO_DEDUPE_OUT") {
        std::fs::write(out, lines.join("\n") + "\n").unwrap();
    }
}
