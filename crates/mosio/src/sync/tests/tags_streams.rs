use super::*;

// ------------------------------------------------------------------------------------- tags, streams, workers

fn tag(d: &Path, name: &str, rev: &str) {
    revision::guarded(d, &Base::default(), |st| crate::takes::tag_add(st, name, Some(rev))).unwrap();
}

fn untag(d: &Path, name: &str) {
    revision::guarded(d, &Base::default(), |st| crate::takes::tag_delete(st, name)).unwrap();
}

fn last_line(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap().lines().last().unwrap().to_string()
}

/// Store `file` (a tracked file of project `d` that the store chunked) as one raw blob, the way a store written before
/// large files were chunked, or by a git import, holds it: no chunk list, the whole file under its digest.
fn unchunk(d: &Path, digest: &str, file: &str) {
    let blob = Store::open(d).unwrap().cache().blob_path(digest);
    std::fs::copy(d.join(file), &blob).unwrap();
    std::fs::remove_file(format!("{}.m", blob.display())).unwrap();
    let size = std::fs::metadata(&blob).unwrap().len();
    assert_eq!(Store::open(d).unwrap().cache().fs_blobs().form_of(digest), Some((false, size)));
}

fn small_streams() -> Limits {
    Limits { stream_min: 1 << 20, max_blob: 64 << 20 }
}

fn partials(store: &Path) -> usize {
    std::fs::read_dir(store.join("objects/partial")).map_or(0, |d| d.count())
}

#[test]
fn tags_travel_with_takes_stay_put_on_the_remote_and_move_only_with_force() {
    let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
    for_both(|h| {
        let a = project();
        remote::remote_add(a.path(), "origin", &h.url).unwrap();
        let r1 = commit(a.path(), "one");
        edit_text(a.path(), "two");
        let r2 = commit(a.path(), "two");
        tag(a.path(), "v1", &r1.id);
        tag(a.path(), "v2", &r2.id);
        let v = push(a.path(), None, None, &PushOpts::default()).unwrap();
        assert_eq!((n(&v, "tags", "total"), n(&v, "tags", "sent"), v["tags"]["forced"].clone()), (2, 2, json!([])), "{v:#}");
        let remote = FileRemote::open(&h.store, false).unwrap();
        assert_eq!(remote.tags().unwrap(), BTreeMap::from([("v1".to_string(), r1.id.clone()), ("v2".to_string(), r2.id.clone())]));
        assert_eq!(remote.refs().unwrap().len(), 1, "tags are not takes");
        let again = push(a.path(), None, None, &PushOpts::default()).unwrap();
        assert_eq!(
            (again["up_to_date"].clone(), n(&again, "tags", "sent"), n(&again, "tags", "skipped")),
            (json!(true), 0, 2),
            "{again:#}"
        );
        let f = fsck_remote(a.path(), "origin", false).unwrap();
        assert!(f["ok"] == true && f["stats"]["tags"] == 2, "{f:#}");
        // a clone and a fetch bring the tags
        let b = tempfile::tempdir().unwrap();
        let bd = b.path().join("copy");
        let c = clone(&h.url, &bd, false).unwrap();
        assert_eq!(c["fetched"]["tags"]["created"], json!(["v1", "v2"]), "{c:#}");
        assert_eq!(refs::read_ref(&bd, "tags", "v1").unwrap(), r1.id);
        assert_eq!(refs::read_ref(&bd, "tags", "v2").unwrap(), r2.id);
        edit_text(a.path(), "three");
        let r3 = commit(a.path(), "three");
        tag(a.path(), "v3", &r3.id);
        push(a.path(), None, None, &PushOpts::default()).unwrap();
        let left = fetch(&bd, None, true).unwrap();
        assert!(refs::read_ref(&bd, "tags", "v3").is_none(), "--no-tags leaves them: {left:#}");
        let got = fetch(&bd, None, false).unwrap();
        assert_eq!(got["tags"]["created"], json!(["v3"]), "{got:#}");
        assert_eq!(refs::read_ref(&bd, "tags", "v3").unwrap(), r3.id);
        // a local tag of the same name at another revision is kept and reported
        untag(&bd, "v1");
        tag(&bd, "v1", &r2.id);
        let kept = fetch(&bd, None, false).unwrap();
        assert_eq!(kept["tags"]["conflicts"][0]["name"], "v1", "{kept:#}");
        assert_eq!(refs::read_ref(&bd, "tags", "v1").unwrap(), r2.id);
        // the remote's tag does not move for a tag of this project that is somewhere else
        untag(a.path(), "v1");
        tag(a.path(), "v1", &r3.id);
        let e = push(a.path(), None, None, &PushOpts::default()).unwrap_err();
        assert_eq!(code(&e), "E_SYNC_TAG_EXISTS", "{e:#}");
        let d = e.downcast_ref::<SyncError>().unwrap().details.clone().unwrap();
        assert_eq!((d["ref"].as_str(), d["current"].as_str(), d["reason"].as_str()), (Some("v1"), Some(r1.id.as_str()), Some("exists")));
        assert_eq!(remote.tags().unwrap()["v1"], r1.id);
        let skipped = push(a.path(), None, None, &PushOpts { no_tags: true, ..Default::default() }).unwrap();
        assert_eq!(skipped["up_to_date"], true, "the take is current and the tags are left: {skipped:#}");
        // --force moves it, and the remote's reflog says so
        let forced = push(a.path(), None, None, &PushOpts { force: true, ..Default::default() }).unwrap();
        assert_eq!(forced["tags"]["forced"], json!(["v1"]), "{forced:#}");
        assert_eq!(remote.tags().unwrap()["v1"], r3.id);
        let log = h.store.join("logs/refs/tags/v1.jsonl");
        assert!(last_line(&log).contains("\"event\":\"push-force\"") && last_line(&log).contains(&r3.id), "{}", last_line(&log));
        assert!(std::fs::read_to_string(&log).unwrap().lines().next().unwrap().contains("\"event\":\"push\""));
        assert_eq!(
            std::fs::read_to_string(h.store.join("logs/refs/tags/v2.jsonl")).unwrap().lines().count(),
            1,
            "an untouched tag keeps one line"
        );
    });
}

