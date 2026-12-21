use super::*;

// ----------------------------------------------------------------------------------------------------- fsck

pub(super) struct Findings {
    pub(super) list: Vec<Value>,
    pub(super) totals: BTreeMap<&'static str, usize>,
}

pub(super) const PER_CODE_LIMIT: usize = 50;

impl Findings {
    fn add(&mut self, code: &'static str, object: &str, message: String, fix: &str) {
        let n = self.totals.entry(code).or_insert(0);
        *n += 1;
        if *n <= PER_CODE_LIMIT {
            self.list.push(json!({ "severity": "error", "code": code, "object": object, "message": message, "fix": fix }));
        }
    }
}

/// `mosio fsck PROJECT --remote REMOTE`: walk the remote from its refs and check that every revision record, tree,
/// file and chunk is there and (unless `quick`) hashes to its name. REMOTE is a name from `mosio remote list`, or a
/// URL or path.
pub fn fsck_remote(project: &Path, remote_name: &str, quick: bool) -> Result<Value> {
    let (name, url) = match remote::resolve(project, Some(remote_name)) {
        Ok(r) => r,
        Err(_) if remote_name.contains(std::path::is_separator) || remote_name.contains("://") => {
            (remote_name.to_string(), remote_name.to_string())
        }
        Err(e) => return Err(e),
    };
    let rem = remote::open_project(&url, false)?;
    let deep = !quick;
    let mut f = Findings { list: vec![], totals: BTreeMap::new() };
    let refs = rem.refs()?;
    let tags = rem.tags()?;
    // revisions, from the tips down (takes and tags)
    let mut recs: BTreeMap<String, Option<Revision>> = BTreeMap::new();
    let mut stack: Vec<(String, String)> = refs.iter().map(|(n, t)| (t.clone(), format!("ref {n}"))).collect();
    stack.extend(tags.iter().map(|(n, t)| (t.clone(), format!("tag {n}"))));
    while let Some((id, why)) = stack.pop() {
        if recs.contains_key(&id) {
            continue;
        }
        let rec = match rem.get(Kind::Rev, &id).and_then(|b| parse_remote_rev(&id, &b)) {
            Ok(r) => Some(r),
            Err(e) => {
                let missing = e.downcast_ref::<SyncError>().is_some_and(|s| s.code == "E_SYNC_MISSING");
                f.add(
                    "E_FSCK_REMOTE_REV",
                    &id,
                    format!("revision {id} ({why}) is {}: {e:#}", if missing { "missing on the remote" } else { "damaged on the remote" }),
                    "push the revision again from a clean copy",
                );
                None
            }
        };
        if let Some(r) = &rec {
            stack.extend(r.parents.iter().map(|p| (p.clone(), format!("parent of {id}"))));
        }
        recs.insert(id, rec);
    }
    // trees and the files they name
    let (mut trees, mut files): (BTreeSet<String>, BTreeMap<String, (String, String)>) = (BTreeSet::new(), BTreeMap::new());
    for (id, r) in &recs {
        let Some(r) = r else { continue };
        let mut st = vec![(r.tree.clone(), String::new())];
        while let Some((t, prefix)) = st.pop() {
            if !trees.insert(t.clone()) {
                continue;
            }
            let tree = rem.get(Kind::Blob, &t).and_then(|b| {
                if blake3::hash(&b).to_hex().as_str() != t {
                    return Err(hash_mismatch("tree object", &t));
                }
                serde_json::from_slice::<crate::tree::Tree>(&b).map_err(|e| sync_err("E_SYNC_PROTOCOL", format!("not a tree: {e}")))
            });
            match tree {
                Ok(tree) => {
                    for e in tree.entries {
                        let p = if prefix.is_empty() { e.name.clone() } else { format!("{prefix}/{}", e.name) };
                        if e.kind == "tree" && is_digest(&e.id) {
                            st.push((e.id, p));
                        } else if is_digest(&e.id) {
                            files.entry(e.id).or_insert((p, id.clone()));
                        }
                    }
                }
                Err(e) => f.add(
                    "E_FSCK_REMOTE_TREE",
                    &t,
                    format!("tree object {t} (revision {id}): {e:#}"),
                    "push the revision again from a clean copy",
                ),
            }
        }
    }
    // files: whole ones are checked as blobs, chunked ones as a manifest and its chunks
    let digests: Vec<String> = files.keys().cloned().collect();
    let forms = rem.stat(&digests)?;
    let (mut whole, mut chunk_of): (Vec<String>, BTreeMap<String, String>) = (vec![], BTreeMap::new());
    for d in &digests {
        let (path, rev) = &files[d];
        match forms.get(d) {
            None => f.add(
                "E_FSCK_REMOTE_BLOB_MISSING",
                d,
                format!("file {d} is missing on the remote; revision {rev} needs it for {path}"),
                "push again from a copy that has the file",
            ),
            Some(form) if form.chunked => {
                match rem.get(Kind::Manifest, d).and_then(|b| Manifest::parse(&b, d).map_err(|e| sync_err("E_SYNC_HASH", e))) {
                    Ok(m) => chunk_of.extend(m.chunks.into_iter().map(|(c, _)| (c, d.clone()))),
                    Err(e) => f.add(
                        "E_FSCK_REMOTE_BLOB_CORRUPT",
                        d,
                        format!("the chunk list of {d} ({path}): {e:#}"),
                        "push again from a clean copy",
                    ),
                }
            }
            Some(_) => whole.push(d.clone()),
        }
    }
    for d in rem.check(Kind::Blob, &whole, deep)? {
        let (path, rev) = &files[&d.id];
        if d.state == "missing" {
            f.add(
                "E_FSCK_REMOTE_BLOB_MISSING",
                &d.id,
                format!("file {} is missing on the remote; revision {rev} needs it for {path}", d.id),
                "push again from a copy that has the file",
            );
        } else {
            f.add(
                "E_FSCK_REMOTE_BLOB_CORRUPT",
                &d.id,
                format!("file {} ({path}) does not hash to its name on the remote", d.id),
                "delete it on the remote and push again",
            );
        }
    }
    let chunk_ids: Vec<String> = chunk_of.keys().cloned().collect();
    for d in rem.check(Kind::Chunk, &chunk_ids, deep)? {
        let file = &chunk_of[&d.id];
        if d.state == "missing" {
            f.add(
                "E_FSCK_REMOTE_CHUNK_MISSING",
                &d.id,
                format!("chunk {} of file {file} is missing on the remote", d.id),
                "push again from a copy that has the file",
            );
        } else {
            f.add(
                "E_FSCK_REMOTE_CHUNK_CORRUPT",
                &d.id,
                format!("chunk {} of file {file} does not hash to its name on the remote", d.id),
                "delete the chunk on the remote and push again",
            );
        }
    }
    let errors: usize = f.totals.values().sum();
    Ok(json!({
        "ok": errors == 0, "schema": "mosio.fsck/1", "remote": { "name": name, "url": rem.url() }, "deep": deep,
        "summary": { "errors": errors, "warnings": 0, "info": 0 },
        "findings": f.list,
        "totals": f.totals.iter().map(|(c, n)| (c.to_string(), json!({ "severity": "error", "count": n, "listed": (*n).min(PER_CODE_LIMIT) }))).collect::<serde_json::Map<_, _>>(),
        "stats": { "refs": refs.len(), "tags": tags.len(), "revisions": recs.len(), "trees": trees.len(), "files": digests.len(), "chunks": chunk_ids.len() },
    }))
}
