//! Content-defined chunking for large blobs (`mosio.chunks/1`, algorithm `fastcdc-v1`).
//!
//! A cut point is found with a gear fingerprint and normalized chunking: no cut is tried before `min` bytes, a harder
//! mask applies below `avg`, an easier one between `avg` and `max`, and `max` always cuts. The fingerprint depends
//! only on the last 64 bytes, so after an edit the cut points re-synchronize and the chunks after it are unchanged.
//!
//! Chunk ids are shared between machines, so everything that decides a cut is pinned here and recorded in the
//! manifest: the parameters, the gear table (derived from a fixed BLAKE3 key, not a random seed) and the mask layout.
//! A future change must introduce a new `algo`; it must never change the ids that `fastcdc-v1` produces (the golden
//! test in this file fails if it does). Cut points never depend on how the input is buffered or read.

use serde::{Deserialize, Serialize};
use std::io::Read;
use std::sync::OnceLock;

pub const SCHEMA: &str = "mosio.chunks/1";
pub const ALGO: &str = "fastcdc-v1";
const GEAR_KEY: &str = "mosio.chunks/1 fastcdc-v1 gear table";

/// A manifest never describes more chunks than this (a 1 TiB file at the minimum chunk size).
pub const MAX_CHUNKS: usize = 1 << 22;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Params {
    pub min: usize,
    pub avg: usize,
    pub max: usize,
}

impl Params {
    /// What every blob in a store is chunked with: min 256 KiB, average 1 MiB, max 4 MiB.
    pub const V1: Params = Params { min: 256 << 10, avg: 1 << 20, max: 4 << 20 };

    fn masks(&self) -> (u64, u64) {
        let bits = self.avg.max(2).ilog2();
        let m = |b: u32| if b == 0 { 0 } else { !0u64 << (64 - b.min(63)) };
        (m(bits + 2), m(bits.saturating_sub(2).max(1)))
    }
}

fn gear() -> &'static [u64; 256] {
    static G: OnceLock<[u64; 256]> = OnceLock::new();
    G.get_or_init(|| {
        let mut raw = [0u8; 256 * 8];
        blake3::Hasher::new_derive_key(GEAR_KEY).finalize_xof().fill(&mut raw);
        let mut t = [0u64; 256];
        for (i, c) in raw.as_chunks::<8>().0.iter().enumerate() {
            t[i] = u64::from_le_bytes(*c);
        }
        t
    })
}

/// The length of the next chunk of `data` (non-empty). Shorter than `min` only for the last chunk of the input, so
/// callers must hand over at least `max` bytes unless the input ends.
pub fn cut(p: &Params, data: &[u8]) -> usize {
    let n = data.len();
    if n <= p.min {
        return n;
    }
    let end = n.min(p.max);
    let mid = p.avg.min(end);
    let (mask_s, mask_l) = p.masks();
    let g = gear();
    let mut fp = 0u64;
    let mut i = p.min;
    while i < mid {
        fp = (fp << 1).wrapping_add(g[data[i] as usize]);
        if fp & mask_s == 0 {
            return i + 1;
        }
        i += 1;
    }
    while i < end {
        fp = (fp << 1).wrapping_add(g[data[i] as usize]);
        if fp & mask_l == 0 {
            return i + 1;
        }
        i += 1;
    }
    end
}

/// Chunk lengths of an in-memory buffer.
#[cfg(test)]
pub fn split(p: &Params, data: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < data.len() {
        let n = cut(p, &data[pos..]);
        out.push(n);
        pos += n;
    }
    out
}

/// Streams chunks out of a reader with a window of two maximum chunks.
pub struct Chunker<R: Read> {
    r: R,
    p: Params,
    buf: Vec<u8>,
    pos: usize,
    filled: usize,
    eof: bool,
}

impl<R: Read> Chunker<R> {
    pub fn new(r: R, p: Params) -> Chunker<R> {
        Chunker { r, p, buf: vec![0; p.max * 2], pos: 0, filled: 0, eof: false }
    }

