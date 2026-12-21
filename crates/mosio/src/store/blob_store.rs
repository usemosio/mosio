//! `BlobStore` for `FsBlobStore`, and the reader that serves a blob from any of its forms.

use super::*;

pub(super) enum Src {
    File(std::fs::File),
    Mem(std::io::Cursor<Vec<u8>>),
    Chunks { list: std::vec::IntoIter<(String, u64)>, cur: std::io::Cursor<Vec<u8>> },
}

pub(super) struct BlobReader<'a> {
    pub(super) store: &'a FsBlobStore,
    pub(super) id: String,
    pub(super) src: Src,
    pub(super) h: blake3::Hasher,
    pub(super) done: bool,
}

impl Read for BlobReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let n = loop {
            let n = match &mut self.src {
                Src::File(f) => f.read(buf)?,
                Src::Mem(c) => c.read(buf)?,
                Src::Chunks { list, cur } => {
                    let n = cur.read(buf)?;
                    if n == 0 {
                        match list.next() {
                            Some((c, len)) => {
                                *cur = std::io::Cursor::new(self.store.read_chunk(&c, len).map_err(std::io::Error::other)?);
                                continue;
                            }
                            None => 0,
                        }
                    } else {
                        n
                    }
                }
            };
            break n;
        };
        if n == 0 {
            if !self.done {
                self.done = true;
                if self.h.finalize().to_hex().as_str() != self.id {
                    return Err(std::io::Error::other(StoreError::Corrupt(self.id.clone())));
                }
            }
        } else {
            self.h.update(&buf[..n]);
        }
        Ok(n)
    }
}

impl BlobStore for FsBlobStore {
    fn has(&self, id: &str) -> Result<bool, StoreError> {
        Self::check(id)?;
        Ok(self.path_of(id).is_file()
            || self.path_ext(id, "m").is_file()
            || self.path_ext(id, "z").is_file()
            || self.find_packed(id, KIND_BLOB).is_some()
            || self.find_packed(id, KIND_MANIFEST).is_some())
    }

    fn get(&self, id: &str) -> Result<Vec<u8>, StoreError> {
        Self::check(id)?;
        let forms = self.forms(id);
        if forms.is_empty() {
            return Err(StoreError::Missing(id.to_string()));
        }
        let mut last = StoreError::Corrupt(id.to_string());
        for f in &forms {
            match self.form_bytes(f, id) {
                Ok(b) => return Ok(b),
                Err(e) => last = e,
            }
        }
        Err(match last {
            StoreError::Missing(_) => StoreError::Corrupt(id.to_string()),
            e => e,
        })
    }

    fn put(&self, id: &str, bytes: &[u8]) -> Result<PutOutcome, StoreError> {
        Self::check(id)?;
        let actual = blake3::hash(bytes).to_hex().to_string();
        if actual != id.to_ascii_lowercase() {
            return Err(StoreError::Mismatch { id: id.to_string(), actual });
        }
        if self.intact(id) {
            Self::touch(&self.path_of(id));
            return Ok(PutOutcome::Exists);
        }
        if let Some((pf, e)) = self.find_packed(id, KIND_BLOB)
            && e.raw == bytes.len() as u64
            && self.read_packed(&pf, &e).is_ok()
        {
            Self::touch(&pf.path);
            return Ok(PutOutcome::Exists);
        }
        self.root.write_atomic(&Self::rel(id), bytes, false).map_err(|e| io("writing blob", e))?;
        Ok(PutOutcome::Stored)
    }

    fn put_path(&self, src: &Path, known: Option<&str>) -> Result<String, StoreError> {
        let store_from = |id: &str| -> Result<(), StoreError> {
            let mut f = crate::safefs::open_nofollow(src).map_err(|e| io("opening source", e))?;
            self.root.write_atomic_from(&Self::rel(id), &mut f, false).map_err(|e| io("writing blob", e))
        };
        match known {
            Some(d) => {
                Self::check(d)?;
                let len = std::fs::metadata(src).map_err(|e| io("stat source", e))?.len();
                let dst = self.path_of(d);
                if dst.metadata().is_ok_and(|m| m.is_file() && m.len() == len) {
                    Self::touch(&dst);
                } else if self.find_packed(d, KIND_BLOB).is_some_and(|(_, e)| e.raw == len) {
                    self.touch_packed(d);
                } else {
                    store_from(d)?;
                }
                Ok(d.to_string())
            }
            None => {
                let d = hash_file(src).map_err(|e| io("hashing source", e))?;
                if self.intact(&d) {
                    Self::touch(&self.path_of(&d));
                } else if self.find_packed(&d, KIND_BLOB).is_some() {
                    self.touch_packed(&d);
                } else {
                    store_from(&d)?;
                }
                Ok(d)
            }
        }
    }

