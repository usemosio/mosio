mod tags_streams;

use super::*;
use crate::remote::FileRemote;
use std::io::Write;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// A remote under test: a bare store in a directory, reached by path or through the reference server.
struct Hub {
    url: String,
    store: PathBuf,
    _dir: tempfile::TempDir,
    stop: Arc<AtomicBool>,
    server: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Hub {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.server.take() {
            let _ = h.join();
        }
    }
}

fn hub(http: bool, token: Option<&str>) -> Hub {
    hub_with(http, token, Limits::default())
}

fn hub_with(http: bool, token: Option<&str>, limits: Limits) -> Hub {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("store");
    let stop = Arc::new(AtomicBool::new(false));
    if !http {
        FileRemote::open(&store, true).unwrap();
        return Hub { url: store.to_string_lossy().into_owned(), store, _dir: dir, stop, server: None };
    }
    let remote = Arc::new(FileRemote::open(&store, true).unwrap().with_limits(limits));
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let (s2, tok) = (stop.clone(), token.map(String::from));
    let server = std::thread::spawn(move || crate::remote_serve::serve_on(l, remote, tok, s2).unwrap());
    Hub { url, store, _dir: dir, stop, server: Some(server) }
}

fn for_both(f: impl Fn(&Hub)) {
    for http in [false, true] {
        f(&hub(http, None));
    }
}

/// pseudo-random bytes: not text (so the store chunks it) and without repeats (so chunks differ)
fn noise(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

fn project() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("scenes")).unwrap();
    std::fs::create_dir_all(d.path().join("assets")).unwrap();
    std::fs::write(d.path().join("mosio.json"), "{\"mosio\":1}").unwrap();
    std::fs::write(d.path().join("scenes/a.html"), "<h1 data-mosio-id=\"a/t\">one</h1>").unwrap();
    std::fs::write(d.path().join("assets/big.bin"), noise(9 << 20, 7)).unwrap();
    d
}

fn commit(d: &Path, msg: &str) -> Revision {
    revision::guarded(d, &Base::default(), |st| Ok(st.commit(msg)?.0)).unwrap()
}

fn edit_text(d: &Path, text: &str) {
    std::fs::write(d.join("scenes/a.html"), format!("<h1 data-mosio-id=\"a/t\">{text}</h1>")).unwrap();
}

fn code(e: &anyhow::Error) -> String {
    e.downcast_ref::<SyncError>().map(|s| s.code.clone()).unwrap_or_else(|| format!("{e:#}"))
}

fn n(v: &Value, a: &str, b: &str) -> u64 {
    v[a][b].as_u64().unwrap_or_else(|| panic!("{a}.{b} in {v:#}"))
}

fn tip(d: &Path, take: &str) -> String {
    refs::read_ref(d, "heads", take).unwrap()
}

#[test]
fn a_second_push_sends_only_the_chunks_that_changed() {
    let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
    for_both(|h| {
        let a = project();
        remote::remote_add(a.path(), "origin", &h.url).unwrap();
        commit(a.path(), "one");
        let v1 = push(a.path(), None, None, &PushOpts::default()).unwrap();
        let total = n(&v1, "chunks", "total");
        assert!(total >= 4 && n(&v1, "chunks", "sent") == total && n(&v1, "revisions", "sent") == 1, "{v1:#}");
        // append 200 KiB to the 9 MiB file: nearly all its chunks are unchanged
        let mut f = std::fs::OpenOptions::new().append(true).open(a.path().join("assets/big.bin")).unwrap();
        f.write_all(&noise(200 << 10, 99)).unwrap();
        drop(f);
        commit(a.path(), "longer");
        let v2 = push(a.path(), None, None, &PushOpts::default()).unwrap();
        assert_eq!(n(&v2, "revisions", "sent"), 1, "{v2:#}");
        assert!(n(&v2, "chunks", "sent") <= 3 && n(&v2, "chunks", "skipped") + 3 >= n(&v2, "chunks", "total"), "{v2:#}");
        assert!(n(&v2, "bytes", "sent") < 2 << 20, "{v2:#}");
        // nothing new: nothing sent
        let v3 = push(a.path(), None, None, &PushOpts::default()).unwrap();
        assert_eq!((v3["up_to_date"].clone(), n(&v3, "bytes", "sent")), (json!(true), 0), "{v3:#}");
        // the remote's ref is the tip and its store holds both revisions
        assert_eq!(FileRemote::open(&h.store, false).unwrap().refs().unwrap()["main"], tip(a.path(), "main"));
        assert_eq!(std::fs::read_dir(h.store.join("revs")).unwrap().count(), 2);
    });
}

