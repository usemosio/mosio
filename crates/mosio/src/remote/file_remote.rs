//! `Remote` for `FileRemote`.

use super::*;

impl Remote for FileRemote {
    fn url(&self) -> String {
        self.dir.display().to_string()
    }

    fn refs(&self) -> Result<BTreeMap<String, String>> {
        Ok(self.heads.list().map_err(|e| ref_err(e, "heads"))?.into_iter().collect())
    }

    fn tags(&self) -> Result<BTreeMap<String, String>> {
        Ok(self.tags.list().map_err(|e| ref_err(e, "tags"))?.into_iter().collect())
    }

    fn negotiate(&self, wants: &[String], haves: &[String]) -> Result<Vec<String>> {
        Self::check_ids(Kind::Rev, wants)?;
        Self::check_ids(Kind::Rev, haves)?;
        let mut have = BTreeSet::new();
        let mut stack: Vec<String> = haves.iter().filter(|h| self.rev_exists(h)).cloned().collect();
        while let Some(c) = stack.pop() {
            if have.len() > MAX_WALK {
                break;
            }
            if have.insert(c.clone()) {
                stack.extend(self.parents(&c));
            }
        }
        // parents first: an iterative post-order walk from every want
        let mut out: Vec<String> = Vec::new();
        let mut done: BTreeSet<String> = BTreeSet::new();
        for w in wants {
            if have.contains(w) || done.contains(w) || !self.rev_exists(w) {
                continue;
            }
            let mut st: Vec<(String, bool)> = vec![(w.clone(), false)];
            while let Some((c, expanded)) = st.pop() {
                if expanded {
                    if done.insert(c.clone()) {
                        out.push(c);
                    }
                    continue;
                }
                if have.contains(&c) || done.contains(&c) || !self.rev_exists(&c) {
                    continue;
                }
                if out.len() + st.len() > MAX_WALK {
                    return Err(sync_err("E_SYNC_PROTOCOL", "the history is too long to negotiate"));
                }
                st.push((c.clone(), true));
                for p in self.parents(&c) {
                    st.push((p, false));
                }
            }
        }
        Ok(out)
    }

    fn missing(&self, kind: Kind, ids: &[String]) -> Result<Vec<String>> {
        Self::check_ids(kind, ids)?;
        Ok(ids
            .iter()
            .filter(|id| match kind {
                Kind::Rev => !self.rev_exists(id),
                Kind::Blob | Kind::Manifest => !self.blobs.has(id).unwrap_or(false),
                Kind::Chunk => !self.blobs.has_chunk(id),
            })
            .cloned()
            .collect())
    }

    fn stat(&self, ids: &[String]) -> Result<BTreeMap<String, Form>> {
        Self::check_ids(Kind::Blob, ids)?;
        Ok(ids.iter().filter_map(|id| self.blobs.form_of(id).map(|(chunked, size)| (id.clone(), Form { chunked, size }))).collect())
    }

    fn put(&self, kind: Kind, id: &str, bytes: &[u8]) -> Result<bool> {
        Self::check_ids(kind, &[id.to_string()])?;
        if bytes.len() as u64 > MAX_OBJECT {
            return Err(sync_err("E_SYNC_LIMIT", format!("{} bytes is over the {MAX_OBJECT} byte limit of one object", bytes.len())));
        }
        match kind {
            Kind::Rev => self.put_rev(id, bytes),
            Kind::Blob => Ok(self.blobs.put(id, bytes).map_err(|e| store_err(e, id))? == crate::store::PutOutcome::Stored),
            Kind::Manifest => Ok(self.blobs.put_manifest(id, bytes).map_err(|e| store_err(e, id))? == crate::store::PutOutcome::Stored),
            Kind::Chunk => Ok(self.blobs.put_chunk_checked(id, bytes).map_err(|e| store_err(e, id))? == crate::store::PutOutcome::Stored),
        }
    }

    fn get(&self, kind: Kind, id: &str) -> Result<Vec<u8>> {
        Self::check_ids(kind, &[id.to_string()])?;
        let what = format!("{} {id}", kind.name());
        match kind {
            Kind::Rev => self.rev_bytes(id)?.ok_or_else(|| sync_err("E_SYNC_MISSING", format!("{what} is not on the remote"))),
            Kind::Blob => match self.blobs.form_of(id) {
                Some((true, _)) => Err(sync_err("E_SYNC_PROTOCOL", format!("blob {id} is chunked; ask for its manifest and chunks"))),
                Some((false, size)) if size > MAX_OBJECT => {
                    Err(sync_err("E_SYNC_LIMIT", format!("blob {id} is too large for one request")))
                }
                _ => self.blobs.get(id).map_err(|e| store_err(e, &what)),
            },
            Kind::Manifest => {
                self.blobs.manifest_bytes(id).ok_or_else(|| sync_err("E_SYNC_MISSING", format!("{what} is not on the remote")))
            }
            Kind::Chunk => self.blobs.get_chunk(id).map_err(|e| store_err(e, &what)),
        }
    }