    /// The next chunk, `None` at the end of the input. The slice is valid until the next call.
    pub fn next_chunk(&mut self) -> std::io::Result<Option<&[u8]>> {
        if !self.eof && self.filled - self.pos < self.p.max {
            self.buf.copy_within(self.pos..self.filled, 0);
            self.filled -= self.pos;
            self.pos = 0;
            while self.filled < self.p.max {
                let n = match self.r.read(&mut self.buf[self.filled..]) {
                    Ok(n) => n,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e),
                };
                if n == 0 {
                    self.eof = true;
                    break;
                }
                self.filled += n;
            }
        }
        if self.pos == self.filled {
            return Ok(None);
        }
        let n = cut(&self.p, &self.buf[self.pos..self.filled]);
        let at = self.pos;
        self.pos += n;
        Ok(Some(&self.buf[at..at + n]))
    }
}

/// The chunk list of a blob: written beside the loose blob (`<id>.m`) or as a record in a pack.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Manifest {
    pub schema: String,
    pub algo: String,
    pub min: u64,
    pub avg: u64,
    pub max: u64,
    /// the length of the whole blob
    pub size: u64,
    /// BLAKE3 of the whole blob: the id callers and the render cache know it by
    pub id: String,
    /// `[chunk id, length]` in order
    pub chunks: Vec<(String, u64)>,
}

impl Manifest {
    pub fn new(id: &str, size: u64, chunks: Vec<(String, u64)>) -> Manifest {
        let p = Params::V1;
        Manifest {
            schema: SCHEMA.into(),
            algo: ALGO.into(),
            min: p.min as u64,
            avg: p.avg as u64,
            max: p.max as u64,
            size,
            id: id.to_string(),
            chunks,
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("a manifest serializes")
    }

    /// Parse and check a manifest that is supposed to describe blob `id`.
    pub fn parse(bytes: &[u8], id: &str) -> Result<Manifest, String> {
        let m: Manifest = serde_json::from_slice(bytes).map_err(|e| format!("not a chunk manifest: {e}"))?;
        if m.schema != SCHEMA || m.algo != ALGO {
            return Err(format!("unknown chunk scheme {} / {}", m.schema, m.algo));
        }
        if !m.id.eq_ignore_ascii_case(id) {
            return Err(format!("describes blob {}, not {id}", m.id));
        }
        if m.chunks.len() > MAX_CHUNKS {
            return Err("too many chunks".into());
        }
        let mut sum = 0u64;
        for (c, n) in &m.chunks {
            if !crate::store::is_digest(c) {
                return Err(format!("chunk id {c:?} is not a digest"));
            }
            if *n == 0 || *n > m.max {
                return Err(format!("chunk {c} has length {n}"));
            }
            sum = sum.saturating_add(*n);
        }
        if sum != m.size {
            return Err(format!("chunks add up to {sum} bytes, the blob is {}", m.size));
        }
        Ok(m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic pseudo-random bytes (BLAKE3 in counter mode): the same on every machine.
    pub(crate) fn bytes(seed: &str, n: usize) -> Vec<u8> {
        let mut v = vec![0u8; n];
        blake3::Hasher::new_derive_key(seed).finalize_xof().fill(&mut v);
        v
    }

    #[test]
    fn chunk_lengths_are_pinned() {
        // Golden values: these must be identical on every machine and every release of `fastcdc-v1`.
        let data = bytes("mosio chunk golden input", 12 << 20);
        let lens = split(&Params::V1, &data);
        let ids: Vec<String> = {
            let mut pos = 0;
            lens.iter()
                .map(|n| {
                    let id = blake3::hash(&data[pos..pos + n]).to_hex().to_string();
                    pos += n;
                    id[..16].to_string()
                })
                .collect()
        };
        assert_eq!(lens.iter().sum::<usize>(), data.len());
        assert_eq!(GOLDEN_LENS, lens.as_slice(), "chunk lengths changed: {lens:?}");
        assert_eq!(GOLDEN_IDS.to_vec(), ids, "chunk ids changed: {ids:?}");
    }

    const GOLDEN_LENS: &[usize] =
        &[1249115, 1108609, 471284, 687952, 1162792, 1264086, 1087557, 1579371, 1319006, 1151734, 1314305, 187101];
    const GOLDEN_IDS: &[&str] = &[
        "ed920a89155dd564",
        "ee593d491876bbee",
        "e7071554b8d9e420",
        "a1835af026239d7a",
        "5675b30558c219bf",
        "9e179f9e00b14eaf",
        "c8c724b0deecdb38",
        "1385b5621f4143a6",
        "52857e815e02002f",
        "cccf98c9e9ae6e47",
        "51d7fd6f48637453",
        "b37f660ecb150dde",
    ];

    #[test]
    fn gear_table_is_pinned() {
        let g = gear();
        assert_eq!(format!("{:016x}{:016x}", g[0], g[255]), GOLDEN_GEAR);
    }

    const GOLDEN_GEAR: &str = "f0564eaa94768c7c553fdfbe9369304a";

    #[test]
    fn cut_points_do_not_depend_on_how_the_input_is_read() {
        let data = bytes("read sizes", 9 << 20);
        let want = split(&Params::V1, &data);
        struct Trickle<'a>(&'a [u8]);
        impl Read for Trickle<'_> {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                let n = self.0.len().min(b.len()).min(100_003);
                b[..n].copy_from_slice(&self.0[..n]);
                self.0 = &self.0[n..];
                Ok(n)
            }
        }
        let mut c = Chunker::new(Trickle(&data), Params::V1);
        let mut got = Vec::new();
        while let Some(ch) = c.next_chunk().unwrap() {
            got.push(ch.len());
        }
        assert_eq!(want, got);
    }