#[test]
fn old_ci_takes_expire_and_other_takes_stay() {
    let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
    let h = hub(false, None);
    let a = project();
    remote::remote_add(a.path(), "origin", &h.url).unwrap();
    commit(a.path(), "one");
    let v = push_with(a.path(), None, None, &PushOpts::default(), TestFaults::default(), Limits::default()).unwrap();
    let rev = v["new"].as_str().unwrap().to_string();
    let store = FileRemote::open(&h.store, false).unwrap();
    store.cas_ref("ci-0123abcd", None, &rev, false, "hub:ci").unwrap();
    store.cas_ref("feature", None, &rev, false, "hub:ana").unwrap();
    // young: nothing goes
    assert!(store.expire_heads("ci-", 86_400).unwrap().is_empty());
    // old enough (age 0 here): only the ci- take goes, with a reflog line; main and feature stay
    assert_eq!(store.expire_heads("ci-", 0).unwrap(), vec!["ci-0123abcd".to_string()]);
    let heads: Vec<String> = store.refs().unwrap().into_keys().collect();
    assert_eq!(heads, vec!["feature".to_string(), "main".to_string()]);
    let log = refs::read_reflog(&h.store, "logs/refs/heads/ci-0123abcd.jsonl");
    assert_eq!(log.last().map(|e| e.event.as_str()), Some("expire"));
    assert!(h.store.join("revs").join(format!("{rev}.json")).is_file(), "the revision stays until a garbage collection");
}

