//! The pieces of a blob as they travel (plain, or a manifest and its chunks), resumable streams, and writing.

use super::*;

impl FsBlobStore {
    // ---- sync: the pieces of a blob as they travel (a plain blob, or a manifest and its chunks)

    /// How blob `id` is held: `Some((chunked, logical size))`, `None` when it is not here at all.
    pub fn form_of(&self, id: &str) -> Option<(bool, u64)> {
        Self::check(id).ok()?;
        if let Some(m) = self.manifest_of(id) {
            return Some((true, m.size));
        }
        if self.has(id).ok()? { self.size(id).ok().map(|s| (false, s)) } else { None }
    }

    /// The manifest of a chunked blob as bytes.
    pub fn manifest_bytes(&self, id: &str) -> Option<Vec<u8>> {
        self.manifest_of(id).map(|m| m.to_bytes())
    }

    /// Store the chunk list of blob `id` (checked: it must parse and describe `id`). The chunks come separately.
    pub fn put_manifest(&self, id: &str, bytes: &[u8]) -> Result<PutOutcome, StoreError> {
        Self::check(id)?;
        let id = id.to_ascii_lowercase();
        Manifest::parse(bytes, &id).map_err(|e| StoreError::Io(format!("manifest for {id}: {e}")))?;
        if self.manifest_of(&id).is_some() {
            return Ok(PutOutcome::Exists);
        }
        self.root.write_atomic(&Self::rel_ext(&id, "m"), bytes, false).map_err(|e| io("writing manifest", e))?;
        Ok(PutOutcome::Stored)
    }

    /// Is chunk `id` here (loose or packed)? Its bytes are not looked at.
    pub fn has_chunk(&self, id: &str) -> bool {
        Self::check(id).is_ok()
            && (std::fs::metadata(self.chunk_path(id)).is_ok_and(|m| m.is_file()) || self.find_packed(id, KIND_CHUNK).is_some())
    }

    /// The bytes of a chunk, re-hashed.
    pub fn get_chunk(&self, id: &str) -> Result<Vec<u8>, StoreError> {
        Self::check(id)?;
        let want = id.to_ascii_lowercase();
        let mut saw = false;
        if let Ok(b) = read_capped(&self.chunk_path(id), Params::V1.max as u64) {
            saw = true;
            if blake3::hash(&b).to_hex().as_str() == want {
                return Ok(b);
            }
        }
        if let Some((pf, e)) = self.find_packed(id, KIND_CHUNK) {
            saw = true;
            if let Ok(b) = self.read_packed(&pf, &e) {
                return Ok(b);
            }
        }
        Err(if saw { StoreError::Corrupt(id.to_string()) } else { StoreError::Missing(id.to_string()) })
    }

    /// Store a chunk under `id`, which must be the BLAKE3 of `bytes` (and `bytes` at most one chunk long).
    pub fn put_chunk_checked(&self, id: &str, bytes: &[u8]) -> Result<PutOutcome, StoreError> {
        Self::check(id)?;
        let actual = blake3::hash(bytes).to_hex().to_string();
        if actual != id.to_ascii_lowercase() || bytes.is_empty() || bytes.len() > Params::V1.max {
            return Err(StoreError::Mismatch { id: id.to_string(), actual });
        }
        let had = self.has_chunk(id);
        self.put_chunk(&id.to_ascii_lowercase(), bytes)?;
        Ok(if had { PutOutcome::Exists } else { PutOutcome::Stored })
    }

    // ---- sync: large blobs as a stream, and the partial copy that lets an interrupted transfer resume

    pub(super) fn rel_partial(id: &str) -> PathBuf {
        Path::new("partial").join(format!("{}.part", id.to_ascii_lowercase()))
    }

    /// Bytes of the partial copy of blob `id` that an interrupted transfer left (0 when there is none).
    pub fn partial_len(&self, id: &str) -> u64 {
        Self::check(id)
            .ok()
            .and_then(|_| std::fs::metadata(self.dir.join(Self::rel_partial(id))).ok())
            .filter(|m| m.is_file())
            .map_or(0, |m| m.len())
    }

