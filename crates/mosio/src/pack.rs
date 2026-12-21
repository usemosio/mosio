//! Pack files: many small objects in one immutable file, so a remote store sees a few large objects instead of one
//! request per chunk.
//!
//! ```text
//! packs/pack-<NAME>.pack   "MPCK" | version u32 | count u32 | record* | trailer (BLAKE3 of everything before it)
//!   record                  id[32] | kind u8 | compression u8 | raw_len u64 | stored_len u64 | stored bytes
//! packs/pack-<NAME>.idx    "MPIX" | version u32 | fanout[256] u32 | entry* | pack trailer[32] | idx trailer[32]
//!   entry                   id[32] | kind u8 | compression u8 | offset u64 (of the stored bytes) | stored_len u64 | raw_len u64
//! ```
//!
//! All integers are little endian. Entries are sorted by (id, kind) and `fanout[b]` is the number of entries whose
//! first id byte is at most `b`, so a lookup is one table read and a binary search. `NAME` is the hex idx trailer.
//! A pack is never modified: gc writes a new one and removes the old. The `.idx` is written last, so a pack without an
//! index is an interrupted write (an orphan), never half of a readable pack. Layout, not code, follows the familiar
//! fanout-plus-sorted-table idea; there are no deltas, no zlib, no bitmaps and no multi-pack index.

use anyhow::{Result, bail, ensure};

pub const KIND_BLOB: u8 = 0;
pub const KIND_CHUNK: u8 = 1;
pub const KIND_MANIFEST: u8 = 2;
pub const COMP_RAW: u8 = 0;
pub const COMP_ZSTD: u8 = 1;

/// gc starts a new pack when the current one would pass this.
pub const TARGET_PACK_BYTES: usize = 64 << 20;
/// Loose objects bigger than this (a rendered segment) stay loose.
pub const MAX_PACKED_OBJECT: u64 = 8 << 20;

const PACK_MAGIC: &[u8; 4] = b"MPCK";
const IDX_MAGIC: &[u8; 4] = b"MPIX";
const VERSION: u32 = 1;
const RECORD_HEADER: usize = 32 + 1 + 1 + 8 + 8;
const ENTRY_LEN: usize = 32 + 1 + 1 + 8 + 8 + 8;
const IDX_HEAD: usize = 4 + 4 + 256 * 4;

pub fn id_bytes(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}

pub fn id_hex(b: &[u8; 32]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: [u8; 32],
    pub kind: u8,
    pub comp: u8,
    pub offset: u64,
    pub stored: u64,
    pub raw: u64,
}

/// Collects records and produces the bytes of a pack and its index.
#[derive(Default)]
pub struct Builder {
    body: Vec<u8>,
    entries: Vec<Entry>,
}