#[test]
fn a_tag_can_reach_what_the_take_does_not_and_tags_and_takes_do_not_share_names() {
    let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
    for_both(|h| {
        let a = project();
        remote::remote_add(a.path(), "origin", &h.url).unwrap();
        let r1 = commit(a.path(), "one");
        edit_text(a.path(), "two");
        let r2 = commit(a.path(), "two");
        tag(a.path(), "later", &r2.id);
        // main goes back to r1: r2 is only reachable through the tag, and the push must still send it
        refs::update_ref(a.path(), "heads", "main", Some(&r2.id), &r1.id).unwrap();
        let v = push(a.path(), None, None, &PushOpts::default()).unwrap();
        assert_eq!(n(&v, "revisions", "sent"), 2, "{v:#}");
        assert!(h.store.join(format!("revs/{}.json", r2.id)).is_file());
        let f = fsck_remote(a.path(), "origin", false).unwrap();
        assert_eq!((f["ok"].clone(), f["stats"]["revisions"].clone()), (json!(true), json!(2)), "{f:#}");
        // the remote has a tag "side"; this project has a take "side": the push is refused, with or without --force
        let remote = FileRemote::open(&h.store, false).unwrap();
        remote.cas_tag("side", None, &r1.id, false, "t").unwrap();
        refs::update_ref(a.path(), "heads", "side", None, &r1.id).unwrap();
        for force in [false, true] {
            let e = push(a.path(), None, Some("side"), &PushOpts { force, ..Default::default() }).unwrap_err();
            assert_eq!(code(&e), "E_SYNC_TAG_EXISTS", "{e:#}");
        }
        // and the server refuses it for a client that does not check
        assert_eq!(code(&remote.cas_ref("side", None, &r1.id, false, "t").unwrap_err()), "E_SYNC_TAG_EXISTS");
        assert_eq!(code(&remote.cas_tag("main", None, &r1.id, false, "t").unwrap_err()), "E_SYNC_TAG_EXISTS");
        // a tag whose revision was never uploaded is refused
        assert_eq!(code(&remote.cas_tag("ghost", None, "0123456789abcdef", false, "t").unwrap_err()), "E_SYNC_MISSING");
        // a tag that changed between the read and the update is not overwritten, even by a forced push
        assert_eq!(code(&remote.cas_tag("later", Some(&r1.id), &r1.id, true, "t").unwrap_err()), "E_SYNC_TAG_EXISTS");
        assert_eq!(remote.tags().unwrap()["later"], r2.id);
    });
}

#[test]
fn parallel_workers_send_what_one_worker_sends_and_the_bounds_are_checked() {
    let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
    for_both(|h| {
        let a = project();
        for (i, name) in ["m1", "m2", "m3"].iter().enumerate() {
            std::fs::write(a.path().join(format!("assets/{name}.bin")), noise(5 << 20, 20 + i as u64)).unwrap();
        }
        std::fs::write(a.path().join("scenes/b.html"), "<h1 data-mosio-id=\"b/t\">b</h1>").unwrap();
        commit(a.path(), "many objects");
        remote::remote_add(a.path(), "origin", &h.url).unwrap();
        let many = push(a.path(), None, None, &PushOpts { jobs: Some(6), ..Default::default() }).unwrap();
        assert_eq!(many["jobs"], 6);
        let total = n(&many, "chunks", "total");
        assert!(total >= 16 && n(&many, "chunks", "sent") == total, "{many:#}");
        assert!(fsck_remote(a.path(), "origin", false).unwrap()["ok"] == true);
        // the same push to a second remote with one worker lands the same objects
        let h2 = hub(h.server.is_some(), None);
        remote::remote_add(a.path(), "second", &h2.url).unwrap();
        let one = push(a.path(), Some("second"), None, &PushOpts { jobs: Some(1), ..Default::default() }).unwrap();
        for k in ["objects", "chunks"] {
            assert_eq!((one[k]["total"].clone(), one[k]["sent"].clone()), (many[k]["total"].clone(), many[k]["sent"].clone()), "{k}");
        }
        assert_eq!(one["bytes"]["sent"], many["bytes"]["sent"]);
        let listing = |store: &Path| -> BTreeSet<String> {
            let mut out = BTreeSet::new();
            let mut stack = vec![store.join("objects")];
            while let Some(d) = stack.pop() {
                for e in std::fs::read_dir(d).unwrap().flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        stack.push(p);
                    } else {
                        out.insert(p.strip_prefix(store).unwrap().to_string_lossy().into_owned());
                    }
                }
            }
            out
        };
        assert_eq!(listing(&h.store), listing(&h2.store));
        assert_eq!(FileRemote::open(&h.store, false).unwrap().refs().unwrap(), FileRemote::open(&h2.store, false).unwrap().refs().unwrap());
    });
    for bad in [Some(0), Some(17)] {
        assert!(resolve_jobs(bad).unwrap_err().to_string().starts_with("E_ARGS"));
    }
    assert_eq!(resolve_jobs(Some(3)).unwrap(), 3);
}