    fn put_tracked(&self, src: &Path, known: Option<&str>) -> Result<String, StoreError> {
        if let Some(d) = known {
            Self::check(d)?;
        }
        let len = std::fs::metadata(src).map_err(|e| io("stat source", e))?.len();
        if len < TEXT_ZSTD_MIN {
            return self.put_path(src, known);
        }
        let mut head = vec![0u8; len.min(8192) as usize];
        {
            let mut f = crate::safefs::open_nofollow(src).map_err(|e| io("opening source", e))?;
            f.read_exact(&mut head).map_err(|e| io("reading source", e))?;
        }
        let text = looks_text(&head);
        let chunk = len >= CHUNK_MIN_SIZE && !(text && len <= TEXT_ZSTD_MAX);
        if !chunk && !text {
            return self.put_path(src, known);
        }
        if let Some(d) = known
            && self.reusable(d, len)
        {
            self.touch_any(d);
            return Ok(d.to_string());
        }
        if chunk { self.put_chunked(src, known) } else { self.put_zstd(src, known) }
    }

    fn verified_path(&self, id: &str) -> Option<PathBuf> {
        Self::check(id).ok()?;
        if self.intact(id) {
            return Some(self.path_of(id));
        }
        let forms = self.forms(id);
        if forms.iter().all(|f| matches!(f, Form::Raw(_))) {
            return None;
        }
        self.materialize(id)
    }

