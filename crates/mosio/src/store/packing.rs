//! Listing, packing loose objects, checking and rewriting packs, and stale temp files.

use super::*;

impl FsBlobStore {
    // ---- listing

    pub(super) fn loose_dir(&self, rel: &Path) -> Vec<String> {
        self.root.list(rel).unwrap_or_default()
    }

    /// Every chunk: `kind` is `Raw`, `loose` / `packed` say where.
    pub fn list_chunks(&self) -> Result<Vec<BlobMeta>, StoreError> {
        let mut map: std::collections::BTreeMap<String, BlobMeta> = std::collections::BTreeMap::new();
        for p in 0..=255u8 {
            let sub = format!("{p:02x}");
            for n in self.loose_dir(&Path::new("chunks").join(&sub)) {
                if !is_digest(&n) || n[..2] != sub {
                    continue;
                }
                if let Ok(m) = std::fs::symlink_metadata(self.dir.join("chunks").join(&sub).join(&n))
                    && m.is_file()
                {
                    map.insert(
                        n.clone(),
                        BlobMeta {
                            id: n,
                            size: m.len(),
                            modified: m.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                            kind: BlobKind::Raw,
                            loose: true,
                            packed: false,
                        },
                    );
                }
            }
        }
        for pf in self.packs() {
            for e in pf.idx.entries.iter().filter(|e| e.kind == KIND_CHUNK) {
                let id = pack::id_hex(&e.id);
                match map.get_mut(&id) {
                    Some(m) => m.packed = true,
                    None => {
                        map.insert(
                            id.clone(),
                            BlobMeta { id, size: e.stored, modified: pf.modified, kind: BlobKind::Raw, loose: false, packed: true },
                        );
                    }
                }
            }
        }
        Ok(map.into_values().collect())
    }

    pub(super) fn meta_from(
        &self,
        id: &str,
        parts: &[(BlobKind, u64, SystemTime)],
        packed: Option<(BlobKind, u64, SystemTime)>,
    ) -> Option<BlobMeta> {
        let rank = |k: BlobKind| match k {
            BlobKind::Raw => 0,
            BlobKind::Chunked => 1,
            BlobKind::Zstd => 2,
        };
        let best = parts.iter().min_by_key(|p| rank(p.0));
        match (best, packed) {
            (None, None) => None,
            (Some(b), p) => Some(BlobMeta {
                id: id.to_string(),
                size: parts.iter().map(|p| p.1).sum(),
                modified: parts.iter().map(|p| p.2).max().unwrap_or(b.2),
                kind: b.0,
                loose: true,
                packed: p.is_some(),
            }),
            (None, Some(p)) => Some(BlobMeta { id: id.to_string(), size: p.1, modified: p.2, kind: p.0, loose: false, packed: true }),
        }
    }

    /// Hand loose objects to packs: `(kind, id)` with `kind` one of `pack::KIND_BLOB` / `KIND_CHUNK`. A blob that is
    /// chunked goes in as its manifest. Objects that do not verify are left where they are. Loose copies are removed
    /// only after the pack and its index are durable.
    pub fn pack_loose(&self, objects: &[(u8, String)]) -> Result<PackOutcome, StoreError> {
        let mut todo: Vec<&(u8, String)> = objects.iter().collect();
        todo.sort();
        todo.dedup();
        let mut out = PackOutcome::default();
        let mut b = pack::Builder::new();
        let mut batch: Vec<(u8, String)> = Vec::new();
        for (kind, id) in todo {
            let Some(key) = pack::id_bytes(id) else {
                out.skipped += 1;
                continue;
            };
            let rec = if *kind == KIND_CHUNK { self.loose_chunk_record(id) } else { self.loose_blob_record(id) };
            let Some((k, comp, raw_len, stored)) = rec else {
                out.skipped += 1;
                continue;
            };
            if !b.is_empty() && b.len() + stored.len() > pack::TARGET_PACK_BYTES {
                self.flush_pack(std::mem::replace(&mut b, pack::Builder::new()), std::mem::take(&mut batch), &mut out)?;
            }
            b.add(&key, k, comp, raw_len, &stored);
            batch.push((*kind, id.clone()));
        }
        if !b.is_empty() {
            self.flush_pack(b, batch, &mut out)?;
        }
        self.forget_packs();
        Ok(out)
    }

    pub(super) fn loose_chunk_record(&self, id: &str) -> Option<(u8, u8, u64, Vec<u8>)> {
        let b = read_capped(&self.chunk_path(id), pack::MAX_PACKED_OBJECT).ok()?;
        (blake3::hash(&b).to_hex().as_str() == id.to_ascii_lowercase()).then_some((KIND_CHUNK, pack::COMP_RAW, b.len() as u64, b))
    }