#[test]
fn an_unchunked_file_streams_up_and_down_and_is_hashed_by_the_receiver() {
    let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
    for http in [false, true] {
        let lim = small_streams();
        let h = hub_with(http, None, lim);
        let a = project();
        remote::remote_add(a.path(), "origin", &h.url).unwrap();
        let r = commit(a.path(), "one");
        let big = r.files["assets/big.bin"].clone();
        unchunk(a.path(), &big, "assets/big.bin");
        let v = push_with(a.path(), None, None, &PushOpts::default(), TestFaults::default(), lim).unwrap();
        assert_eq!((n(&v, "objects", "streamed"), n(&v, "chunks", "total")), (1, 0), "{v:#}");
        assert!(n(&v, "bytes", "sent") >= 9 << 20 && n(&v, "bytes", "resumed") == 0, "{v:#}");
        let remote = FileRemote::open(&h.store, false).unwrap();
        assert_eq!(remote.stat(std::slice::from_ref(&big)).unwrap()[&big], Form { chunked: false, size: 9 << 20 });
        assert_eq!(partials(&h.store), 0, "the partial copy was published");
        assert!(fsck_remote(a.path(), "origin", false).unwrap()["ok"] == true);
        // down: a clone streams it, the bytes are the source's
        let b = tempfile::tempdir().unwrap();
        let bd = b.path().join("copy");
        let c = clone_with(&h.url, &bd, false, &lim).unwrap();
        assert!(n(&c["fetched"], "bytes", "received") >= 9 << 20, "{c:#}");
        assert_eq!(std::fs::read(bd.join("assets/big.bin")).unwrap(), noise(9 << 20, 7));
        assert_eq!(Store::open(&bd).unwrap().status().unwrap()["dirty"], false);
        assert!(crate::fsck::fsck(&bd, false).unwrap()["ok"] == true);
        // a limit below the file: refused before anything is sent, and before anything is downloaded
        let tiny = Limits { stream_min: 1 << 20, max_blob: 4 << 20 };
        let h2 = hub(http, None);
        remote::remote_add(a.path(), "second", &h2.url).unwrap();
        let e = push_with(a.path(), Some("second"), None, &PushOpts::default(), TestFaults::default(), tiny).unwrap_err();
        assert_eq!(code(&e), "E_SYNC_LIMIT", "{e:#}");
        assert_eq!(std::fs::read_dir(h2.store.join("revs")).unwrap().count(), 0);
        let bd2 = b.path().join("copy2");
        let e = clone_with(&h.url, &bd2, false, &tiny).unwrap_err();
        assert_eq!(code(&e), "E_SYNC_LIMIT", "{e:#}");
        assert!(!bd2.exists(), "a failed clone leaves nothing behind");
        // the server's own limit holds against a client that does not know it: GET /v1/limits tells the client, which
        // refuses the file before sending anything (a bare store has no server: its limit is the client's)
        if http {
            let h3 = hub_with(http, None, tiny);
            remote::remote_add(a.path(), "third", &h3.url).unwrap();
            let e = push_with(a.path(), Some("third"), None, &PushOpts::default(), TestFaults::default(), lim).unwrap_err();
            assert_eq!(code(&e), "E_SYNC_LIMIT", "{e:#}");
            assert!(FileRemote::open(&h3.store, false).unwrap().refs().unwrap().is_empty());
            assert_eq!(std::fs::read_dir(h3.store.join("revs")).unwrap().count(), 0, "nothing was sent");
        }
    }
}