#[test]
fn clone_then_pull_fast_forwards_and_a_diverged_take_is_refused_until_forced() {
    let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
    for_both(|h| {
        let a = project();
        remote::remote_add(a.path(), "origin", &h.url).unwrap();
        commit(a.path(), "one");
        push(a.path(), None, None, &PushOpts::default()).unwrap();
        let b = tempfile::tempdir().unwrap();
        let bd = b.path().join("copy");
        let v = clone(&h.url, &bd, false).unwrap();
        assert_eq!(v["tip"], tip(a.path(), "main"));
        assert_eq!(std::fs::read(bd.join("assets/big.bin")).unwrap(), std::fs::read(a.path().join("assets/big.bin")).unwrap());
        assert_eq!(Store::open(&bd).unwrap().status().unwrap()["dirty"], false);
        assert!(crate::fsck::fsck(&bd, false).unwrap()["ok"] == true);
        assert!(clone(&h.url, &bd, false).unwrap_err().to_string().starts_with("E_CLONE_TARGET"), "a directory with a project in it");
        // the source moves ahead; the copy fetches (nothing local moves) and pulls (fast-forward)
        edit_text(a.path(), "two");
        let two = commit(a.path(), "two");
        push(a.path(), None, None, &PushOpts::default()).unwrap();
        let f = fetch(&bd, None, false).unwrap();
        assert_eq!(f["refs"][0]["new"], two.id.as_str());
        assert_eq!(refs::read_ref(&bd, "heads", "main").unwrap(), v["tip"].as_str().unwrap(), "fetch moves no take");
        let p = pull(&bd, None, None, false).unwrap();
        assert_eq!(p["action"], "fast-forward", "{p:#}");
        assert!(std::fs::read_to_string(bd.join("scenes/a.html")).unwrap().contains("two"));
        assert_eq!(pull(&bd, None, None, false).unwrap()["action"], "up-to-date");
        // both sides commit: the copy can neither push nor pull
        edit_text(&bd, "copy");
        let mine = commit(&bd, "copy work");
        edit_text(a.path(), "source");
        let theirs = commit(a.path(), "source work");
        push(a.path(), None, None, &PushOpts::default()).unwrap();
        let e = push(&bd, None, None, &PushOpts::default()).unwrap_err();
        assert_eq!(code(&e), "E_SYNC_DIVERGED", "{e:#}");
        let d = e.downcast_ref::<SyncError>().unwrap().details.clone().unwrap();
        assert_eq!(d["current"], theirs.id.as_str());
        let e = pull(&bd, None, None, false).unwrap_err();
        assert!(format!("{e:#}").starts_with("E_MERGE_CONFLICT"), "both sides changed the same element: {e:#}");
        assert_eq!(tip(&bd, "main"), mine.id, "a conflicting pull moves nothing");
        // --force overwrites the remote take, and the remote's reflog says so
        let v = push(&bd, None, None, &PushOpts { force: true, ..Default::default() }).unwrap();
        assert_eq!(v["forced"], true);
        let remote = FileRemote::open(&h.store, false).unwrap();
        assert_eq!(remote.refs().unwrap()["main"], mine.id);
        let log = std::fs::read_to_string(h.store.join("logs/refs/heads/main.jsonl")).unwrap();
        assert!(log.lines().last().unwrap().contains("push-force"), "{log}");
        assert!(log.lines().next().unwrap().contains("\"event\":\"push\""), "{log}");
    });
}

