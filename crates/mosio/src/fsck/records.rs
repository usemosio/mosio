//! The revision records part of the fsck scan.

use super::*;

/// Per blob digest: the first revision and path that use it, and how many revisions do.
pub(super) type BlobUses = BTreeMap<String, (String, String, usize)>;

/// Checks every revision record: its id, tree and blobs, and that each parent has a record. Returns the records and
/// their blob uses.
pub(super) fn revision_records(st: &Store, f: &mut Findings) -> (BTreeMap<String, Rec>, BlobUses) {
    let dir = st.dir();
    let store = st.cache().blobs();
    // ---- revision records
    let mut stems = BTreeSet::new();
    if let Ok(rd) = std::fs::read_dir(dir.join(".mosio/revs")) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if let Some(id) = n.strip_suffix(".json").filter(|i| is_rev_id(i)) {
                stems.insert(id.to_string());
            }
        }
    }
    let mut recs: BTreeMap<String, Rec> = BTreeMap::new();
    // digest -> (first revision, path, number of revisions)
    let mut uses: BTreeMap<String, (String, String, usize)> = BTreeMap::new();
    let mut legacy = 0usize;
    for id in &stems {
        let rel = format!(".mosio/revs/{id}.json");
        let Some(v) = revision::read_small(dir, &rel, MAX_REVISION_BYTES).and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else {
            f.add(
                Sev::Error,
                "E_FSCK_REV_UNREADABLE",
                Some(id),
                format!("{rel} is missing, unreadable or not JSON"),
                "restore the record from a backup; if it cannot be restored, `mosio migrate --quarantine ID` moves a record aside on a store that has not migrated yet",
            );
            continue;
        };
        let parents: Vec<String> = match (v.get("parents"), v.get("parent")) {
            (Some(p), _) => p.as_array().map(|a| a.iter().filter_map(|x| s(x).map(String::from)).collect()).unwrap_or_default(),
            (None, Some(p)) => s(p).map(String::from).into_iter().collect(),
            _ => vec![],
        };
        let schema = s(&v["schema"]);
        let mut blobs: BTreeSet<String> = BTreeSet::new();
        let files: BTreeMap<String, String> = if schema == Some(REVISION_SCHEMA) {
            let tree = s(&v["tree"]).unwrap_or("");
            if s(&v["id"]) != Some(id.as_str()) || revision_id(tree, &parents) != *id {
                f.add(
                    Sev::Error,
                    "E_FSCK_REV_ID",
                    Some(id),
                    format!("revision {id}: its id is not the hash of its tree and parents (the record was edited or damaged)"),
                    "restore the record from a backup",
                );
            }
            let (mut tobjs, mut fmap) = (Vec::new(), BTreeMap::new());
            match crate::tree::walk(store, tree, &mut tobjs, &mut fmap) {
                Err(e) => {
                    f.add(
                        Sev::Error,
                        "E_FSCK_TREE",
                        Some(id),
                        format!("revision {id}: {e:#}"),
                        "restore .mosio/cache/cas (the tree objects) and the record from a backup",
                    );
                    BTreeMap::new()
                }
                Ok(()) => {
                    if s(&v["tree_token"]) != tree_id(&fmap).ok().as_deref() {
                        f.add(
                            Sev::Error,
                            "E_FSCK_REV_TREE",
                            Some(id),
                            format!("revision {id}: its tree token does not match the files of its tree"),
                            "restore the record from a backup",
                        );
                    }
                    for t in tobjs {
                        uses.entry(t.clone()).or_insert_with(|| (id.clone(), "(tree object)".into(), 0)).2 += 1;
                        blobs.insert(t);
                    }
                    fmap
                }
            }
        } else if let Some(files) = v["files"].as_object() {
            if schema.is_none() {
                legacy += 1;
            } else {
                if schema != Some(REVISION_SCHEMA_V1) {
                    f.add(
                        Sev::Error,
                        "E_FSCK_REV_UNREADABLE",
                        Some(id),
                        format!("{rel} has schema {}, this engine reads {REVISION_SCHEMA} and {REVISION_SCHEMA_V1}", v["schema"]),
                        "use the mosio version that wrote the store",
                    );
                }
                let tree = s(&v["tree"]).unwrap_or("");
                if s(&v["id"]) != Some(id.as_str()) || revision::revision_id_v1(tree, &parents) != *id {
                    f.add(
                        Sev::Error,
                        "E_FSCK_REV_ID",
                        Some(id),
                        format!("revision {id}: its id is not the hash of its tree and parents (the record was edited or damaged)"),
                        "restore the record from a backup",
                    );
                }
                let map: BTreeMap<String, String> = files.iter().filter_map(|(k, d)| Some((k.clone(), s(d)?.to_string()))).collect();
                if tree_id(&map).ok().as_deref() != Some(tree) {
                    f.add(
                        Sev::Error,
                        "E_FSCK_REV_TREE",
                        Some(id),
                        format!("revision {id}: its tree id does not match its file list"),
                        "restore the record from a backup",
                    );
                }
            }
            let mut ok = BTreeMap::new();
            for (path, d) in files {
                match s(d).filter(|d| is_digest(d)) {
                    Some(d) => {
                        ok.insert(path.clone(), d.to_string());
                    }
                    None => f.add(
                        Sev::Error,
                        "E_FSCK_REV_UNREADABLE",
                        Some(id),
                        format!("revision {id}: file {path:?} has no valid blob digest"),
                        "restore the record from a backup",
                    ),
                }
            }
            ok
        } else {
            f.add(
                Sev::Error,
                "E_FSCK_REV_UNREADABLE",
                Some(id),
                format!("{rel} has no `files` object and is not a {REVISION_SCHEMA} record"),
                "restore the record from a backup",
            );
            BTreeMap::new()
        };
        for (path, d) in &files {
            if check_revision_path(path).is_err() {
                f.add(
                    Sev::Error,
                    "E_FSCK_REV_PATH",
                    Some(id),
                    format!("revision {id} names {path:?}, which is not a tracked project path; a rollback would refuse it"),
                    "restore the record from a backup",
                );
            }
            let u = uses.entry(d.clone()).or_insert_with(|| (id.clone(), path.clone(), 0));
            u.2 += 1;
            blobs.insert(d.clone());
        }
        recs.insert(id.clone(), Rec { parents, blobs });
    }
    if legacy > 0 {
        f.add(
            Sev::Info,
            "I_FSCK_LEGACY",
            None,
            format!("{legacy} revision record(s) are in the pre-migration format; their ids and trees were not checked"),
            "run any mosio command that writes (for example `mosio commit`) to migrate the store",
        );
    }
    for (id, r) in &recs {
        for p in &r.parents {
            if !recs.contains_key(p) {
                f.add(
                    Sev::Error,
                    "E_FSCK_PARENT_MISSING",
                    Some(id),
                    format!("revision {id} has parent {p}, which has no record"),
                    "restore the parent record from a backup; the history before it cannot be rolled back to",
                );
            }
        }
    }
    (recs, uses)
}
