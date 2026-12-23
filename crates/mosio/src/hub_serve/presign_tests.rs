//! Presigned uploads and downloads (`hub_presign.rs`) end to end: a Hub with a fake S3-compatible storage that checks
//! every signature, the client's `put_blob_presigned`, its `get_blob_stream` across a redirect, and render videos.

use super::*;
use crate::hub_presign::S3;
use crate::remote::{HttpRemote, Kind, Remote};
use std::collections::BTreeMap;
use std::io::BufRead;

/// What the fake storage holds and saw.
#[derive(Default)]
struct Bucket {
    objects: BTreeMap<String, Vec<u8>>,
    /// upload id -> part number -> bytes
    parts: BTreeMap<String, BTreeMap<u64, Vec<u8>>>,
    bad_signatures: Vec<String>,
    puts: usize,
    gets: usize,
    /// requests that carried an Authorization header (a bearer must never reach the storage)
    authorized: usize,
}

type Shared = Arc<Mutex<Bucket>>;

/// A storage on 127.0.0.1 that serves path-style presigned PUT (whole, a part or a copy), POST `?uploads` and
/// `?uploadId`, GET (with `Range: bytes=N-`) and DELETE, refusing any request whose signature is not the key's (403).
fn fake_storage(part_size: u64) -> (S3, Shared) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", l.local_addr().unwrap());
    let s3 = S3::new(&endpoint, "bkt", "auto", "AKID", "sekret", "hub/").unwrap().with_part_size(part_size);
    let bucket: Shared = Arc::default();
    let (check, b) = (s3.clone(), bucket.clone());
    std::thread::spawn(move || {
        for conn in l.incoming() {
            let Ok(c) = conn else { return };
            let (check, b) = (check.clone(), b.clone());
            std::thread::spawn(move || serve_storage(c, &check, &b));
        }
    });
    (s3, bucket)
}