    pub(super) fn loose_blob_record(&self, id: &str) -> Option<(u8, u8, u64, Vec<u8>)> {
        let want = id.to_ascii_lowercase();
        if let Ok(b) = read_capped(&self.path_of(id), pack::MAX_PACKED_OBJECT)
            && blake3::hash(&b).to_hex().as_str() == want
        {
            return Some((KIND_BLOB, pack::COMP_RAW, b.len() as u64, b));
        }
        let man = self.path_ext(id, "m");
        if let Ok(b) = read_capped(&man, pack::MAX_PACKED_OBJECT)
            && Manifest::parse(&b, id).is_ok()
        {
            return Some((KIND_MANIFEST, pack::COMP_RAW, b.len() as u64, b));
        }
        let z = read_capped(&self.path_ext(id, "z"), pack::MAX_PACKED_OBJECT).ok()?;
        let raw = unzstd(&z).ok()?;
        (blake3::hash(&raw).to_hex().as_str() == want).then_some((KIND_BLOB, pack::COMP_ZSTD, raw.len() as u64, z))
    }

    /// Write a pack and its index; returns the name and the bytes of both files.
    pub(super) fn write_pack(&self, b: pack::Builder) -> Result<(String, u64), StoreError> {
        let (name, pack_bytes, idx_bytes) = b.finish();
        self.root
            .write_atomic(&Path::new("packs").join(format!("pack-{name}.pack")), &pack_bytes, false)
            .map_err(|e| io("writing pack", e))?;
        self.root
            .write_atomic(&Path::new("packs").join(format!("pack-{name}.idx")), &idx_bytes, false)
            .map_err(|e| io("writing pack index", e))?;
        Ok((name, (pack_bytes.len() + idx_bytes.len()) as u64))
    }

    pub(super) fn flush_pack(&self, b: pack::Builder, done: Vec<(u8, String)>, out: &mut PackOutcome) -> Result<(), StoreError> {
        let (name, size) = self.write_pack(b)?;
        out.packs.push(name);
        out.bytes += size;
        out.objects += done.len();
        for (kind, id) in done {
            if kind == KIND_CHUNK {
                self.delete_chunk(&id)?;
            } else {
                self.delete_loose(&id)?;
            }
        }
        Ok(())
    }

    /// Replace pack `name` by a pack of the records `keep` accepts (none: just remove it). A pack that does not verify
    /// is left alone.
    pub fn rewrite_pack(&self, name: &str, keep: &dyn Fn(u8, &str) -> bool) -> Result<PackRewrite, StoreError> {
        let pf = self.packs().into_iter().find(|p| p.name == name).ok_or_else(|| StoreError::Missing(format!("pack {name}")))?;
        let bytes = read_capped(&pf.path, MAX_IDX_BYTES)?;
        pack::verify(&bytes, &pf.idx, false).map_err(|e| StoreError::Io(format!("pack {name}: {e:#}")))?;
        let mut b = pack::Builder::new();
        let mut dropped = 0;
        for e in &pf.idx.entries {
            if keep(e.kind, &pack::id_hex(&e.id)) {
                let stored =
                    bytes.get(e.offset as usize..(e.offset + e.stored) as usize).ok_or_else(|| StoreError::Corrupt(pf.name.clone()))?;
                let raw = pack::decode(e, stored).map_err(|x| StoreError::Io(format!("pack {name}: {x:#}")))?;
                pack::check_record(e, &raw).map_err(|x| StoreError::Io(format!("pack {name}: {x:#}")))?;
                b.add(&e.id, e.kind, e.comp, e.raw, stored);
            } else {
                dropped += 1;
            }
        }
        let old_idx = std::fs::metadata(self.dir.join("packs").join(format!("pack-{name}.idx"))).map_or(0, |m| m.len());
        let new = if b.is_empty() { None } else { Some(self.write_pack(b)?) };
        if new.as_ref().map(|n| n.0.as_str()) != Some(name) {
            self.remove_pack(name)?;
        }
        self.forget_packs();
        Ok(PackRewrite { old_bytes: pf.size + old_idx, new_bytes: new.map_or(0, |n| n.1), dropped })
    }

    /// Remove a pack: its index first, so no reader ever sees an index without its pack.
    pub fn remove_pack(&self, name: &str) -> Result<(), StoreError> {
        for ext in ["idx", "pack"] {
            let rel = Path::new("packs").join(format!("pack-{name}.{ext}"));
            if let Err(e) = self.root.remove_file(&rel)
                && self.dir.join(&rel).exists()
            {
                return Err(io("removing pack", e));
            }
        }
        self.forget_packs();
        Ok(())
    }