    fn open_reader(&self, id: &str) -> Result<Box<dyn Read + '_>, StoreError> {
        Self::check(id)?;
        let forms = self.forms(id);
        if forms.is_empty() {
            return Err(StoreError::Missing(id.to_string()));
        }
        let mk = |src| {
            Box::new(BlobReader { store: self, id: id.to_ascii_lowercase(), src, h: blake3::Hasher::new(), done: false })
                as Box<dyn Read + '_>
        };
        for f in &forms {
            match f {
                Form::Raw(p) => {
                    if let Ok(file) = crate::safefs::open_nofollow(p) {
                        return Ok(mk(Src::File(file)));
                    }
                }
                Form::Zst(p) => {
                    if let Ok(z) = read_capped(p, MAX_ZSTD_RAW)
                        && let Ok(raw) = unzstd(&z)
                    {
                        return Ok(mk(Src::Mem(std::io::Cursor::new(raw))));
                    }
                }
                Form::Packed(pf, e) if e.kind == KIND_BLOB => {
                    if let Ok(raw) = self.read_packed(pf, e) {
                        return Ok(mk(Src::Mem(std::io::Cursor::new(raw))));
                    }
                }
                _ => {
                    if let Some(m) = self.manifest_of_form(f, id) {
                        return Ok(mk(Src::Chunks { list: m.chunks.into_iter(), cur: std::io::Cursor::new(Vec::new()) }));
                    }
                }
            }
        }
        Err(StoreError::Corrupt(id.to_string()))
    }

    fn read_range(&self, id: &str, off: u64, len: u64) -> Result<Vec<u8>, StoreError> {
        Self::check(id)?;
        let forms = self.forms(id);
        if forms.is_empty() {
            return Err(StoreError::Missing(id.to_string()));
        }
        for f in &forms {
            match f {
                Form::Raw(p) => {
                    let Ok(file) = crate::safefs::open_nofollow(p) else { continue };
                    let size = file.metadata().map_err(|e| io("stat", e))?.len();
                    let n = len.min(size.saturating_sub(off)) as usize;
                    let mut buf = vec![0u8; n];
                    crate::platform::read_exact_at(&file, &mut buf, off).map_err(|e| io("reading blob", e))?;
                    return Ok(buf);
                }
                Form::Man(_) | Form::Packed(_, _) if self.manifest_of_form(f, id).is_some() => {
                    let m = self.manifest_of_form(f, id).expect("checked");
                    let end = off.saturating_add(len).min(m.size);
                    let mut out = Vec::new();
                    let mut at = 0u64;
                    for (c, n) in &m.chunks {
                        if at >= end {
                            break;
                        }
                        if at + n > off {
                            let b = self.read_chunk(c, *n)?;
                            let from = off.saturating_sub(at) as usize;
                            let to = (end - at).min(*n) as usize;
                            out.extend_from_slice(&b[from..to]);
                        }
                        at += n;
                    }
                    return Ok(out);
                }
                _ => {
                    if let Ok(b) = self.form_bytes(f, id) {
                        let from = (off as usize).min(b.len());
                        let to = from.saturating_add(len as usize).min(b.len());
                        return Ok(b[from..to].to_vec());
                    }
                }
            }
        }
        Err(StoreError::Corrupt(id.to_string()))
    }

    fn list(&self) -> Result<Vec<BlobMeta>, StoreError> {
        let mut parts: std::collections::BTreeMap<String, Vec<(BlobKind, u64, SystemTime)>> = std::collections::BTreeMap::new();
        for p in 0..=255u8 {
            let sub = format!("{p:02x}");
            for n in self.root.list(Path::new(&sub)).map_err(|e| io("listing blobs", e))? {
                let (id, kind) = if is_digest(&n) {
                    (n.as_str(), BlobKind::Raw)
                } else if n.len() == 66 && n.ends_with(".z") && is_digest(&n[..64]) {
                    (&n[..64], BlobKind::Zstd)
                } else if n.len() == 66 && n.ends_with(".m") && is_digest(&n[..64]) {
                    (&n[..64], BlobKind::Chunked)
                } else {
                    continue;
                };
                if id[..2] != sub {
                    continue;
                }
                if let Ok(m) = std::fs::symlink_metadata(self.dir.join(&sub).join(&n))
                    && m.is_file()
                {
                    parts.entry(id.to_string()).or_default().push((kind, m.len(), m.modified().unwrap_or(SystemTime::UNIX_EPOCH)));
                }
            }
        }
        let mut packed: std::collections::BTreeMap<String, (BlobKind, u64, SystemTime)> = std::collections::BTreeMap::new();
        for pf in self.packs() {
            for e in pf.idx.entries.iter().filter(|e| e.kind != KIND_CHUNK) {
                let kind = match (e.kind, e.comp) {
                    (KIND_MANIFEST, _) => BlobKind::Chunked,
                    (_, pack::COMP_ZSTD) => BlobKind::Zstd,
                    _ => BlobKind::Raw,
                };
                packed.entry(pack::id_hex(&e.id)).or_insert((kind, e.stored, pf.modified));
            }
        }
        let mut out = Vec::new();
        for (id, p) in &parts {
            if let Some(m) = self.meta_from(id, p, packed.get(id).copied()) {
                out.push(m);
            }
        }
        for (id, p) in &packed {
            if !parts.contains_key(id)
                && let Some(m) = self.meta_from(id, &[], Some(*p))
            {
                out.push(m);
            }
        }
        Ok(out)
    }

    fn stat(&self, id: &str) -> Result<BlobMeta, StoreError> {
        Self::check(id)?;
        let mut parts = Vec::new();
        for (p, kind) in
            [(self.path_of(id), BlobKind::Raw), (self.path_ext(id, "m"), BlobKind::Chunked), (self.path_ext(id, "z"), BlobKind::Zstd)]
        {
            if let Ok(m) = std::fs::symlink_metadata(&p)
                && m.is_file()
            {
                parts.push((kind, m.len(), m.modified().unwrap_or(SystemTime::UNIX_EPOCH)));
            }
        }
        let packed = [KIND_BLOB, KIND_MANIFEST].iter().find_map(|k| {
            self.find_packed(id, *k).map(|(pf, e)| {
                let kind = match (e.kind, e.comp) {
                    (KIND_MANIFEST, _) => BlobKind::Chunked,
                    (_, pack::COMP_ZSTD) => BlobKind::Zstd,
                    _ => BlobKind::Raw,
                };
                (kind, e.stored, pf.modified)
            })
        });
        self.meta_from(id, &parts, packed).ok_or_else(|| StoreError::Missing(id.to_string()))
    }

    fn health(&self, id: &str) -> Result<Health, StoreError> {
        Self::check(id)?;
        let forms = self.forms(id);
        if forms.is_empty() {
            return Ok(Health::Missing);
        }
        Ok(if forms.iter().any(|f| self.form_ok(f, id)) { Health::Ok } else { Health::Corrupt })
    }

    /// Remove the loose copies of a blob. A packed copy goes when gc rewrites its pack.
    fn delete(&self, id: &str) -> Result<(), StoreError> {
        Self::check(id)?;
        self.delete_loose(id)
    }
}