fn serve_storage(c: TcpStream, check: &S3, b: &Shared) {
    let mut out = c.try_clone().unwrap();
    let mut r = BufReader::new(c);
    let mut line = String::new();
    r.read_line(&mut line).unwrap();
    let mut it = line.split_whitespace();
    let (method, target) = (it.next().unwrap().to_string(), it.next().unwrap().to_string());
    let mut headers = BTreeMap::new();
    loop {
        let mut h = String::new();
        r.read_line(&mut h).unwrap();
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            headers.insert(k.to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let len: u64 = headers.get("content-length").map_or(0, |v| v.parse().unwrap());
    let mut body = vec![0u8; len as usize];
    std::io::Read::read_exact(&mut r, &mut body).unwrap();
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let reply = |out: &mut TcpStream, status: &str, extra: &str, body: &[u8]| {
        let head = format!("HTTP/1.1 {status}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n", body.len());
        out.write_all(head.as_bytes()).unwrap();
        out.write_all(body).unwrap();
    };
    if headers.contains_key("authorization") {
        b.lock().unwrap().authorized += 1;
    }
    if !check.verify(&method, path, query, &headers) {
        b.lock().unwrap().bad_signatures.push(format!("{method} {target}"));
        return reply(&mut out, "403 Forbidden", "", b"<Error><Code>SignatureDoesNotMatch</Code></Error>");
    }
    let q = |k: &str| query.split('&').find_map(|kv| kv.split_once('=').filter(|(a, _)| *a == k).map(|(_, v)| v.to_string()));
    let key = path.strip_prefix("/bkt/").unwrap().to_string();
    let mut st = b.lock().unwrap();
    match (method.as_str(), q("uploadId"), q("partNumber")) {
        ("PUT", Some(u), Some(n)) => {
            let n: u64 = n.parse().unwrap();
            st.parts.entry(u).or_default().insert(n, body);
            st.puts += 1;
            reply(&mut out, "200 OK", &format!("ETag: \"p{n}\"\r\n"), b"");
        }
        ("PUT", None, None) if headers.contains_key("x-amz-copy-source") => {
            let from = headers["x-amz-copy-source"].strip_prefix("/bkt/").unwrap().to_string();
            match st.objects.get(&from).cloned() {
                Some(o) => {
                    st.objects.insert(key, o);
                    reply(&mut out, "200 OK", "", b"<CopyObjectResult/>")
                }
                None => reply(&mut out, "404 Not Found", "", b"<Error><Code>NoSuchKey</Code></Error>"),
            }
        }
        ("PUT", None, None) => {
            st.objects.insert(key, body);
            st.puts += 1;
            reply(&mut out, "200 OK", "ETag: \"whole\"\r\n", b"");
        }
        ("POST", None, None) if q("uploads").is_some() => {
            reply(&mut out, "200 OK", "", b"<InitiateMultipartUploadResult><UploadId>up1</UploadId></InitiateMultipartUploadResult>")
        }
        ("POST", Some(u), None) => {
            let xml = String::from_utf8(body).unwrap();
            let parts = st.parts.remove(&u).unwrap_or_default();
            let mut whole = Vec::new();
            for (n, bytes) in &parts {
                assert!(xml.contains(&format!("<PartNumber>{n}</PartNumber><ETag>\"p{n}\"</ETag>")), "{xml}");
                whole.extend_from_slice(bytes);
            }
            st.objects.insert(key, whole);
            reply(&mut out, "200 OK", "", b"<CompleteMultipartUploadResult/>")
        }
        ("GET", None, None) => {
            st.gets += 1;
            let from = headers.get("range").and_then(|r| r.strip_prefix("bytes=")?.strip_suffix('-')?.parse::<usize>().ok());
            match (st.objects.get(&key), from) {
                (Some(o), Some(n)) => {
                    let range = format!("Content-Range: bytes {n}-{}/{}\r\n", o.len() - 1, o.len());
                    reply(&mut out, "206 Partial Content", &range, &o[n..])
                }
                (Some(o), None) => reply(&mut out, "200 OK", "", &o.clone()),
                (None, _) => reply(&mut out, "404 Not Found", "", b"<Error><Code>NoSuchKey</Code></Error>"),
            }
        }
        ("DELETE", None, None) => {
            st.objects.remove(&key);
            reply(&mut out, "204 No Content", "", b"")
        }
        _ => reply(&mut out, "400 Bad Request", "", b""),
    }
}

struct Hub2 {
    url: String,
    root: tempfile::TempDir,
    stop: Arc<AtomicBool>,
    th: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Hub2 {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.th.take() {
            let _ = t.join();
        }
    }
}

fn start_hub(s3: Option<S3>) -> Hub2 {
    start_hub_with(s3, |_| {})
}

/// [`start_hub`], after `setup` wrote into its root.
fn start_hub_with(s3: Option<S3>, setup: impl FnOnce(&std::path::Path)) -> Hub2 {
    let root = tempfile::tempdir().unwrap();
    setup(root.path());
    std::fs::write(root.path().join("access.json"), json!({ "tokens": [] }).to_string()).unwrap();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let stop = Arc::new(AtomicBool::new(false));
    let (r, s2) = (root.path().to_path_buf(), stop.clone());
    let th = std::thread::spawn(move || serve_full(l, &r, s2, None, s3).unwrap());
    Hub2 { url, root, stop, th: Some(th) }
}

fn token(h: &Hub2, user: &str, grant: &str) -> String {
    new_token(h.root.path(), user, &[grant.to_string()]).unwrap()["token"].as_str().unwrap().to_string()
}

fn sync_code(e: &anyhow::Error) -> String {
    e.downcast_ref::<crate::remote::SyncError>().map(|s| s.code.clone()).unwrap_or_else(|| format!("{e:#}"))
}

#[test]
fn a_hub_with_storage_takes_files_through_presigned_urls_and_stores_only_what_hashes_to_the_id() {
    let (s3, bucket) = fake_storage(1000);
    let hub = start_hub(Some(s3));
    let tok = token(&hub, "ana", "acme/*=write");
    let rem = HttpRemote::with_token(&format!("{}/sync/acme/promo", hub.url), Some(tok.clone())).unwrap();
    assert!(!rem.presigns(), "unknown until the limits are read");
    rem.server_limits().unwrap();
    assert!(rem.presigns());

    // one PUT (at most a part), then a file in three parts
    for size in [700usize, 2500] {
        let data: Vec<u8> = (0..size as u32).map(|i| (i.wrapping_mul(2654435761) >> 9) as u8).collect();
        let id = blake3::hash(&data).to_hex().to_string();
        assert_eq!(rem.missing(Kind::Blob, std::slice::from_ref(&id)).unwrap(), vec![id.clone()]);
        assert_eq!(rem.put_blob_presigned(&id, data.len() as u64, &mut &data[..]).unwrap(), data.len() as u64);
        assert!(rem.missing(Kind::Blob, std::slice::from_ref(&id)).unwrap().is_empty(), "stored once checked");
        assert_eq!(rem.get(Kind::Blob, &id).unwrap(), data);
        // again: the Hub has it, nothing is sent
        let before = bucket.lock().unwrap().puts;
        rem.put_blob_presigned(&id, data.len() as u64, &mut &data[..]).unwrap();
        assert_eq!(bucket.lock().unwrap().puts, before);
    }
    {
        let b = bucket.lock().unwrap();
        assert!(b.bad_signatures.is_empty(), "{:?}", b.bad_signatures);
        assert_eq!(b.puts, 1 + 3);
        assert!(
            b.objects.is_empty(),
            "small files keep no copy, the incoming ones are deleted: {:?}",
            b.objects.keys().collect::<Vec<_>>()
        );
    }

    // bytes that are not the id's: the check fails, the Hub keeps nothing
    let other = blake3::hash(b"something else").to_hex().to_string();
    let e = rem.put_blob_presigned(&other, 1200, &mut &[7u8; 1200][..]).unwrap_err();
    assert_eq!(sync_code(&e), "E_SYNC_HASH", "{e:#}");
    assert_eq!(rem.missing(Kind::Blob, std::slice::from_ref(&other)).unwrap(), vec![other.clone()]);

    // a job is only visible to its own project
    let jobs: Vec<_> = std::fs::read_dir(hub.root.path().join("jobs")).unwrap().map(|e| e.unwrap().file_name()).collect();
    let job = jobs[0].to_str().unwrap().trim_end_matches(".json").to_string();
    let other_proj = HttpRemote::with_token(&format!("{}/sync/acme/other", hub.url), Some(tok.clone())).unwrap();
    let (status, _) = super::tests::get_json(&format!("{}/sync/acme/other/v1/jobs/{job}", hub.url), Some(&tok));
    assert_eq!(status, 404);
    let (status, v) = super::tests::get_json(&format!("{}/sync/acme/promo/v1/jobs/{job}", hub.url), Some(&tok));
    assert_eq!(status, 200, "{v}");
    drop(other_proj);

    // the streamed upload keeps working next to it (clients that do not know the feature)
    let data = vec![42u8; 3000];
    let id = blake3::hash(&data).to_hex().to_string();
    assert_eq!(rem.put_blob_stream(&id, 3000, 0, &mut &data[..]).unwrap(), 3000);
}

#[test]
fn a_hub_without_storage_lists_no_feature_and_refuses_the_routes() {
    let hub = start_hub(None);
    let tok = token(&hub, "ana", "acme/*=write");
    let rem = HttpRemote::with_token(&format!("{}/sync/acme/promo", hub.url), Some(tok)).unwrap();
    rem.server_limits().unwrap();
    assert!(!rem.presigns());
    let id = blake3::hash(b"x").to_hex().to_string();
    let e = rem.put_blob_presigned(&id, 1, &mut &b"x"[..]).unwrap_err();
    assert_eq!(sync_code(&e), "E_SYNC_PROTOCOL", "{e:#}");
}

/// The 8 MiB a Hub streams from by default (`stream_min`): a file this big is a download the Hub may redirect.
const BIG: usize = 9 << 20;

#[test]
fn a_big_file_uploaded_through_storage_is_downloaded_from_it_with_its_range_and_without_the_bearer() {
    let (s3, bucket) = fake_storage(4 << 20);
    let hub = start_hub(Some(s3));
    let tok = token(&hub, "ana", "acme/*=write");
    let rem = HttpRemote::with_token(&format!("{}/sync/acme/promo", hub.url), Some(tok.clone())).unwrap();
    rem.server_limits().unwrap();
    let data: Vec<u8> = (0..BIG as u32).map(|i| (i.wrapping_mul(2654435761) >> 11) as u8).collect();
    let id = blake3::hash(&data).to_hex().to_string();
    assert_eq!(rem.put_blob_presigned(&id, BIG as u64, &mut &data[..]).unwrap(), BIG as u64);
    let kept = format!("hub/objects/acme/promo/{id}");
    assert_eq!(bucket.lock().unwrap().objects.keys().collect::<Vec<_>>(), [&kept], "the checked copy is kept, the incoming one goes");

    // the Hub answers 302 to a presigned GET that no cache keeps
    let agent: ureq::Agent = ureq::Agent::config_builder().max_redirects(0).http_status_as_error(false).build().into();
    let resp = agent
        .get(&format!("{}/sync/acme/promo/v1/objects/blob/{id}", hub.url))
        .header("Authorization", format!("Bearer {tok}"))
        .call()
        .unwrap();
    assert_eq!(resp.status().as_u16(), 302);
    let header = |n: &str| resp.headers().get(n).unwrap().to_str().unwrap().to_string();
    assert!(
        header("location").contains(&format!("/bkt/{kept}?")) && header("location").contains("X-Amz-Signature="),
        "{}",
        header("location")
    );
    assert_eq!(header("cache-control"), "no-store");

    // the client follows it, whole and from an offset, and the storage never sees the bearer
    let gets = bucket.lock().unwrap().gets;
    let mut whole = Vec::new();
    let s = rem.get_blob_stream(&id, 0).unwrap();
    assert_eq!((s.start, s.total), (0, BIG as u64));
    s.reader.take(u64::MAX).read_to_end(&mut whole).unwrap();
    assert!(whole == data);
    let mut tail = Vec::new();
    let s = rem.get_blob_stream(&id, 5_000_000).unwrap();
    assert_eq!((s.start, s.total), (5_000_000, BIG as u64));
    s.reader.take(u64::MAX).read_to_end(&mut tail).unwrap();
    assert!(tail[..] == data[5_000_000..]);
    {
        let b = bucket.lock().unwrap();
        assert_eq!((b.gets - gets, b.authorized), (2, 0));
        assert!(b.bad_signatures.is_empty(), "{:?}", b.bad_signatures);
    }

    // a big file that came the streamed way has no copy: the Hub streams it as before
    let other: Vec<u8> = data.iter().map(|b| b ^ 0x5a).collect();
    let oid = blake3::hash(&other).to_hex().to_string();
    rem.put_blob_stream(&oid, BIG as u64, 0, &mut &other[..]).unwrap();
    let resp = agent
        .get(&format!("{}/sync/acme/promo/v1/objects/blob/{oid}", hub.url))
        .header("Authorization", format!("Bearer {tok}"))
        .call()
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    // and another project's reader gets no redirect to this one's copy
    let tok2 = token(&hub, "bo", "beta/*=write");
    let resp = agent
        .get(&format!("{}/sync/acme/promo/v1/objects/blob/{id}", hub.url))
        .header("Authorization", format!("Bearer {tok2}"))
        .call()
        .unwrap();
    assert_ne!(resp.status().as_u16(), 302);
}

#[test]
fn a_render_video_in_storage_is_served_from_it_and_the_review_page_allows_its_origin() {
    let (s3, bucket) = fake_storage(1 << 20);
    let (stored, plain) = ("00000000000000b1", "00000000000000b2");
    let share = |n: u8| format!("{n:032}");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let hub = start_hub_with(Some(s3.clone()), |root| {
        for (i, (id, flag)) in [(stored, true), (plain, false)].into_iter().enumerate() {
            let d = root.join("renders").join(id);
            std::fs::create_dir_all(&d).unwrap();
            let job = json!({ "id": id, "owner": "acme", "project": "promo", "revision": "0123456789abcdef", "priority": "preview",
                "state": "done", "requested_by": "ana", "created_at": now, "finished_at": now, "share": share(i as u8 + 1), "stored": flag });
            std::fs::write(d.join("job.json"), job.to_string()).unwrap();
            std::fs::write(d.join("video.mp4"), b"local mp4").unwrap();
        }
    });
    // what the worker does at a job's end
    s3.put_file(&s3.video_key(stored), &hub.root.path().join("renders").join(stored).join("video.mp4")).unwrap();
    assert!(bucket.lock().unwrap().objects.contains_key(&format!("hub/renders/{stored}/video.mp4")));

    let agent: ureq::Agent = ureq::Agent::config_builder().max_redirects(0).http_status_as_error(false).build().into();
    let resp = agent.get(&format!("{}/v/{}.mp4", hub.url, share(1))).call().unwrap();
    assert_eq!(resp.status().as_u16(), 302);
    assert_eq!(resp.headers().get("cache-control").unwrap(), "no-store");
    let follow: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
    let body = follow.get(&format!("{}/v/{}.mp4", hub.url, share(1))).call().unwrap().into_body().read_to_vec().unwrap();
    assert_eq!(body, b"local mp4");
    let tok = token(&hub, "ana", "acme/*=read");
    let api = |id: &str, t: &str| {
        agent
            .get(&format!("{}/api/v1/renders/{id}/video", hub.url))
            .header("Authorization", format!("Bearer {t}"))
            .call()
            .unwrap()
            .status()
            .as_u16()
    };
    assert_eq!(api(stored, &tok), 302);
    assert_eq!(api(plain, &tok), 200, "not in storage: streamed");
    assert_eq!(agent.get(&format!("{}/v/{}.mp4", hub.url, share(2))).call().unwrap().status().as_u16(), 200);
    let other = token(&hub, "bo", "beta/*=read");
    assert_eq!(api(stored, &other), 404, "no redirect for a caller who cannot read the project");

    let page = agent.get(&format!("{}/review/{}", hub.url, share(1))).call().unwrap();
    let csp = page.headers().get("content-security-policy").unwrap().to_str().unwrap().to_string();
    assert!(csp.contains(&format!("media-src 'self' {};", s3.origin())), "{csp}");
    assert_eq!(bucket.lock().unwrap().authorized, 0);
}