#[test]
fn two_clients_racing_one_ref_get_one_winner_and_the_loser_loses_no_revision() {
    let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
    for_both(|h| {
        let a = project();
        remote::remote_add(a.path(), "origin", &h.url).unwrap();
        commit(a.path(), "base");
        push(a.path(), None, None, &PushOpts::default()).unwrap();
        let b = tempfile::tempdir().unwrap();
        let bd = b.path().join("b");
        clone(&h.url, &bd, false).unwrap();
        edit_text(a.path(), "from a");
        let ra = commit(a.path(), "a");
        std::fs::write(bd.join("notes.txt"), "from b").unwrap();
        let rb = commit(&bd, "b");
        let hold = || TestFaults { hold_ms: Some(400), ..Default::default() };
        let pb_path = bd.clone();
        let (pa, pb) = (a.path().to_path_buf(), bd);
        let (ta, tb) = (
            std::thread::spawn(move || push_with(&pa, None, None, &PushOpts::default(), hold(), Limits::default())),
            std::thread::spawn(move || push_with(&pb, None, None, &PushOpts::default(), hold(), Limits::default())),
        );
        let (xa, xb) = (ta.join().unwrap(), tb.join().unwrap());
        let (winner, loser, wrev) = match (&xa, &xb) {
            (Ok(_), Err(e)) => (&ra, e, &ra),
            (Err(e), Ok(_)) => (&rb, e, &rb),
            other => panic!("exactly one push wins: {other:?}"),
        };
        assert_eq!(code(loser), "E_SYNC_DIVERGED", "{loser:#}");
        let d = loser.downcast_ref::<SyncError>().unwrap().details.clone().unwrap();
        assert_eq!((d["current"].as_str(), d["reason"].as_str()), (Some(winner.id.as_str()), Some("moved")));
        let remote = FileRemote::open(&h.store, false).unwrap();
        assert_eq!(remote.refs().unwrap()["main"], wrev.id);
        for r in [&ra, &rb] {
            assert!(h.store.join(format!("revs/{}.json", r.id)).is_file(), "revision {} is on the remote either way", r.id);
        }
        // the loser pulls (the two changes touch different files: one merge revision) and pushes: nothing is lost
        let lp: &Path = if xa.is_err() { a.path() } else { pb_path.as_path() };
        let p = pull(lp, None, None, false).unwrap();
        assert_eq!(p["action"], "merged", "{p:#}");
        let merged = push(lp, None, None, &PushOpts::default()).unwrap();
        assert_eq!(merged["up_to_date"], false);
        let rec = Store::open(lp).unwrap().load_record(&tip(lp, "main")).unwrap();
        assert_eq!(rec.parents.len(), 2);
        assert_eq!(remote.refs().unwrap()["main"], rec.id);
        assert!(lp.join("notes.txt").is_file() && std::fs::read_to_string(lp.join("scenes/a.html")).unwrap().contains("from a"));
    });
}

#[test]
fn a_tampered_upload_is_refused_and_nothing_is_published() {
    let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
    for_both(|h| {
        let a = project();
        remote::remote_add(a.path(), "origin", &h.url).unwrap();
        commit(a.path(), "one");
        let e = push_with(a.path(), None, None, &PushOpts::default(), TestFaults { tamper: true, ..Default::default() }, Limits::default())
            .unwrap_err();
        assert_eq!(code(&e), "E_SYNC_HASH", "{e:#}");
        assert!(FileRemote::open(&h.store, false).unwrap().refs().unwrap().is_empty());
        // the next honest push completes
        push(a.path(), None, None, &PushOpts::default()).unwrap();
    });
}

#[test]
fn an_interrupted_push_resumes_without_resending_what_arrived() {
    let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
    for_both(|h| {
        let a = project();
        remote::remote_add(a.path(), "origin", &h.url).unwrap();
        let r = commit(a.path(), "one");
        let first = push(a.path(), None, None, &PushOpts::default()).unwrap();
        // the state an interrupted push leaves: objects there, no revision record and no ref, one chunk short
        std::fs::remove_file(h.store.join(format!("revs/{}.json", r.id))).unwrap();
        std::fs::remove_file(h.store.join("refs/heads/main")).unwrap();
        let chunk = std::fs::read_dir(h.store.join("objects/chunks")).unwrap().flatten().next().unwrap().path();
        let chunk = std::fs::read_dir(chunk).unwrap().flatten().next().unwrap().path();
        std::fs::remove_file(chunk).unwrap();
        let again = push(a.path(), None, None, &PushOpts::default()).unwrap();
        assert_eq!((n(&again, "objects", "sent"), n(&again, "chunks", "sent"), n(&again, "revisions", "sent")), (0, 1, 1), "{again:#}");
        assert_eq!(n(&again, "objects", "total"), n(&first, "objects", "total"));
        assert!(n(&again, "bytes", "sent") < 5 << 20);
        assert!(crate::sync::fsck_remote(a.path(), "origin", false).unwrap()["ok"] == true);
    });
}