    /// Verify every pack against its index (`full`: every record too) and find leftovers.
    pub fn check_packs(&self, full: bool) -> PackCheck {
        let mut out = PackCheck::default();
        let names = self.root.list(Path::new("packs")).unwrap_or_default();
        let mut idx_names = std::collections::BTreeSet::new();
        for n in &names {
            if let Some(name) = n.strip_prefix("pack-").and_then(|s| s.strip_suffix(".idx")) {
                idx_names.insert(name.to_string());
            }
        }
        for name in &idx_names {
            out.packs += 1;
            let idx = match read_capped(&self.dir.join("packs").join(format!("pack-{name}.idx")), MAX_IDX_BYTES)
                .map_err(|e| e.to_string())
                .and_then(|b| pack::Index::parse(&b).map_err(|e| format!("{e:#}")))
            {
                Ok(i) => i,
                Err(e) => {
                    out.corrupt.push((name.clone(), e));
                    continue;
                }
            };
            let ppath = self.dir.join("packs").join(format!("pack-{name}.pack"));
            let Ok(m) = std::fs::symlink_metadata(&ppath) else {
                out.missing.push(name.clone());
                continue;
            };
            out.bytes += m.len();
            let res = if full {
                read_capped(&ppath, MAX_IDX_BYTES)
                    .map_err(|e| e.to_string())
                    .and_then(|b| pack::verify(&b, &idx, true).map_err(|e| format!("{e:#}")))
            } else {
                // the length and the trailer the index records, without reading the body
                (|| -> Result<(), String> {
                    if m.len() != idx.pack_len {
                        return Err(format!("the pack is {} bytes, its index says {}", m.len(), idx.pack_len));
                    }
                    let f = crate::safefs::open_nofollow(&ppath).map_err(|e| format!("{e:#}"))?;
                    let mut t = [0u8; 32];
                    crate::platform::read_exact_at(&f, &mut t, m.len() - 32).map_err(|e| e.to_string())?;
                    if t != idx.pack_hash {
                        return Err("the pack trailer is not the one its index records".into());
                    }
                    Ok(())
                })()
            };
            if let Err(e) = res {
                out.corrupt.push((name.clone(), e));
            }
        }
        for n in &names {
            if let Some(name) = n.strip_prefix("pack-").and_then(|s| s.strip_suffix(".pack"))
                && !idx_names.contains(name)
                && let Ok(m) = std::fs::symlink_metadata(self.dir.join("packs").join(n))
            {
                out.orphans.push((self.dir.join("packs").join(n), m.len(), m.modified().unwrap_or(SystemTime::UNIX_EPOCH)));
            }
        }
        out
    }

    pub(super) fn delete_loose(&self, id: &str) -> Result<(), StoreError> {
        for rel in [Self::rel(id), Self::rel_ext(id, "m"), Self::rel_ext(id, "z")] {
            if let Err(e) = self.root.remove_file(&rel)
                && self.dir.join(&rel).exists()
            {
                return Err(io("deleting blob", e));
            }
        }
        Ok(())
    }

    /// Leftovers of writers that died between staging and rename (`.tmp-*` in a blob, chunk or pack directory) and
    /// scratch copies of blobs (`mat/`) older than `min_age`.
    pub fn stale_tmp(&self, min_age: std::time::Duration) -> Vec<(PathBuf, u64)> {
        let mut out = Vec::new();
        let old = |m: &std::fs::Metadata| m.is_file() && m.modified().ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a >= min_age);
        let mut scan = |rel: PathBuf, only_tmp: bool| {
            let Ok(names) = self.root.list(&rel) else { return };
            for n in names.into_iter().filter(|n| !only_tmp || n.starts_with(".tmp")) {
                let path = self.dir.join(&rel).join(&n);
                if let Ok(m) = std::fs::symlink_metadata(&path)
                    && old(&m)
                {
                    out.push((path, m.len()));
                }
            }
        };
        for p in 0..=255u8 {
            let sub = format!("{p:02x}");
            scan(PathBuf::from(&sub), true);
            scan(Path::new("chunks").join(&sub), true);
        }
        scan(PathBuf::from("packs"), true);
        scan(PathBuf::from("partial"), false);
        scan(PathBuf::from("mat"), false);
        if let Some((r, d)) = &self.scratch
            && let Ok(names) = r.list(Path::new(""))
        {
            for n in names {
                if let Ok(m) = std::fs::symlink_metadata(d.join(&n))
                    && old(&m)
                {
                    out.push((d.join(&n), m.len()));
                }
            }
        }
        out
    }

    pub(super) fn materialize(&self, id: &str) -> Option<PathBuf> {
        let (root, base) = match &self.scratch {
            Some((r, d)) => (r, d.clone()),
            None => (&self.root, self.dir.join("mat")),
        };
        let rel = match &self.scratch {
            Some(_) => PathBuf::from(id.to_ascii_lowercase()),
            None => Path::new("mat").join(id.to_ascii_lowercase()),
        };
        let path = match &self.scratch {
            Some(_) => base.join(id.to_ascii_lowercase()),
            None => self.dir.join(&rel),
        };
        if path.is_file() && hash_file(&path).ok().as_deref() == Some(&id.to_ascii_lowercase()) {
            Self::touch(&path);
            return Some(path);
        }
        let mut r = self.open_reader(id).ok()?;
        root.write_atomic_from(&rel, &mut r, false).ok()?;
        Some(path)
    }
}