    /// Open the partial copy of blob `id` (created empty when there is none), locked against other writers of the same
    /// blob, positioned at its end. A writer that finds the copy published while it waited for the lock starts again.
    pub fn open_partial(&self, id: &str) -> Result<Partial, StoreError> {
        Self::check(id)?;
        let rel = Self::rel_partial(id);
        for _ in 0..4 {
            let mut file = self.root.open_lock(&rel).map_err(|e| io("opening partial copy", format!("{e:#}")))?;
            // released when the file is dropped
            crate::platform::lock_exclusive(&file).map_err(|e| io("locking partial copy", e))?;
            let id_now = crate::platform::file_id(&file).map_err(|e| io("stat partial copy", e))?;
            if self.root.ident(&rel).ok().flatten() != Some(id_now) {
                continue; // published or removed while this writer waited
            }
            let end = std::io::Seek::seek(&mut file, std::io::SeekFrom::End(0)).map_err(|e| io("seeking partial copy", e))?;
            let mut part = Partial { file, id: id.to_ascii_lowercase(), hasher: blake3::Hasher::new(), hashed: 0 };
            if end > 0 {
                // what an earlier writer left: hashed once here, so finishing never reads the whole copy again
                self.hash_held(&rel, &mut part, end).map_err(|e| io("hashing partial copy", e))?;
            }
            return Ok(part);
        }
        Err(io("opening partial copy", "it keeps changing under the writer"))
    }