#[test]
fn fsck_remote_is_clean_on_a_good_remote_and_names_what_a_damaged_one_lacks() {
    let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
    for_both(|h| {
        let a = project();
        remote::remote_add(a.path(), "origin", &h.url).unwrap();
        commit(a.path(), "one");
        push(a.path(), None, None, &PushOpts::default()).unwrap();
        let v = fsck_remote(a.path(), "origin", false).unwrap();
        assert!(v["ok"] == true && v["stats"]["revisions"] == 1 && v["stats"]["chunks"].as_u64().unwrap() >= 4, "{v:#}");
        let mut chunks: Vec<PathBuf> = Vec::new();
        for sub in std::fs::read_dir(h.store.join("objects/chunks")).unwrap().flatten() {
            chunks.extend(std::fs::read_dir(sub.path()).unwrap().flatten().map(|e| e.path()));
        }
        let mut bad = std::fs::read(&chunks[0]).unwrap();
        bad[3] ^= 0xff;
        std::fs::write(&chunks[0], bad).unwrap();
        std::fs::remove_file(&chunks[1]).unwrap();
        let quick = fsck_remote(a.path(), "origin", true).unwrap();
        let deep = fsck_remote(a.path(), "origin", false).unwrap();
        let codes = |v: &Value| -> Vec<String> {
            v["findings"].as_array().unwrap().iter().map(|f| f["code"].as_str().unwrap().to_string()).collect()
        };
        assert_eq!(codes(&quick), vec!["E_FSCK_REMOTE_CHUNK_MISSING"], "{quick:#}");
        let mut c = codes(&deep);
        c.sort();
        assert_eq!(c, vec!["E_FSCK_REMOTE_CHUNK_CORRUPT", "E_FSCK_REMOTE_CHUNK_MISSING"], "{deep:#}");
        assert_eq!(deep["ok"], false);
        // a path or URL works without a configured name
        assert_eq!(fsck_remote(a.path(), &h.url, true).unwrap()["ok"], false);
    });
}

#[test]
fn a_lazy_clone_leaves_large_files_out_and_fetches_them_when_they_are_read() {
    let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
    for_both(|h| {
        let a = project();
        remote::remote_add(a.path(), "origin", &h.url).unwrap();
        let one = commit(a.path(), "one");
        push(a.path(), None, None, &PushOpts::default()).unwrap();
        let big = one.files["assets/big.bin"].clone();
        let b = tempfile::tempdir().unwrap();
        let bd = b.path().join("lazy");
        let v = clone(&h.url, &bd, true).unwrap();
        assert_eq!(v["lazy_files"], 1, "{v:#}");
        assert!(!bd.join("assets/big.bin").exists() && bd.join("scenes/a.html").is_file());
        let st = Store::open(&bd).unwrap();
        assert!(!st.cache().blobs().has(&big).unwrap(), "the media is not in the store");
        assert_eq!(st.status().unwrap()["dirty"], false, "a file that is not downloaded is not a deletion");
        let fsck = crate::fsck::fsck(&bd, false).unwrap();
        assert!(fsck["ok"] == true && fsck["findings"].to_string().contains("I_FSCK_BLOB_LAZY"), "{fsck:#}");
        // a commit that does not touch the media keeps it in the tree
        edit_text(&bd, "lazy edit");
        let two = commit(&bd, "text only");
        assert_eq!(two.files["assets/big.bin"], big);
        push(&bd, None, None, &PushOpts::default()).unwrap();
        // reading downloads: an export of a revision needs the file
        let out = b.path().join("out");
        std::fs::create_dir_all(&out).unwrap();
        Store::open(&bd).unwrap().export_revision(&two.id, &out).unwrap();
        assert_eq!(std::fs::read(out.join("assets/big.bin")).unwrap(), noise(9 << 20, 7));
        assert!(Store::open(&bd).unwrap().cache().blobs().has(&big).unwrap(), "now it is in the store");
        // and hydrate puts the files in the working tree
        assert_eq!(hydrate(&bd).unwrap(), 1);
        assert_eq!(std::fs::read(bd.join("assets/big.bin")).unwrap(), noise(9 << 20, 7));
        assert!(lazy_files(&bd).is_empty() && lazy_marker(&bd).as_deref() == Some("origin"));
        assert_eq!(Store::open(&bd).unwrap().status().unwrap()["dirty"], false);
        assert_eq!(hydrate(&bd).unwrap(), 0);
    });
}