    fn cas_ref(&self, name: &str, old: Option<&str>, new: &str, force: bool, who: &str) -> Result<()> {
        self.cas_named(false, name, old, new, force, who)
    }

    fn cas_tag(&self, name: &str, old: Option<&str>, new: &str, force: bool, who: &str) -> Result<()> {
        self.cas_named(true, name, old, new, force, who)
    }

    fn upload_offset(&self, id: &str) -> Result<u64> {
        Self::check_ids(Kind::Blob, &[id.to_string()])?;
        Ok(self.blobs.partial_len(id))
    }

    fn put_blob_stream(&self, id: &str, total: u64, offset: u64, src: &mut dyn Read) -> Result<u64> {
        Self::check_ids(Kind::Blob, &[id.to_string()])?;
        if total > self.limits.max_blob {
            return Err(self.limits.too_big(&format!("file {id}"), total));
        }
        if offset > total {
            return Err(sync_err("E_SYNC_PROTOCOL", format!("the upload of {id} starts at {offset}, past its {total} bytes")));
        }
        if self.blobs.has(id).unwrap_or(false) && self.blobs.manifest_of(id).is_none() {
            return Ok(total); // already here (a blob is only ever published whole)
        }
        let mut part = self.blobs.open_partial(id).map_err(|e| store_err(e, id))?;
        let held = part.held();
        if offset == 0 && held > 0 {
            part.restart().map_err(|e| store_err(e, id))?;
        } else if held != offset {
            return Err(offset_mismatch(held, offset));
        }
        let mut buf = vec![0u8; STREAM_BLOCK];
        let mut left = total - offset;
        while left > 0 {
            let want = buf.len().min(left as usize);
            let n = match src.read(&mut buf[..want]) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(sync_err("E_REMOTE_UNREACHABLE", format!("reading the upload of {id}: {e}"))),
            };
            std::io::Write::write_all(&mut part, &buf[..n])
                .map_err(|e| sync_err("E_REMOTE_STORE", format!("writing the upload of {id}: {e}")))?;
            left -= n as u64;
        }
        let now = part.held();
        if now < total {
            return Ok(now);
        }
        self.blobs.finish_partial(part, total).map_err(|e| store_err(e, id))?;
        Ok(total)
    }

    fn get_blob_stream(&self, id: &str, offset: u64) -> Result<BlobStream<'_>> {
        Self::check_ids(Kind::Blob, &[id.to_string()])?;
        match self.blobs.form_of(id) {
            None => return Err(sync_err("E_SYNC_MISSING", format!("blob {id} is not on the remote"))),
            Some((true, _)) => return Err(sync_err("E_SYNC_PROTOCOL", format!("blob {id} is chunked; ask for its manifest and chunks"))),
            Some((false, size)) if offset > size => return Err(offset_mismatch(size, offset)),
            Some(_) => {}
        }
        let (reader, total) = self.blobs.read_from(id, offset).map_err(|e| store_err(e, id))?;
        Ok(BlobStream { reader, start: offset, total })
    }

    fn check(&self, kind: Kind, ids: &[String], deep: bool) -> Result<Vec<Defect>> {
        Self::check_ids(kind, ids)?;
        let mut out = Vec::new();
        for id in ids {
            let state = match kind {
                Kind::Rev => match self.rev_bytes(id) {
                    Ok(Some(b)) if deep => match serde_json::from_slice::<Revision>(&b) {
                        Ok(r) if r.id == *id && revision_id(&r.tree, &r.parents) == *id => None,
                        _ => Some("corrupt"),
                    },
                    Ok(Some(_)) => None,
                    _ => Some("missing"),
                },
                Kind::Blob => {
                    if !self.blobs.has(id).unwrap_or(false) {
                        Some("missing")
                    } else if deep && self.blobs.manifest_of(id).is_none() && self.blobs.health(id).ok() != Some(Health::Ok) {
                        Some("corrupt")
                    } else {
                        None
                    }
                }
                Kind::Manifest => match self.blobs.manifest_of(id) {
                    Some(_) => None,
                    None => Some(if self.blobs.has(id).unwrap_or(false) { "corrupt" } else { "missing" }),
                },
                Kind::Chunk if !deep => (!self.blobs.has_chunk(id)).then_some("missing"),
                Kind::Chunk => match self.blobs.get_chunk(id) {
                    Ok(_) => None,
                    Err(StoreError::Missing(_)) => Some("missing"),
                    Err(_) => Some("corrupt"),
                },
            };
            if let Some(s) = state {
                out.push(Defect { id: id.clone(), state: s.into() });
            }
        }
        Ok(out)
    }
}
