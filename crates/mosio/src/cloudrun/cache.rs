//! The segment cache: a shared copy of mosio's cache directory (docs/design/SEGMENT-CACHE.md).
//!
//! `MOSIO_CACHE_URL` is a gs:// or https:// prefix, or a local directory. It mirrors a mosio cache directory:
//! `ac/<2 hex>/<key>.json` (the entry of one cache unit) and `cas/<2 hex>/<digest>` (the blobs it names). mosio itself only
//! sees a local directory (`--cache-dir`); this moves the entries a plan names between that directory and the prefix. Nothing
//! here is trusted: mosio re-hashes every blob it reads, so a wrong or damaged object is a cache miss, never wrong output.

use super::ctx::{CrError, CrResult, Ctx, log};
use super::render::join_url;
use super::storage;
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;

fn is_digest(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn rel(kind: &str, digest: &str) -> String {
    if kind == "ac" { format!("ac/{}/{digest}.json", &digest[..2]) } else { format!("cas/{}/{digest}", &digest[..2]) }
}

/// A temp name beside `dest` that no other thread of this process uses (pulls run in parallel and may fetch one blob twice).
fn tmp_for(dest: &Path) -> std::path::PathBuf {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    dest.with_extension(format!("{}-{n}.tmp", std::process::id()))
}

/// Fetch one object into `dest` (atomically). False when the cache does not have it.
fn get(ctx: &Ctx, cache_url: &str, rel: &str, dest: &Path) -> bool {
    let tmp = tmp_for(dest);
    if let Some(dir) = dest.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let got = if storage::is_remote(cache_url) {
        match storage::download(ctx, &join_url(cache_url, rel), &tmp) {
            Ok(()) => true,
            Err(CrError::Status(404, _)) => false,
            Err(e) => {
                log(&format!("cache read {rel}: {e}"));
                false
            }
        }
    } else {
        match std::fs::copy(Path::new(cache_url).join(rel), &tmp) {
            Ok(_) => true,
            Err(e) => {
                log(&format!("cache read {rel}: {e}"));
                false
            }
        }
    };
    let moved = got && std::fs::rename(&tmp, dest).is_ok();
    let _ = std::fs::remove_file(&tmp);
    moved
}

/// Store one object unless the cache already has it (content-addressed: an existing object is the same bytes, so two
/// renders writing the same key is harmless).
fn put_new(ctx: &Ctx, cache_url: &str, rel: &str, src: &Path) -> CrResult<()> {
    if storage::is_remote(cache_url) {
        return storage::put_new_remote(ctx, &join_url(cache_url, rel), src);
    }
    let dest = Path::new(cache_url).join(rel);
    if dest.exists() {
        return Ok(());
    }
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = tmp_for(&dest);
    std::fs::copy(src, &tmp)?;
    std::fs::rename(&tmp, &dest)?; // atomic; a concurrent writer of the same key wrote the same bytes
    Ok(())
}

fn entry_digests(entry: &Value) -> Vec<String> {
    let mut out: Vec<&Value> = vec![&entry["blob"]];
    for k in ["head", "tail"] {
        out.extend(entry.get(k).and_then(Value::as_array).into_iter().flatten());
    }
    out.into_iter().filter_map(Value::as_str).filter(|d| is_digest(d)).map(String::from).collect()
}

/// Requests in flight at once: each object is one round trip, so a render with a few dozen objects would otherwise spend
/// seconds waiting on latency alone.
const PARALLEL: usize = 8;

/// `f` over every distinct digest of `keys`, on up to [`PARALLEL`] threads.
fn each_key<T: Send>(keys: &[String], f: impl Fn(&str) -> T + Sync) -> Vec<T> {
    let mut seen = HashSet::new();
    let keys: Vec<&str> = keys.iter().map(String::as_str).filter(|k| is_digest(k) && seen.insert(*k)).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let out = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|sc| {
        for _ in 0..PARALLEL.min(keys.len()) {
            sc.spawn(|| {
                while let Some(k) = keys.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    let v = f(k);
                    out.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(v);
                }
            });
        }
    });
    out.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Copy one entry and its blobs into the local cache directory; the entry last, so it never points at a missing blob.
fn pull_one(ctx: &Ctx, cache_url: &str, cache_dir: &Path, key: &str) -> bool {
    let local = cache_dir.join(rel("ac", key));
    let incoming = local.with_extension("json.incoming");
    if !get(ctx, cache_url, &rel("ac", key), &incoming) {
        return false;
    }
    let Some(entry) = std::fs::read(&incoming).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else {
        let _ = std::fs::remove_file(&incoming);
        return false;
    };
    let mut ok = true;
    for d in entry_digests(&entry) {
        let dest = cache_dir.join(rel("cas", &d));
        if !dest.exists() && !get(ctx, cache_url, &rel("cas", &d), &dest) {
            ok = false;
        }
    }
    if ok && std::fs::rename(&incoming, &local).is_ok() {
        return true;
    }
    let _ = std::fs::remove_file(&incoming);
    false
}

/// Copy the entries for `keys` (and the blobs they name) from the shared cache into the local cache directory. Missing or
/// unreadable objects are simply not copied: the render then treats those units as misses.
pub fn pull(ctx: &Ctx, cache_url: &str, cache_dir: &Path, keys: &[String]) -> usize {
    each_key(keys, |k| pull_one(ctx, cache_url, cache_dir, k)).into_iter().filter(|got| *got).count()
}

/// Upload one local entry: blobs first, the entry last (a reader never finds an entry without its blobs). `false`: there
/// is no such local entry.
fn push_one(ctx: &Ctx, cache_url: &str, cache_dir: &Path, key: &str) -> CrResult<bool> {
    let local = cache_dir.join(rel("ac", key));
    let Ok(bytes) = std::fs::read(&local) else { return Ok(false) };
    let entry: Value = serde_json::from_slice(&bytes)?;
    for d in entry_digests(&entry) {
        put_new(ctx, cache_url, &rel("cas", &d), &cache_dir.join(rel("cas", &d)))?;
    }
    put_new(ctx, cache_url, &rel("ac", key), &local)?;
    Ok(true)
}

/// Upload the local entries for `keys`. The first error is returned after every other key was tried.
pub fn push(ctx: &Ctx, cache_url: &str, cache_dir: &Path, keys: &[String]) -> CrResult<usize> {
    let mut sent = 0;
    let mut first_err = None;
    for r in each_key(keys, |k| push_one(ctx, cache_url, cache_dir, k)) {
        match r {
            Ok(true) => sent += 1,
            Ok(false) => {}
            Err(e) => first_err = first_err.or(Some(e)),
        }
    }
    first_err.map_or(Ok(sent), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_cache_round_trips_an_entry_with_its_blob() {
        let ctx = Ctx::from_env();
        let (shared, mine, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let key = "a".repeat(64);
        let blob = "b".repeat(64);
        for (kind, name, body) in [("ac", &key, format!(r#"{{"blob":"{blob}"}}"#)), ("cas", &blob, "bytes".to_string())] {
            let p = mine.path().join(rel(kind, name));
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, body).unwrap();
        }
        let url = shared.path().to_str().unwrap();
        assert_eq!(push(&ctx, url, mine.path(), &[key.clone(), "not-a-digest".into()]).unwrap(), 1);
        assert_eq!(pull(&ctx, url, other.path(), std::slice::from_ref(&key)), 1);
        assert_eq!(std::fs::read(other.path().join(rel("cas", &blob))).unwrap(), b"bytes");
        assert_eq!(pull(&ctx, url, other.path(), &["c".repeat(64)]), 0);
    }
}