impl Builder {
    pub fn new() -> Builder {
        let mut body = Vec::with_capacity(TARGET_PACK_BYTES / 2);
        body.extend_from_slice(PACK_MAGIC);
        body.extend_from_slice(&VERSION.to_le_bytes());
        body.extend_from_slice(&0u32.to_le_bytes());
        Builder { body, entries: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.body.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn add(&mut self, id: &[u8; 32], kind: u8, comp: u8, raw_len: u64, stored: &[u8]) {
        self.body.extend_from_slice(id);
        self.body.push(kind);
        self.body.push(comp);
        self.body.extend_from_slice(&raw_len.to_le_bytes());
        self.body.extend_from_slice(&(stored.len() as u64).to_le_bytes());
        let offset = self.body.len() as u64;
        self.body.extend_from_slice(stored);
        self.entries.push(Entry { id: *id, kind, comp, offset, stored: stored.len() as u64, raw: raw_len });
    }

    /// `(name, pack bytes, idx bytes)`.
    pub fn finish(mut self) -> (String, Vec<u8>, Vec<u8>) {
        let n = self.entries.len() as u32;
        self.body[8..12].copy_from_slice(&n.to_le_bytes());
        let pack_hash = blake3::hash(&self.body);
        self.body.extend_from_slice(pack_hash.as_bytes());
        self.entries.sort_by_key(|e| (e.id, e.kind));
        let mut idx = Vec::with_capacity(IDX_HEAD + self.entries.len() * ENTRY_LEN + 64);
        idx.extend_from_slice(IDX_MAGIC);
        idx.extend_from_slice(&VERSION.to_le_bytes());
        let mut fan = [0u32; 256];
        for e in &self.entries {
            fan[e.id[0] as usize] += 1;
        }
        let mut acc = 0u32;
        for f in &mut fan {
            acc += *f;
            *f = acc;
            idx.extend_from_slice(&acc.to_le_bytes());
        }
        for e in &self.entries {
            idx.extend_from_slice(&e.id);
            idx.push(e.kind);
            idx.push(e.comp);
            idx.extend_from_slice(&e.offset.to_le_bytes());
            idx.extend_from_slice(&e.stored.to_le_bytes());
            idx.extend_from_slice(&e.raw.to_le_bytes());
        }
        idx.extend_from_slice(pack_hash.as_bytes());
        let trailer = blake3::hash(&idx);
        idx.extend_from_slice(trailer.as_bytes());
        (trailer.to_hex().to_string(), self.body, idx)
    }
}

/// The sizes of the `.pack` and the `.idx` of a pack holding records with these stored lengths (what gc's dry run
/// reports for a rewrite, which a test pins against the real files).
pub fn sizes(stored: impl IntoIterator<Item = u64>) -> (u64, u64) {
    let (mut n, mut body) = (0u64, 12u64);
    for s in stored {
        n += 1;
        body += RECORD_HEADER as u64 + s;
    }
    (body + 32, (IDX_HEAD + 32 + 32) as u64 + n * ENTRY_LEN as u64)
}

/// A parsed `.idx`.
#[derive(Debug, Clone)]
pub struct Index {
    pub entries: Vec<Entry>,
    fan: Vec<u32>,
    /// the BLAKE3 the pack's trailer must hold
    pub pack_hash: [u8; 32],
    /// the length the `.pack` must have
    pub pack_len: u64,
}

impl Index {
    pub fn parse(b: &[u8]) -> Result<Index> {
        ensure!(b.len() >= IDX_HEAD + 64 && &b[..4] == IDX_MAGIC, "not a pack index");
        ensure!(u32::from_le_bytes(b[4..8].try_into()?) == VERSION, "unknown pack index version");
        let (body, trailer) = b.split_at(b.len() - 32);
        ensure!(blake3::hash(body).as_bytes() == trailer, "pack index checksum mismatch");
        let fan: Vec<u32> = (0..256).map(|i| u32::from_le_bytes(b[8 + i * 4..12 + i * 4].try_into().expect("4 bytes"))).collect();
        ensure!(fan.windows(2).all(|w| w[0] <= w[1]), "pack index fanout is not monotonic");
        let n = fan[255] as usize;
        ensure!(body.len() == IDX_HEAD + n * ENTRY_LEN + 32, "pack index has the wrong length");
        let mut entries = Vec::with_capacity(n);
        let mut pos = IDX_HEAD;
        for _ in 0..n {
            let r = &b[pos..pos + ENTRY_LEN];
            entries.push(Entry {
                id: r[..32].try_into()?,
                kind: r[32],
                comp: r[33],
                offset: u64::from_le_bytes(r[34..42].try_into()?),
                stored: u64::from_le_bytes(r[42..50].try_into()?),
                raw: u64::from_le_bytes(r[50..58].try_into()?),
            });
            pos += ENTRY_LEN;
        }
        ensure!(entries.windows(2).all(|w| (w[0].id, w[0].kind) < (w[1].id, w[1].kind)), "pack index is not sorted");
        let mut at = 0usize;
        for (byte, c) in fan.iter().enumerate() {
            let c = *c as usize;
            ensure!(entries[at..c].iter().all(|e| e.id[0] as usize == byte), "pack index fanout disagrees with its entries");
            at = c;
        }
        let pack_hash: [u8; 32] = b[body.len() - 32..body.len()].try_into()?;
        let end = entries.iter().map(|e| e.offset + e.stored).max().unwrap_or(12);
        Ok(Index { entries, fan, pack_hash, pack_len: end + 32 })
    }

    pub fn find(&self, id: &[u8; 32], kind: u8) -> Option<&Entry> {
        let hi = self.fan[id[0] as usize] as usize;
        let lo = if id[0] == 0 { 0 } else { self.fan[id[0] as usize - 1] as usize };
        self.entries[lo..hi].binary_search_by(|e| (e.id, e.kind).cmp(&(*id, kind))).ok().map(|i| &self.entries[lo + i])
    }
}

/// Check a whole pack against its index: the trailer, and with `full` every record (the stored bytes decompress and
/// hash to their id, manifests parse). Returns the first problem.
pub fn verify(pack: &[u8], idx: &Index, full: bool) -> Result<()> {
    ensure!(pack.len() as u64 == idx.pack_len, "the pack is {} bytes, its index says {}", pack.len(), idx.pack_len);
    ensure!(&pack[..4] == PACK_MAGIC, "bad pack header");
    let (body, trailer) = pack.split_at(pack.len() - 32);
    ensure!(trailer == idx.pack_hash, "the pack trailer is not the one its index records");
    if !full {
        return Ok(());
    }
    ensure!(blake3::hash(body).as_bytes() == trailer, "pack checksum mismatch");
    for e in &idx.entries {
        let at = e.offset as usize;
        ensure!(at >= RECORD_HEADER && at + e.stored as usize <= body.len(), "record of {} is outside the pack", id_hex(&e.id));
        ensure!(body[at - RECORD_HEADER..at - RECORD_HEADER + 32] == e.id, "record header of {} disagrees with the index", id_hex(&e.id));
        let raw = decode(e, &body[at..at + e.stored as usize])?;
        check_record(e, &raw)?;
    }
    Ok(())
}

/// The raw bytes of a record from its stored bytes.
pub fn decode(e: &Entry, stored: &[u8]) -> Result<Vec<u8>> {
    match e.comp {
        COMP_RAW => Ok(stored.to_vec()),
        COMP_ZSTD => {
            ensure!(e.raw <= crate::store::MAX_ZSTD_RAW, "record of {} is too large", id_hex(&e.id));
            zstd::bulk::decompress(stored, e.raw as usize)
                .map_err(|x| anyhow::anyhow!("record of {} does not decompress: {x}", id_hex(&e.id)))
        }
        c => bail!("record of {} has unknown compression {c}", id_hex(&e.id)),
    }
}

/// Raw bytes must be what the entry claims: blobs and chunks hash to their id, a manifest names its blob.
pub fn check_record(e: &Entry, raw: &[u8]) -> Result<()> {
    ensure!(raw.len() as u64 == e.raw, "record of {} has {} bytes, the index says {}", id_hex(&e.id), raw.len(), e.raw);
    match e.kind {
        KIND_BLOB | KIND_CHUNK => ensure!(blake3::hash(raw).as_bytes() == &e.id, "record {} does not hash to its id", id_hex(&e.id)),
        KIND_MANIFEST => {
            crate::chunk::Manifest::parse(raw, &id_hex(&e.id)).map_err(|m| anyhow::anyhow!("manifest {}: {m}", id_hex(&e.id)))?;
        }
        k => bail!("record {} has unknown kind {k}", id_hex(&e.id)),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(s: &str) -> [u8; 32] {
        *blake3::hash(s.as_bytes()).as_bytes()
    }

    fn sample(n: usize) -> (String, Vec<u8>, Vec<u8>) {
        let mut b = Builder::new();
        for i in 0..n {
            let s = format!("object {i}");
            b.add(&id(&s), KIND_BLOB, COMP_RAW, s.len() as u64, s.as_bytes());
        }
        b.finish()
    }

    #[test]
    fn roundtrip_lookup_and_verify() {
        let (name, pack, idx) = sample(300);
        let ix = Index::parse(&idx).unwrap();
        assert_eq!(name.len(), 64);
        assert_eq!(ix.entries.len(), 300);
        for i in 0..300 {
            let s = format!("object {i}");
            let e = ix.find(&id(&s), KIND_BLOB).expect("present");
            assert_eq!(&pack[e.offset as usize..(e.offset + e.stored) as usize], s.as_bytes());
        }
        assert!(ix.find(&id("absent"), KIND_BLOB).is_none());
        assert!(ix.find(&id("object 1"), KIND_CHUNK).is_none(), "kind is part of the key");
        verify(&pack, &ix, true).unwrap();
        let mut bad = pack;
        bad[100] ^= 1;
        assert!(verify(&bad, &ix, true).is_err());
        assert!(verify(&bad[..bad.len() - 1], &ix, false).is_err());
    }

    #[test]
    fn index_corruption_is_detected() {
        let (_, _, idx) = sample(20);
        for at in [0, 9, 1100, idx.len() - 40, idx.len() - 1] {
            let mut bad = idx.clone();
            bad[at] ^= 0x40;
            assert!(Index::parse(&bad).is_err(), "flip at {at}");
        }
        assert!(Index::parse(&idx[..idx.len() - 1]).is_err());
    }

    #[test]
    fn sizes_match_the_real_files() {
        let (_, pack, idx) = sample(17);
        let lens = (0..17).map(|i| format!("object {i}").len() as u64);
        assert_eq!(sizes(lens), (pack.len() as u64, idx.len() as u64));
    }

    #[test]
    fn same_input_gives_the_same_pack() {
        assert_eq!(sample(10).0, sample(10).0);
    }

    #[test]
    fn id_hex_roundtrip() {
        let h = blake3::hash(b"q").to_hex().to_string();
        assert_eq!(id_hex(&id_bytes(&h).unwrap()), h);
        assert!(id_bytes("zz").is_none());
    }
}