#[test]
fn a_tampered_streamed_upload_is_refused_and_leaves_no_partial_copy() {
    let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
    for http in [false, true] {
        let lim = small_streams();
        let h = hub_with(http, None, lim);
        let a = project();
        remote::remote_add(a.path(), "origin", &h.url).unwrap();
        let r = commit(a.path(), "one");
        let big = r.files["assets/big.bin"].clone();
        unchunk(a.path(), &big, "assets/big.bin");
        let one = PushOpts { jobs: Some(1), ..Default::default() };
        let e = push_with(a.path(), None, None, &one, TestFaults { tamper: true, ..Default::default() }, lim).unwrap_err();
        assert_eq!(code(&e), "E_SYNC_HASH", "{e:#}");
        let remote = FileRemote::open(&h.store, false).unwrap();
        assert!(remote.refs().unwrap().is_empty());
        assert_eq!((partials(&h.store), remote.upload_offset(&big).unwrap()), (0, 0));
        assert!(remote.missing(Kind::Blob, std::slice::from_ref(&big)).unwrap().len() == 1, "nothing was published");
        push_with(a.path(), None, None, &one, TestFaults::default(), lim).unwrap();
    }
}

struct FailAt {
    data: Vec<u8>,
    at: usize,
    pos: usize,
}

impl Read for FailAt {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.pos >= self.at {
            return Err(std::io::Error::other("the link dropped"));
        }
        let end = (self.pos + buf.len()).min(self.at).min(self.data.len());
        buf[..end - self.pos].copy_from_slice(&self.data[self.pos..end]);
        let k = end - self.pos;
        self.pos = end;
        Ok(k)
    }
}

/// The bytes of an interrupted upload the remote holds, once the server thread has stopped writing.
fn settled(r: &dyn Remote, id: &str) -> u64 {
    let mut last = u64::MAX;
    for _ in 0..100 {
        let now = r.upload_offset(id).unwrap();
        if now == last {
            return now;
        }
        last = now;
        std::thread::sleep(std::time::Duration::from_millis(60));
    }
    panic!("the partial copy keeps growing");
}

#[test]
fn an_interrupted_upload_resumes_from_the_offset_the_remote_holds() {
    let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
    for_both(|h| {
        let r = remote::open(&h.url, true).unwrap();
        let data = noise(6 << 20, 5);
        let id = blake3::hash(&data).to_hex().to_string();
        let total = data.len() as u64;
        assert_eq!(r.upload_offset(&id).unwrap(), 0);
        let mut f = FailAt { data: data.clone(), at: 2_500_000, pos: 0 };
        assert!(r.put_blob_stream(&id, total, 0, &mut f).is_err());
        let held = settled(&*r, &id);
        assert!(held > 0 && held <= 2_500_000, "held {held}");
        // an upload that starts anywhere else is refused with the offset to resume from
        let e = r.put_blob_stream(&id, total, held + 1000, &mut &data[(held as usize + 1000)..]).unwrap_err();
        assert_eq!(code(&e), "E_SYNC_OFFSET", "{e:#}");
        let det = e.downcast_ref::<SyncError>().unwrap().details.clone().unwrap();
        assert_eq!(det["offset"], held);
        assert_eq!(r.upload_offset(&id).unwrap(), held, "a refused upload changes nothing");
        // resume: only the rest goes up
        let mut rest = &data[held as usize..];
        assert_eq!(r.put_blob_stream(&id, total, held, &mut rest).unwrap(), total);
        assert_eq!(r.get(Kind::Blob, &id).unwrap(), data);
        assert_eq!((r.upload_offset(&id).unwrap(), partials(&h.store)), (0, 0));
        // it is there now: another upload of it is a no-op, from any offset
        assert_eq!(r.put_blob_stream(&id, total, 0, &mut &data[..]).unwrap(), total);
        // starting over with offset 0 drops what a partial copy held
        let id2 = blake3::hash(&data[1..]).to_hex().to_string();
        let mut f = FailAt { data: data[1..].to_vec(), at: 1_000_000, pos: 0 };
        assert!(r.put_blob_stream(&id2, total - 1, 0, &mut f).is_err());
        settled(&*r, &id2);
        assert_eq!(r.put_blob_stream(&id2, total - 1, 0, &mut &data[1..]).unwrap(), total - 1);
        assert_eq!(r.get(Kind::Blob, &id2).unwrap(), data[1..]);
    });
}