    #[test]
    fn sizes_respect_the_bounds_and_average_near_the_target() {
        let data = bytes("bounds", 64 << 20);
        let lens = split(&Params::V1, &data);
        let (last, rest) = lens.split_last().unwrap();
        assert!(rest.iter().all(|n| (Params::V1.min..=Params::V1.max).contains(n)));
        assert!(*last <= Params::V1.max);
        let avg = data.len() / lens.len();
        assert!((600 << 10..2 << 20).contains(&avg), "average chunk {avg}");
    }

    #[test]
    fn an_edit_in_the_middle_and_an_append_keep_almost_every_chunk() {
        let a = bytes("edit", 48 << 20);
        let ids = |d: &[u8]| -> Vec<(String, usize)> {
            let mut pos = 0;
            split(&Params::V1, d)
                .into_iter()
                .map(|n| {
                    let r = (blake3::hash(&d[pos..pos + n]).to_hex().to_string(), n);
                    pos += n;
                    r
                })
                .collect()
        };
        let base = ids(&a);
        let shared = |other: &[(String, usize)]| -> f64 {
            let have: std::collections::HashSet<&String> = base.iter().map(|b| &b.0).collect();
            other.iter().filter(|c| have.contains(&c.0)).map(|c| c.1).sum::<usize>() as f64
                / other.iter().map(|c| c.1).sum::<usize>() as f64
        };
        let mut edited = a.clone();
        for b in &mut edited[20 << 20..(20 << 20) + 200_000] {
            *b ^= 0x5a;
        }
        assert!(shared(&ids(&edited)) >= 0.9);
        let mut appended = a.clone();
        appended.extend(bytes("tail", 3 << 20));
        assert!(shared(&ids(&appended)) >= 0.9);
        let mut inserted = a[..10 << 20].to_vec();
        inserted.extend(bytes("ins", 77_777));
        inserted.extend_from_slice(&a[10 << 20..]);
        assert!(shared(&ids(&inserted)) >= 0.9, "an insertion must re-synchronize");
    }

    #[test]
    fn manifest_validation() {
        let id = blake3::hash(b"x").to_hex().to_string();
        let c = blake3::hash(b"c").to_hex().to_string();
        let m = Manifest::new(&id, 10, vec![(c.clone(), 10)]);
        assert!(Manifest::parse(&m.to_bytes(), &id).is_ok());
        assert!(Manifest::parse(&m.to_bytes(), &c).is_err(), "wrong blob");
        let bad = Manifest::new(&id, 11, vec![(c, 10)]);
        assert!(Manifest::parse(&bad.to_bytes(), &id).is_err(), "sizes must add up");
        assert!(Manifest::parse(b"{}", &id).is_err());
    }
}