    /// The first `len` bytes of the partial copy into `p`'s running hash.
    fn hash_held(&self, rel: &Path, p: &mut Partial, len: u64) -> std::io::Result<()> {
        // Unix: the lock is advisory and the copy is read by path (the held descriptor is write-only)
        #[cfg(unix)]
        let copied = {
            let f = crate::safefs::open_nofollow(&self.dir.join(rel)).map_err(|e| std::io::Error::other(format!("{e:#}")))?;
            std::io::copy(&mut f.take(len), &mut p.hasher)?
        };
        // Windows: the lock bars every other handle, this process's too, so the copy is read through the held one
        #[cfg(windows)]
        let copied = {
            let _ = rel;
            let mut f = &p.file;
            std::io::Seek::seek(&mut f, std::io::SeekFrom::Start(0))?;
            let n = std::io::copy(&mut f.take(len), &mut p.hasher)?;
            std::io::Seek::seek(&mut f, std::io::SeekFrom::End(0))?;
            n
        };
        if copied != len {
            return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "the partial copy shrank while it was read"));
        }
        p.hashed = len;
        Ok(())
    }

    /// Check the partial copy against `id` (the whole BLAKE3 and `total` bytes) and publish it as the blob; on a mismatch
    /// the copy is deleted (a later transfer starts from nothing) and the error is `Mismatch`. The hash is the one kept
    /// while the copy was written; only a copy whose running hash fell behind (a failed write) is read again.
    pub fn finish_partial(&self, p: Partial, total: u64) -> Result<PutOutcome, StoreError> {
        let id = p.id.clone();
        let len = p.file.metadata().map_err(|e| io("stat partial copy", e))?.len();
        let actual = if p.hashed() == len {
            p.hasher.finalize().to_hex().to_string()
        } else {
            self.rehash_partial(&p).map_err(|e| io("hashing partial copy", e))?
        };
        if len != total || actual != id {
            let _ = self.root.remove_file(&Self::rel_partial(&id));
            return Err(StoreError::Mismatch { id, actual });
        }
        if self.intact(&id) {
            let _ = self.root.remove_file(&Self::rel_partial(&id));
            Self::touch(&self.path_of(&id));
            return Ok(PutOutcome::Exists);
        }
        p.file.sync_all().map_err(|e| io("syncing partial copy", e))?;
        self.root.rename(&Self::rel_partial(&id), &Self::rel(&id)).map_err(|e| io("publishing blob", format!("{e:#}")))?;
        Ok(PutOutcome::Stored)
    }

    /// The whole partial copy hashed from the disk (the slow path of [`Self::finish_partial`]).
    fn rehash_partial(&self, p: &Partial) -> anyhow::Result<String> {
        #[cfg(unix)]
        {
            hash_file(&self.dir.join(Self::rel_partial(&p.id)))
        }
        #[cfg(windows)]
        {
            let mut f = &p.file;
            std::io::Seek::seek(&mut f, std::io::SeekFrom::Start(0))?;
            let mut h = blake3::Hasher::new();
            h.update_reader(&mut f)?;
            Ok(h.finalize().to_hex().to_string())
        }
    }

    /// Blob `id`, an unchunked one, as a stream from byte `offset`, with its size. A raw blob is read from `offset`
    /// without reading what comes before; no digest is checked (the receiver checks the whole). Any other form is read
    /// through the verifying reader and skipped to `offset`.
    pub fn read_from(&self, id: &str, offset: u64) -> Result<(Box<dyn Read + '_>, u64), StoreError> {
        Self::check(id)?;
        let size = match self.form_of(id) {
            None => return Err(StoreError::Missing(id.to_string())),
            Some((true, _)) => return Err(StoreError::Io(format!("blob {id} is chunked"))),
            Some((false, size)) => size,
        };
        if offset > size {
            return Err(StoreError::Io(format!("offset {offset} is past the end of blob {id} ({size} bytes)")));
        }
        if let Some(Form::Raw(p)) = self.forms(id).into_iter().find(|f| matches!(f, Form::Raw(_)))
            && let Ok(mut f) = crate::safefs::open_nofollow(&p)
            && f.metadata().is_ok_and(|m| m.len() == size)
        {
            std::io::Seek::seek(&mut f, std::io::SeekFrom::Start(offset)).map_err(|e| io("seeking blob", e))?;
            return Ok((Box::new(f), size));
        }
        let mut r = self.open_reader(id)?;
        std::io::copy(&mut r.by_ref().take(offset), &mut std::io::sink()).map_err(|e| io("reading blob", e))?;
        Ok((r, size))
    }

    // ---- writing

    pub(super) fn put_chunk(&self, id: &str, bytes: &[u8]) -> Result<(), StoreError> {
        let p = self.chunk_path(id);
        if std::fs::metadata(&p).is_ok_and(|m| m.is_file() && m.len() == bytes.len() as u64) {
            Self::touch(&p);
            return Ok(());
        }
        if let Some((pf, e)) = Self::find_in(&self.packs(), id, KIND_CHUNK)
            && e.raw == bytes.len() as u64
        {
            Self::touch(&pf.path);
            return Ok(());
        }
        self.root.write_atomic(&Self::rel_chunk(id), bytes, false).map_err(|e| io("writing chunk", e))
    }

    /// Is blob `id` of `len` bytes stored in a form that can be reused as is?
    pub(super) fn reusable(&self, id: &str, len: u64) -> bool {
        if std::fs::metadata(self.path_of(id)).is_ok_and(|m| m.is_file() && m.len() == len) {
            return true;
        }
        for f in self.forms(id) {
            match &f {
                Form::Zst(_) => return true,
                Form::Packed(_, e) if e.kind == KIND_BLOB && e.raw == len => return true,
                _ => {
                    if let Some(m) = self.manifest_of_form(&f, id)
                        && m.size == len
                        && m.chunks.iter().all(|(c, n)| self.chunk_present(c, *n))
                    {
                        return true;
                    }
                }
            }
        }
        false
    }

    pub(super) fn touch_any(&self, id: &str) {
        for p in [self.path_of(id), self.path_ext(id, "m"), self.path_ext(id, "z")] {
            if p.is_file() {
                Self::touch(&p);
            }
        }
        self.touch_packed(id);
        if let Some(m) = self.manifest_of(id) {
            for (c, _) in &m.chunks {
                let p = self.chunk_path(c);
                if p.is_file() {
                    Self::touch(&p);
                } else if let Some((pf, _)) = self.find_packed(c, KIND_CHUNK) {
                    Self::touch(&pf.path);
                }
            }
        }
    }

    pub(super) fn put_chunked(&self, src: &Path, known: Option<&str>) -> Result<String, StoreError> {
        let f = crate::safefs::open_nofollow(src).map_err(|e| io("opening source", e))?;
        let mut ck = Chunker::new(f, Params::V1);
        let mut whole = blake3::Hasher::new();
        let (mut list, mut total) = (Vec::new(), 0u64);
        while let Some(c) = ck.next_chunk().map_err(|e| io("reading source", e))? {
            whole.update(c);
            let cid = blake3::hash(c).to_hex().to_string();
            self.put_chunk(&cid, c)?;
            total += c.len() as u64;
            list.push((cid, c.len() as u64));
        }
        let id = whole.finalize().to_hex().to_string();
        if let Some(k) = known
            && !k.eq_ignore_ascii_case(&id)
        {
            return Err(StoreError::Mismatch { id: k.to_string(), actual: id });
        }
        let man = Manifest::new(&id, total, list);
        self.root.write_atomic(&Self::rel_ext(&id, "m"), &man.to_bytes(), false).map_err(|e| io("writing manifest", e))?;
        Ok(id)
    }

    pub(super) fn put_zstd(&self, src: &Path, known: Option<&str>) -> Result<String, StoreError> {
        let data = read_capped(src, TEXT_ZSTD_MAX)?;
        let id = blake3::hash(&data).to_hex().to_string();
        if let Some(k) = known
            && !k.eq_ignore_ascii_case(&id)
        {
            return Err(StoreError::Mismatch { id: k.to_string(), actual: id });
        }
        if self.reusable(&id, data.len() as u64) {
            self.touch_any(&id);
            return Ok(id);
        }
        let z = zstd::bulk::compress(&data, ZSTD_LEVEL).map_err(|e| io("zstd", e))?;
        if z.len() as u64 * 10 < data.len() as u64 * 9 {
            self.root.write_atomic(&Self::rel_ext(&id, "z"), &z, false).map_err(|e| io("writing blob", e))?;
        } else {
            self.put(&id, &data)?;
        }
        Ok(id)
    }
}