#[test]
fn a_range_of_a_file_is_served_and_a_download_resumes_from_the_bytes_kept() {
    let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
    for http in [false, true] {
        let lim = small_streams();
        let h = hub_with(http, None, lim);
        let a = project();
        remote::remote_add(a.path(), "origin", &h.url).unwrap();
        let r = commit(a.path(), "one");
        let big = r.files["assets/big.bin"].clone();
        unchunk(a.path(), &big, "assets/big.bin");
        push_with(a.path(), None, None, &PushOpts::default(), TestFaults::default(), lim).unwrap();
        let data = noise(9 << 20, 7);
        let size = data.len() as u64;
        let rem = remote::open(&h.url, false).unwrap();
        // a byte range
        let mut s = rem.get_blob_stream(&big, 5 << 20).unwrap();
        assert_eq!((s.start, s.total), (5 << 20, size));
        let mut got = Vec::new();
        s.reader.read_to_end(&mut got).unwrap();
        assert_eq!(got, data[5 << 20..]);
        assert_eq!(code(&rem.get_blob_stream(&big, size + 1).err().unwrap()), "E_SYNC_OFFSET");
        // a store that already holds the first 3 MiB (an earlier run was killed) fetches the rest
        let dir = tempfile::tempdir().unwrap();
        let cas = dir.path().join("cas");
        std::fs::create_dir_all(&cas).unwrap();
        let fs = FsBlobStore::new(crate::safefs::Root::open(&cas).unwrap(), cas.clone());
        {
            let mut p = fs.open_partial(&big).unwrap();
            p.write_all(&data[..3 << 20]).unwrap();
        }
        let mut st = Stats::default();
        pull_stream(&*rem, &fs, &big, size, &mut st).unwrap();
        assert_eq!((st.resumed, st.bytes), (3 << 20, size - (3 << 20)));
        assert_eq!(fs.get(&big).unwrap(), data);
        assert_eq!(fs.partial_len(&big), 0);
        // a kept prefix that is wrong: the whole fails its hash, the partial copy goes, and the next run is clean
        let cas2 = dir.path().join("cas2");
        std::fs::create_dir_all(&cas2).unwrap();
        let fs2 = FsBlobStore::new(crate::safefs::Root::open(&cas2).unwrap(), cas2.clone());
        {
            let mut p = fs2.open_partial(&big).unwrap();
            p.write_all(&noise(3 << 20, 99)).unwrap();
        }
        let e = pull_stream(&*rem, &fs2, &big, size, &mut Stats::default()).unwrap_err();
        assert_eq!(code(&e), "E_SYNC_HASH", "{e:#}");
        assert_eq!((fs2.partial_len(&big), fs2.has(&big).unwrap()), (0, false));
        pull_stream(&*rem, &fs2, &big, size, &mut Stats::default()).unwrap();
        assert_eq!(fs2.get(&big).unwrap(), data);
        // a remote whose copy is damaged is refused by the receiver (the server streams without re-hashing)
        let p = h.store.join("objects").join(&big[..2]).join(&big);
        let mut bytes = std::fs::read(&p).unwrap();
        bytes[100] ^= 0xff;
        std::fs::write(&p, bytes).unwrap();
        let cas3 = dir.path().join("cas3");
        std::fs::create_dir_all(&cas3).unwrap();
        let fs3 = FsBlobStore::new(crate::safefs::Root::open(&cas3).unwrap(), cas3.clone());
        let e = pull_stream(&*rem, &fs3, &big, size, &mut Stats::default()).unwrap_err();
        assert_eq!(code(&e), "E_SYNC_HASH", "{e:#}");
        assert!(!fs3.has(&big).unwrap_or(false) && fs3.partial_len(&big) == 0);
    }
}

#[test]
fn sizes_parse_with_binary_units() {
    let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(remote::parse_size("1048576"), Some(1 << 20));
    assert_eq!(remote::parse_size("64M"), Some(64 << 20));
    assert_eq!(remote::parse_size("8 GiB"), Some(8 << 30));
    assert_eq!(remote::parse_size("512kb"), Some(512 << 10));
    for bad in ["", "G", "1.5G", "-1", "12X", "99999999999999999999"] {
        assert_eq!(remote::parse_size(bad), None, "{bad}");
    }
}
