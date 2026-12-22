use super::*;

pub(crate) fn tmp_store(tag: &str) -> (FsBlobStore, PathBuf) {
    let d = std::env::temp_dir().join(format!("mosio-store-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    (FsBlobStore::new(Root::open(&d).unwrap(), d.clone()), d)
}

#[test]
fn put_get_has_list_size_delete() {
    let (s, d) = tmp_store("basic");
    let id = blake3::hash(b"hello").to_hex().to_string();
    assert!(!s.has(&id).unwrap());
    assert_eq!(s.put(&id, b"hello").unwrap(), PutOutcome::Stored);
    assert_eq!(s.put(&id, b"hello").unwrap(), PutOutcome::Exists);
    assert!(s.has(&id).unwrap());
    assert_eq!(s.get(&id).unwrap(), b"hello");
    assert_eq!(s.size(&id).unwrap(), 5);
    let l = s.list().unwrap();
    assert_eq!(l.len(), 1);
    assert_eq!(l[0].id, id);
    assert_eq!(s.health(&id).unwrap(), Health::Ok);
    s.delete(&id).unwrap();
    s.delete(&id).unwrap(); // idempotent
    assert!(!s.has(&id).unwrap());
    assert_eq!(s.health(&id).unwrap(), Health::Missing);
    assert!(matches!(s.get(&id), Err(StoreError::Missing(_))));
    std::fs::remove_dir_all(d).ok();
}

#[test]
fn a_partial_copy_is_kept_across_writers_published_whole_and_dropped_when_wrong() {
    use std::io::Write;
    let (s, d) = tmp_store("partial");
    let data: Vec<u8> = (0..300_000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
    let id = blake3::hash(&data).to_hex().to_string();
    assert_eq!(s.partial_len(&id), 0);
    {
        let mut p = s.open_partial(&id).unwrap();
        assert_eq!(p.held(), 0);
        p.write_all(&data[..100_000]).unwrap();
    }
    assert_eq!(s.partial_len(&id), 100_000, "what a dead writer left is kept");
    assert!(!s.has(&id).unwrap(), "a partial copy is not a blob");
    let mut p = s.open_partial(&id).unwrap();
    assert_eq!(p.held(), 100_000, "the next writer starts at its end");
    p.write_all(&data[100_000..]).unwrap();
    assert_eq!(s.finish_partial(p, data.len() as u64).unwrap(), PutOutcome::Stored);
    assert_eq!((s.partial_len(&id), s.get(&id).unwrap()), (0, data.clone()));
    assert_eq!(s.health(&id).unwrap(), Health::Ok);
    // a copy that does not hash to the id is deleted, not published
    let bad = blake3::hash(b"other").to_hex().to_string();
    let mut p = s.open_partial(&bad).unwrap();
    p.write_all(b"not other").unwrap();
    assert!(matches!(s.finish_partial(p, 9), Err(StoreError::Mismatch { .. })));
    assert_eq!(s.partial_len(&bad), 0);
    assert!(!s.has(&bad).unwrap());
    // restart drops what is held
    let mut p = s.open_partial(&bad).unwrap();
    p.write_all(b"abc").unwrap();
    p.restart().unwrap();
    assert_eq!(p.held(), 0);
    drop(p);
    assert!(s.open_partial("../x").is_err());
    std::fs::remove_dir_all(d).ok();
}

#[test]
fn a_partial_copy_is_hashed_as_it_is_written_and_a_resumed_one_hashes_its_prefix_once() {
    use std::io::Write;
    let (s, d) = tmp_store("partial-hash");
    let data: Vec<u8> = (0..500_000u32).map(|i| (i.wrapping_mul(40503) >> 7) as u8).collect();
    let id = blake3::hash(&data).to_hex().to_string();
    {
        let mut p = s.open_partial(&id).unwrap();
        p.write_all(&data[..123_457]).unwrap();
        assert_eq!((p.hashed(), p.held()), (123_457, 123_457), "the running hash covers every byte written");
    }
    let mut p = s.open_partial(&id).unwrap();
    assert_eq!((p.hashed(), p.held()), (123_457, 123_457), "a resume hashes what it found once, when it opens the copy");
    p.write_all(&data[123_457..]).unwrap();
    assert_eq!(p.hashed(), data.len() as u64);
    // the answer comes from the running hash: the copy on disk is not read again when it is published
    assert_eq!(p.hasher.clone().finalize().to_hex().to_string(), id);
    assert_eq!(s.finish_partial(p, data.len() as u64).unwrap(), PutOutcome::Stored);
    assert_eq!(s.get(&id).unwrap(), data);
    // a copy whose bytes are not the id's is refused and dropped, also after a resume
    let bad = blake3::hash(b"something else").to_hex().to_string();
    {
        let mut p = s.open_partial(&bad).unwrap();
        p.write_all(b"half").unwrap();
    }
    let mut p = s.open_partial(&bad).unwrap();
    p.write_all(b" of the wrong file").unwrap();
    assert!(matches!(s.finish_partial(p, 22), Err(StoreError::Mismatch { .. })));
    assert_eq!(s.partial_len(&bad), 0);
    assert!(!s.has(&bad).unwrap());
    std::fs::remove_dir_all(d).ok();
}

#[test]
fn read_from_streams_a_blob_from_an_offset() {
    let (s, d) = tmp_store("readfrom");
    let data: Vec<u8> = (0..70_000u32).map(|i| (i % 251) as u8).collect();
    let id = blake3::hash(&data).to_hex().to_string();
    s.put(&id, &data).unwrap();
    for off in [0u64, 1, 65_536, 70_000] {
        let (mut r, size) = s.read_from(&id, off).unwrap();
        let mut got = Vec::new();
        r.read_to_end(&mut got).unwrap();
        assert_eq!((size, got), (70_000, data[off as usize..].to_vec()), "offset {off}");
    }
    assert!(s.read_from(&id, 70_001).is_err());
    assert!(matches!(s.read_from(&blake3::hash(b"x").to_hex(), 0), Err(StoreError::Missing(_))));
    std::fs::remove_dir_all(d).ok();
}

#[test]
fn put_refuses_bytes_that_do_not_hash_to_the_id_and_bad_ids() {
    let (s, d) = tmp_store("mismatch");
    let id = blake3::hash(b"a").to_hex().to_string();
    assert!(matches!(s.put(&id, b"b"), Err(StoreError::Mismatch { .. })));
    assert!(matches!(s.has("../etc/passwd"), Err(StoreError::BadId(_))));
    assert!(!s.has(&id).unwrap());
    std::fs::remove_dir_all(d).ok();
}

#[test]
fn corrupt_blob_is_never_served_and_is_replaced() {
    let (s, d) = tmp_store("corrupt");
    let id = blake3::hash(b"segment bytes").to_hex().to_string();
    s.put(&id, b"segment bytes").unwrap();
    std::fs::write(s.path_of(&id), b"trunc").unwrap();
    assert_eq!(s.health(&id).unwrap(), Health::Corrupt);
    assert!(matches!(s.get(&id), Err(StoreError::Corrupt(_))));
    assert!(s.verified_path(&id).is_none());
    assert_eq!(s.put(&id, b"segment bytes").unwrap(), PutOutcome::Stored);
    assert!(s.verified_path(&id).is_some());
    std::fs::remove_dir_all(d).ok();
}

#[test]
fn reusing_a_blob_refreshes_its_mtime_and_stale_tmp_is_found() {
    let (s, d) = tmp_store("touch");
    let id = blake3::hash(b"x").to_hex().to_string();
    s.put(&id, b"x").unwrap();
    let old = SystemTime::now() - std::time::Duration::from_secs(40 * 86400);
    crate::platform::set_mtime(&s.path_of(&id), old).unwrap();
    s.put(&id, b"x").unwrap();
    assert!(s.stat(&id).unwrap().modified > old + std::time::Duration::from_secs(86400), "dedupe hit must refresh mtime");
    let tmp = d.join(&id[..2]).join(".tmp-deadbeef");
    std::fs::write(&tmp, b"partial").unwrap();
    assert!(s.stale_tmp(std::time::Duration::from_secs(600)).is_empty(), "a young temp file may belong to a live writer");
    std::fs::File::options().write(true).open(&tmp).unwrap().set_modified(old).unwrap();
    assert_eq!(s.stale_tmp(std::time::Duration::from_secs(600)).len(), 1);
    assert_eq!(s.list().unwrap().len(), 1, "temp files are not blobs");
    std::fs::remove_dir_all(d).ok();
}

fn rnd(seed: &str, n: usize) -> Vec<u8> {
    let mut v = vec![0u8; n];
    blake3::Hasher::new_derive_key(seed).finalize_xof().fill(&mut v);
    v
}

fn file(d: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let p = d.join("src");
    std::fs::create_dir_all(&p).unwrap();
    std::fs::write(p.join(name), bytes).unwrap();
    p.join(name)
}

fn hex(b: &[u8]) -> String {
    blake3::hash(b).to_hex().to_string()
}

#[test]
fn tracked_text_is_compressed_under_the_same_digest() {
    let (s, d) = tmp_store("zstd");
    let text: String = (0..2000).map(|i| format!("<p class=\"row\">line {i}</p>\n")).collect();
    let src = file(&d, "a.html", text.as_bytes());
    let id = s.put_tracked(&src, None).unwrap();
    assert_eq!(id, hex(text.as_bytes()), "the digest is the whole file's, as in v1");
    assert!(!s.path_of(&id).exists());
    let z = d.join(&id[..2]).join(format!("{id}.z"));
    assert!(z.is_file() && z.metadata().unwrap().len() < text.len() as u64 / 3);
    assert_eq!(s.get(&id).unwrap(), text.as_bytes());
    assert_eq!(s.stat(&id).unwrap().kind, BlobKind::Zstd);
    assert_eq!(std::fs::read(s.verified_path(&id).unwrap()).unwrap(), text.as_bytes());
    assert_eq!(s.read_range(&id, 10, 20).unwrap(), &text.as_bytes()[10..30]);
    assert_eq!(s.health(&id).unwrap(), Health::Ok);
    // the stat cache path: a known digest reuses it without reading the file
    assert_eq!(s.put_tracked(&src, Some(&id)).unwrap(), id);
    assert_eq!(s.list().unwrap().len(), 1);
    // a corrupt frame is never served
    std::fs::remove_dir_all(d.join("mat")).unwrap(); // the scratch copy made above was a verified one
    std::fs::write(&z, b"not zstd").unwrap();
    assert!(s.get(&id).is_err());
    assert_eq!(s.health(&id).unwrap(), Health::Corrupt);
    assert!(s.verified_path(&id).is_none());
    std::fs::remove_dir_all(d).ok();
}

#[test]
fn small_and_incompressible_files_stay_raw() {
    let (s, d) = tmp_store("raw");
    let tiny = file(&d, "t.txt", b"hello");
    let id = s.put_tracked(&tiny, None).unwrap();
    assert!(s.path_of(&id).is_file());
    let bin = rnd("incompressible", 100_000);
    let id = s.put_tracked(&file(&d, "b.bin", &bin), None).unwrap();
    assert!(s.path_of(&id).is_file(), "binary below the chunk threshold is stored as it is");
    std::fs::remove_dir_all(d).ok();
}

#[test]
fn large_media_is_chunked_and_reads_back_whole_and_in_ranges() {
    let (s, d) = tmp_store("chunked");
    let data = rnd("media", 13 * (1 << 20) + 12_345);
    let src = file(&d, "m.mp4", &data);
    let id = s.put_tracked(&src, None).unwrap();
    assert_eq!(id, hex(&data));
    assert_eq!(id, hash_file(&src).unwrap(), "same digest as the v1 whole-file hash");
    assert!(!s.path_of(&id).exists());
    let m = s.manifest_of(&id).expect("chunked");
    assert_eq!(m.size, data.len() as u64);
    assert!(m.chunks.len() >= 8);
    assert_eq!(s.get(&id).unwrap(), data);
    let mut got = Vec::new();
    s.open_reader(&id).unwrap().read_to_end(&mut got).unwrap();
    assert_eq!(got, data);
    for (off, len) in [(0u64, 10u64), (255_000, 600_000), (5 << 20, 3 << 20), (data.len() as u64 - 7, 100), (data.len() as u64 + 5, 3)] {
        let want = &data[(off as usize).min(data.len())..((off + len) as usize).min(data.len())];
        assert_eq!(s.read_range(&id, off, len).unwrap(), want, "range {off}+{len}");
    }
    assert_eq!(s.health(&id).unwrap(), Health::Ok);
    assert!(s.chunk_defects(&id, true).is_empty());
    assert_eq!(std::fs::read(s.verified_path(&id).unwrap()).unwrap(), data);
    assert_eq!(s.list().unwrap().len(), 1);
    assert_eq!(s.list_chunks().unwrap().len(), m.chunks.len());
    // storing it again changes nothing
    assert_eq!(s.put_tracked(&src, Some(&id)).unwrap(), id);
    assert_eq!(s.list_chunks().unwrap().len(), m.chunks.len());
    // a damaged chunk is found, named and never served
    let victim = &m.chunks[2].0;
    let cp = d.join("chunks").join(&victim[..2]).join(victim);
    let mut bytes = std::fs::read(&cp).unwrap();
    bytes[100] ^= 1;
    std::fs::write(&cp, &bytes).unwrap();
    assert_eq!(s.chunk_defects(&id, true), vec![ChunkDefect::Corrupt(victim.clone())]);
    assert!(s.chunk_defects(&id, false).is_empty(), "the quick check only looks for presence");
    assert!(s.get(&id).is_err());
    assert_eq!(s.health(&id).unwrap(), Health::Corrupt);
    let mut sink = Vec::new();
    assert!(s.open_reader(&id).unwrap().read_to_end(&mut sink).is_err());
    std::fs::remove_file(&cp).unwrap();
    assert_eq!(s.chunk_defects(&id, false), vec![ChunkDefect::Missing(victim.clone())]);
    // committing the file again repairs the missing chunk
    assert_eq!(s.put_tracked(&src, Some(&id)).unwrap(), id);
    assert!(s.chunk_defects(&id, true).is_empty());
    std::fs::remove_dir_all(d).ok();
}

fn shared_fraction(s: &FsBlobStore, a: &str, b: &str) -> f64 {
    let ma = s.manifest_of(a).unwrap();
    let mb = s.manifest_of(b).unwrap();
    let have: std::collections::HashSet<&String> = ma.chunks.iter().map(|c| &c.0).collect();
    mb.chunks.iter().filter(|c| have.contains(&c.0)).map(|c| c.1).sum::<u64>() as f64 / mb.size as f64
}

#[test]
fn appended_and_edited_files_share_at_least_90_percent_of_their_chunks() {
    let (s, d) = tmp_store("dedupe");
    let a = rnd("dedupe", 40 << 20);
    let ia = s.put_tracked(&file(&d, "a.bin", &a), None).unwrap();
    let mut appended = a.clone();
    appended.extend(rnd("more", 2 << 20));
    let ib = s.put_tracked(&file(&d, "b.bin", &appended), None).unwrap();
    let mut edited = a;
    edited[17 << 20..(17 << 20) + 300_000].copy_from_slice(&rnd("patch", 300_000));
    let ic = s.put_tracked(&file(&d, "c.bin", &edited), None).unwrap();
    assert!(shared_fraction(&s, &ia, &ib) >= 0.9);
    assert!(shared_fraction(&s, &ia, &ic) >= 0.9);
    let total: usize = [&ia, &ib, &ic].iter().map(|i| s.manifest_of(i).unwrap().chunks.len()).sum();
    assert!(s.list_chunks().unwrap().len() * 10 < total * 5, "{} chunk files for {total} chunk uses", s.list_chunks().unwrap().len());
    std::fs::remove_dir_all(d).ok();
}

#[test]
fn packed_objects_read_exactly_like_loose_ones() {
    let (s, d) = tmp_store("pack");
    let text: String = (0..3000).map(|i| format!("row {i}\n")).collect();
    let big = rnd("packed media", 9 << 20);
    let small = rnd("small blob", 5000);
    let ids = [
        s.put_tracked(&file(&d, "t.txt", text.as_bytes()), None).unwrap(),
        s.put_tracked(&file(&d, "m.bin", &big), None).unwrap(),
        s.put_tracked(&file(&d, "s.bin", &small), None).unwrap(),
    ];
    let chunk_ids: Vec<String> = s.list_chunks().unwrap().into_iter().map(|c| c.id).collect();
    let want: Vec<Vec<u8>> = ids.iter().map(|i| s.get(i).unwrap()).collect();
    let ranges: Vec<Vec<u8>> = ids.iter().map(|i| s.read_range(i, 100_000, 1_500_000).unwrap()).collect();
    let kinds: Vec<BlobKind> = ids.iter().map(|i| s.stat(i).unwrap().kind).collect();
    let mut objs: Vec<(u8, String)> = ids.iter().map(|i| (KIND_BLOB, i.clone())).collect();
    objs.extend(chunk_ids.iter().map(|c| (KIND_CHUNK, c.clone())));
    let out = s.pack_loose(&objs).unwrap();
    assert_eq!(out.objects, objs.len());
    assert_eq!(out.skipped, 0);
    assert!(!out.packs.is_empty());
    for i in &ids {
        assert!(
            !s.path_of(i).exists() && !d.join(&i[..2]).join(format!("{i}.z")).exists() && !d.join(&i[..2]).join(format!("{i}.m")).exists()
        );
    }
    assert!(s.list_chunks().unwrap().iter().all(|c| c.packed && !c.loose));
    for (n, i) in ids.iter().enumerate() {
        assert!(s.has(i).unwrap());
        assert_eq!(s.get(i).unwrap(), want[n], "get parity");
        assert_eq!(s.read_range(i, 100_000, 1_500_000).unwrap(), ranges[n], "range parity");
        assert_eq!(s.stat(i).unwrap().kind, kinds[n]);
        assert_eq!(s.health(i).unwrap(), Health::Ok);
        let mut r = Vec::new();
        s.open_reader(i).unwrap().read_to_end(&mut r).unwrap();
        assert_eq!(r, want[n], "stream parity");
        assert_eq!(std::fs::read(s.verified_path(i).unwrap()).unwrap(), want[n], "materialized parity");
    }
    assert_eq!(s.list().unwrap().len(), 3);
    assert!(s.list().unwrap().iter().all(|b| b.packed && !b.loose));
    // a fresh handle sees them too, and fsck-level checks pass
    let s2 = FsBlobStore::new(Root::open(&d).unwrap(), d.clone());
    assert_eq!(s2.get(&ids[1]).unwrap(), big);
    let c = s2.check_packs(true);
    assert!(c.corrupt.is_empty() && c.missing.is_empty() && c.orphans.is_empty() && c.packs == out.packs.len(), "{c:?}");
    // re-storing a packed blob does not create a loose copy
    s.put_tracked(&d.join("src/t.txt"), Some(&ids[0])).unwrap();
    s.put(&ids[2], &small).unwrap();
    assert!(!s.path_of(&ids[2]).exists() && !d.join(&ids[0][..2]).join(format!("{}.z", ids[0])).exists());
    // rewriting a pack without some records drops exactly those
    let name = out.packs[0].clone();
    let drop_id = chunk_ids[0].clone();
    let rw = s.rewrite_pack(&name, &|k, id| !(k == KIND_CHUNK && id == drop_id)).unwrap();
    assert!(rw.dropped == 1 && rw.new_bytes < rw.old_bytes);
    assert!(!s.list_chunks().unwrap().iter().any(|c| c.id == chunk_ids[0]));
    let c = s.check_packs(true);
    assert!(c.corrupt.is_empty() && c.missing.is_empty(), "{c:?}");
    // a flipped byte in a pack is detected
    let any = s.packs()[0].clone();
    let mut bytes = std::fs::read(&any.path).unwrap();
    bytes[40] ^= 1;
    std::fs::write(&any.path, &bytes).unwrap();
    assert_eq!(s.check_packs(true).corrupt.len(), 1);
    std::fs::remove_dir_all(d).ok();
}

#[test]
#[ignore = "a 1 GiB file: run with --ignored (once, in the sandbox)"]
fn one_gib_file_chunk_roundtrips_and_verifies() {
    let (s, d) = tmp_store("gib");
    let src = d.join("src").join("big.mov");
    std::fs::create_dir_all(src.parent().unwrap()).unwrap();
    {
        use std::io::Write;
        let mut f = std::io::BufWriter::new(std::fs::File::create(&src).unwrap());
        let mut xof = blake3::Hasher::new_derive_key("one gib").finalize_xof();
        let mut buf = vec![0u8; 1 << 20];
        for _ in 0..1024 {
            xof.fill(&mut buf);
            f.write_all(&buf).unwrap();
        }
    }
    let t = std::time::Instant::now();
    let id = s.put_tracked(&src, None).unwrap();
    eprintln!("1 GiB stored in {:?}", t.elapsed());
    assert_eq!(id, hash_file(&src).unwrap(), "whole-file digest equals the v1 digest");
    let m = s.manifest_of(&id).unwrap();
    assert_eq!(m.size, 1 << 30);
    eprintln!("{} chunks", m.chunks.len());
    let t = std::time::Instant::now();
    assert_eq!(s.health(&id).unwrap(), Health::Ok);
    eprintln!("verified in {:?}", t.elapsed());
    let mut h = blake3::Hasher::new();
    std::io::copy(&mut s.open_reader(&id).unwrap(), &mut h).unwrap();
    assert_eq!(h.finalize().to_hex().to_string(), id);
    let tail = s.read_range(&id, (1 << 30) - 1000, 5000).unwrap();
    assert_eq!(tail.len(), 1000);
    let again = std::time::Instant::now();
    s.put_tracked(&src, Some(&id)).unwrap();
    eprintln!("second store (all chunks present) in {:?}", again.elapsed());
    std::fs::remove_dir_all(d).ok();
}
#[test]
fn ref_store_compare_and_swap_creates_moves_and_refuses_a_stale_old() {
    let d = std::env::temp_dir().join(format!("mosio-refstore-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let s = FsRefStore::new(&d, "heads").unwrap();
    let (a, b, c) = ("aaaaaaaaaaaaaaaa", "bbbbbbbbbbbbbbbb", "cccccccccccccccc");
    assert_eq!(s.read("main").unwrap(), None);
    s.cas_update("main", None, a).unwrap();
    // creating what exists, and moving from a value it is not at, are conflicts that name the current value
    for old in [None, Some(b)] {
        match s.cas_update("main", old, c) {
            Err(RefError::Conflict { current }) => assert_eq!(current.as_deref(), Some(a)),
            other => panic!("{other:?}"),
        }
    }
    s.cas_update("main", Some(a), b).unwrap();
    s.cas_update("alt", None, c).unwrap();
    assert_eq!(s.list().unwrap(), vec![("alt".to_string(), c.to_string()), ("main".to_string(), b.to_string())]);
    assert!(matches!(s.cas_update("Bad Name", None, a), Err(RefError::Bad(_))));
    assert!(matches!(s.cas_update("x", None, "not-an-id"), Err(RefError::Bad(_))));
    // remote-tracking refs live below refs/remotes/<name>
    let t = FsRefStore::new(&d, "remotes/origin").unwrap();
    t.cas_update("main", None, c).unwrap();
    assert_eq!(t.list().unwrap(), vec![("main".to_string(), c.to_string())]);
    assert_eq!(s.read("main").unwrap().as_deref(), Some(b));
    std::fs::remove_dir_all(d).ok();
}

#[test]
fn blob_pieces_travel_checked_and_a_manifest_must_describe_its_blob() {
    let (s, d) = tmp_store("pieces");
    let data: Vec<u8> = (0..300_000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
    let id = blake3::hash(&data).to_hex().to_string();
    let src = d.join("big.bin");
    std::fs::write(&src, &data).unwrap();
    let (t, d2) = tmp_store("pieces-dst");
    let m = Manifest::new(&id, data.len() as u64, vec![(id.clone(), data.len() as u64)]);
    // a chunk is checked against its id, and a manifest against the blob it claims to describe
    assert!(matches!(t.put_chunk_checked(&id, b"nope"), Err(StoreError::Mismatch { .. })));
    assert_eq!(t.put_chunk_checked(&id, &data).unwrap(), PutOutcome::Stored);
    assert_eq!(t.put_chunk_checked(&id, &data).unwrap(), PutOutcome::Exists);
    assert_eq!(t.get_chunk(&id).unwrap(), data);
    let other = blake3::hash(b"other").to_hex().to_string();
    assert!(t.put_manifest(&other, &m.to_bytes()).is_err(), "a manifest for another blob");
    assert_eq!(t.put_manifest(&id, &m.to_bytes()).unwrap(), PutOutcome::Stored);
    assert_eq!(t.form_of(&id), Some((true, data.len() as u64)));
    assert_eq!(t.get(&id).unwrap(), data);
    assert_eq!(s.form_of(&id), None);
    std::fs::remove_dir_all(d).ok();
    std::fs::remove_dir_all(d2).ok();
}