#[test]
fn a_pull_into_a_lazy_clone_stays_lazy() {
    let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
    for_both(|h| {
        let a = project();
        remote::remote_add(a.path(), "origin", &h.url).unwrap();
        commit(a.path(), "one");
        push(a.path(), None, None, &PushOpts::default()).unwrap();
        let b = tempfile::tempdir().unwrap();
        let bd = b.path().join("lazy");
        clone(&h.url, &bd, true).unwrap();
        std::fs::write(a.path().join("assets/big.bin"), noise(9 << 20, 8)).unwrap();
        let newer = commit(a.path(), "new media");
        push(a.path(), None, None, &PushOpts::default()).unwrap();
        let p = pull(&bd, None, None, false).unwrap();
        assert_eq!(p["action"], "fast-forward", "{p:#}");
        assert!(!bd.join("assets/big.bin").exists());
        assert_eq!(lazy_files(&bd)["assets/big.bin"], newer.files["assets/big.bin"]);
        assert_eq!(Store::open(&bd).unwrap().status().unwrap()["dirty"], false);
        assert_eq!(hydrate(&bd).unwrap(), 1);
        assert_eq!(std::fs::read(bd.join("assets/big.bin")).unwrap(), noise(9 << 20, 8));
    });
}

#[test]
fn a_remote_that_wants_a_token_refuses_without_it() {
    let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
    let h = hub(true, Some("s3cret"));
    let anon = remote::HttpRemote::with_token(&h.url, None).unwrap();
    let e = anon.refs().unwrap_err();
    assert_eq!(code(&e), "E_REMOTE_AUTH", "{e:#}");
    let wrong = remote::HttpRemote::with_token(&h.url, Some("nope".into())).unwrap();
    assert_eq!(code(&wrong.refs().unwrap_err()), "E_REMOTE_AUTH");
    let ok = remote::HttpRemote::with_token(&h.url, Some("s3cret".into())).unwrap();
    assert!(ok.refs().unwrap().is_empty());
    assert!(!format!("{e:#}").contains("s3cret"));
    // a server nobody listens on
    let gone = remote::HttpRemote::with_token("http://127.0.0.1:1", None).unwrap();
    assert_eq!(code(&gone.refs().unwrap_err()), "E_REMOTE_UNREACHABLE");
}

#[test]
fn the_server_enforces_the_rules_for_clients_that_do_not() {
    let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
    let h = hub(true, None);
    let c = remote::HttpRemote::with_token(&h.url, None).unwrap();
    let id = blake3::hash(b"data").to_hex().to_string();
    assert_eq!(code(&c.put(Kind::Blob, &id, b"other data").unwrap_err()), "E_SYNC_HASH");
    assert_eq!(code(&c.put(Kind::Chunk, &id, b"other data").unwrap_err()), "E_SYNC_HASH");
    assert!(c.put(Kind::Blob, &id, b"data").unwrap());
    assert_eq!(c.get(Kind::Blob, &id).unwrap(), b"data");
    assert_eq!(code(&c.get(Kind::Blob, blake3::hash(b"x").to_hex().as_ref()).unwrap_err()), "E_SYNC_MISSING");
    assert_eq!(code(&c.cas_ref("main", None, "0123456789abcdef", false, "t").unwrap_err()), "E_SYNC_MISSING");
    assert_eq!(code(&c.put(Kind::Blob, "ZZ", b"x").unwrap_err()), "E_SYNC_PROTOCOL");
}
