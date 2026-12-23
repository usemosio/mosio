use super::*;

/// A server that answers each connection with the next canned HTTP response, then closes it.
fn canned(answers: Vec<String>) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for a in answers {
            let Ok((mut s, _)) = l.accept() else { return };
            let mut buf = [0u8; 8192];
            let _ = std::io::Read::read(&mut s, &mut buf);
            let _ = std::io::Write::write_all(&mut s, a.as_bytes());
        }
    });
    url
}

fn http(status: &str, headers: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\n{headers}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn sync_code(e: &anyhow::Error) -> String {
    e.downcast_ref::<SyncError>().map(|s| s.code.clone()).unwrap_or_else(|| format!("{e:#}"))
}

#[test]
fn a_429_is_retried_after_its_retry_after_and_then_succeeds() {
    let url = canned(vec![
        http("429 Too Many Requests", "Retry-After: 0\r\n", r#"{"ok":false,"code":"E_HUB_RATE","error":"E_HUB_RATE: slow down"}"#),
        http("503 Service Unavailable", "Retry-After: 0\r\n", ""),
        http("200 OK", "", r#"{"ok":true,"refs":{"main":"abc"},"tags":{}}"#),
    ]);
    let r = HttpRemote::with_token(&url, None).unwrap();
    assert_eq!(r.refs().unwrap().get("main").map(String::as_str), Some("abc"));
}

#[test]
fn a_403_with_a_code_keeps_it_and_without_one_is_the_credentials() {
    let url = canned(vec![
        http("403 Forbidden", "", r#"{"ok":false,"code":"E_HUB_FORBIDDEN","error":"E_HUB_FORBIDDEN: this token can only read"}"#),
        http("403 Forbidden", "", ""),
        http(
            "402 Payment Required",
            "",
            r#"{"ok":false,"code":"E_HUB_QUOTA","error":"E_HUB_QUOTA: storage full","details":{"used":5,"limit":5}}"#,
        ),
    ]);
    let r = HttpRemote::with_token(&url, Some("t".into())).unwrap();
    assert_eq!(sync_code(&r.refs().unwrap_err()), "E_HUB_FORBIDDEN");
    assert_eq!(sync_code(&r.refs().unwrap_err()), "E_REMOTE_AUTH");
    let e = r.refs().unwrap_err();
    assert_eq!(sync_code(&e), "E_HUB_QUOTA");
    assert!(e.downcast_ref::<SyncError>().unwrap().details.is_some(), "the quota details reach the caller");
}

#[test]
fn limits_come_from_the_server_and_a_404_means_the_defaults() {
    let url = canned(vec![
        http("200 OK", "", r#"{"ok":true,"protocol":1,"max_blob":4194304,"stream_min":1048576}"#),
        http("404 Not Found", "", r#"{"ok":false,"code":"E_SYNC_PROTOCOL","error":"no such path"}"#),
    ]);
    let r = HttpRemote::with_token(&url, None).unwrap();
    let l = r.server_limits().unwrap().unwrap();
    assert_eq!((l.max_blob, l.stream_min), (4 << 20, 1 << 20));
    assert!(r.server_limits().unwrap().is_none());
}

#[test]
fn a_busy_server_is_asked_again_after_its_retry_after() {
    assert_eq!(retry_after(Some("3"), 0), Duration::from_secs(3));
    assert_eq!(retry_after(Some(" 7 "), 4), Duration::from_secs(7));
    assert_eq!(retry_after(Some("86400"), 0), RETRY_MAX_WAIT, "a long Retry-After is capped");
    assert_eq!(retry_after(None, 0), Duration::from_secs(1));
    assert_eq!(retry_after(None, 3), Duration::from_secs(8));
    assert_eq!(retry_after(Some("Wed, 21 Oct 2026 07:28:00 GMT"), 1), Duration::from_secs(2), "an HTTP date backs off");
}

#[test]
fn urls_parse_into_paths_and_http_targets() {
    assert_eq!(parse_url("/srv/store").unwrap(), Target::File("/srv/store".into()));
    assert_eq!(parse_url("rel/store").unwrap(), Target::File("rel/store".into()));
    assert_eq!(parse_url("file:///srv/store").unwrap(), Target::File("/srv/store".into()));
    assert_eq!(parse_url("http://127.0.0.1:8080/").unwrap(), Target::Http("http://127.0.0.1:8080".into()));
    assert_eq!(parse_url("https://hub.example/v1/projects/a").unwrap(), Target::Http("https://hub.example/v1/projects/a".into()));
    for bad in ["", "file://relative", "ftp://x/y", "https://user:pw@host/x", "http://", "http://h/x?y=1", "ssh://git@h/x"] {
        let e = parse_url(bad).unwrap_err().to_string();
        assert!(e.starts_with("E_REMOTE_URL"), "{bad}: {e}");
    }
}

#[test]
fn remote_names_and_config_round_trip() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join(".mosio")).unwrap();
    assert!(remote_add(d.path(), "Bad Name", "/x").unwrap_err().to_string().starts_with("E_REMOTE_NAME"));
    assert!(remote_add(d.path(), "origin", "ftp://x").unwrap_err().to_string().starts_with("E_REMOTE_URL"));
    remote_add(d.path(), "origin", "http://127.0.0.1:1/").unwrap();
    assert!(remote_add(d.path(), "origin", "/y").unwrap_err().to_string().starts_with("E_REMOTE_EXISTS"));
    // an absolute path on this platform (on Windows `/mnt/...` has no drive and is completed with the current one)
    let nas = if cfg!(windows) { r"C:\mnt\nas\store" } else { "/mnt/nas/store" };
    remote_add(d.path(), "nas", nas).unwrap();
    assert_eq!(resolve(d.path(), None).unwrap().0, "origin");
    assert_eq!(resolve(d.path(), Some("nas")).unwrap().1, nas);
    assert!(resolve(d.path(), Some("zz")).unwrap_err().to_string().starts_with("E_REMOTE_UNKNOWN"));
    let l = remote_list(d.path()).unwrap();
    assert_eq!(l["remotes"].as_array().unwrap().len(), 2);
    remote_rm(d.path(), "origin").unwrap();
    assert_eq!(resolve(d.path(), None).unwrap().0, "nas", "the only remote is the default");
    assert!(remote_rm(d.path(), "origin").unwrap_err().to_string().starts_with("E_REMOTE_UNKNOWN"));
}

#[test]
fn cloud_credentials_are_sent_only_to_the_hub_origin_selected_at_login() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("credentials.json");
    std::fs::write(
        &file,
        json!({
            "cloud.example": {
                "issuer": "https://cloud.example/api/auth",
                "hub_origin": "https://hub.example",
                "access_token": "fixture-cloud-token",
            },
            "old-hub.example": "fixture-hub-token"
        })
        .to_string(),
    )
    .unwrap();
    crate::platform::set_mode(&file, 0o600);
    assert_eq!(token_from_file(&file, "https://hub.example/sync/cloud-owner/video").unwrap().as_deref(), Some("fixture-cloud-token"));
    assert_eq!(token_from_file(&file, "http://hub.example/sync/cloud-owner/video").unwrap(), None);
    assert_eq!(token_from_file(&file, "https://hub.example.other/sync/cloud-owner/video").unwrap(), None);
    assert_eq!(token_from_file(&file, "https://old-hub.example/sync/acme/video").unwrap().as_deref(), Some("fixture-hub-token"));
}

#[cfg(unix)] // Unix mode bits
#[test]
fn the_credentials_file_must_be_private_and_is_keyed_by_host() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("credentials.json");
    assert_eq!(token_from_file(&f, "http://h:1").unwrap(), None, "no file, no token");
    std::fs::write(&f, r#"{"hub.example": "tok-a", "127.0.0.1:8080": "tok-b"}"#).unwrap();
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
    let e = token_from_file(&f, "https://hub.example/x").unwrap_err().to_string();
    assert!(e.starts_with("E_REMOTE_AUTH") && !e.contains("tok-a"), "{e}");
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(token_from_file(&f, "https://hub.example/x/y").unwrap().as_deref(), Some("tok-a"));
    assert_eq!(token_from_file(&f, "http://127.0.0.1:8080").unwrap().as_deref(), Some("tok-b"));
    assert_eq!(token_from_file(&f, "http://other").unwrap(), None);
    // an entry written by `mosio login` is an object; a fresh access token is used as it is
    let far = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() + 3600;
    std::fs::write(&f, format!(r#"{{"auth.example": {{"access_token": "tok-c", "expires_at": {far}}}}}"#)).unwrap();
    assert_eq!(token_from_file(&f, "https://auth.example/x").unwrap().as_deref(), Some("tok-c"));
}

#[test]
fn a_directory_that_is_not_a_store_is_not_taken_over() {
    let d = tempfile::tempdir().unwrap();
    assert!(FileRemote::open(&d.path().join("missing"), false).err().unwrap().to_string().starts_with("E_REMOTE_UNREACHABLE"));
    std::fs::write(d.path().join("precious.txt"), "x").unwrap();
    let e = FileRemote::open(d.path(), true).err().unwrap().to_string();
    assert!(e.starts_with("E_REMOTE_STORE"), "{e}");
    let fresh = d.path().join("fresh");
    FileRemote::open(&fresh, true).unwrap();
    assert!(fresh.join(MARKER).is_file());
    FileRemote::open(&fresh, false).unwrap();
}

#[test]
fn the_bare_store_rehashes_and_enforces_ref_rules() {
    let d = tempfile::tempdir().unwrap();
    let r = FileRemote::open(&d.path().join("s"), true).unwrap();
    let bytes = b"hello remote".to_vec();
    let id = blake3::hash(&bytes).to_hex().to_string();
    assert_eq!(r.missing(Kind::Blob, std::slice::from_ref(&id)).unwrap(), vec![id.clone()]);
    let e = r.put(Kind::Blob, &id, b"tampered").unwrap_err().to_string();
    assert!(e.starts_with("E_SYNC_HASH"), "{e}");
    assert!(r.put(Kind::Blob, &id, &bytes).unwrap());
    assert!(!r.put(Kind::Blob, &id, &bytes).unwrap(), "idempotent");
    assert_eq!(r.get(Kind::Blob, &id).unwrap(), bytes);
    let e = r.put(Kind::Chunk, &id, b"tampered").unwrap_err().to_string();
    assert!(e.starts_with("E_SYNC_HASH"), "{e}");
    // a revision that is not what its id says, and one that points at nothing
    let e = r.put(Kind::Rev, "0123456789abcdef", b"{}").unwrap_err().to_string();
    assert!(e.starts_with("E_SYNC_PROTOCOL"), "{e}");
    let e = r.cas_ref("main", None, "0123456789abcdef", false, "t").unwrap_err().to_string();
    assert!(e.starts_with("E_SYNC_MISSING"), "{e}");
    let e = r.put(Kind::Blob, "ZZ", b"x").unwrap_err().to_string();
    assert!(e.starts_with("E_SYNC_PROTOCOL"), "{e}");
}

#[test]
fn a_streamed_upload_resumes_in_two_parts_and_a_wrong_one_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let r = FileRemote::open(&d.path().join("s"), true).unwrap();
    let data: Vec<u8> = (0..300_000u32).map(|i| (i.wrapping_mul(2654435761) >> 11) as u8).collect();
    let id = blake3::hash(&data).to_hex().to_string();
    let total = data.len() as u64;
    // the first request ends early (a dropped connection): the server keeps what came
    assert_eq!(r.put_blob_stream(&id, total, 0, &mut &data[..100_000]).unwrap(), 100_000);
    assert_eq!(r.upload_offset(&id).unwrap(), 100_000);
    let e = r.put_blob_stream(&id, total, 5, &mut &data[5..]).unwrap_err();
    assert_eq!(sync_code(&e), "E_SYNC_OFFSET");
    assert_eq!(r.put_blob_stream(&id, total, 100_000, &mut &data[100_000..]).unwrap(), total);
    assert_eq!(r.get(Kind::Blob, &id).unwrap(), data);
    assert_eq!(r.upload_offset(&id).unwrap(), 0);
    // bytes that are not the id's: refused, and nothing is left to resume
    let other = blake3::hash(b"other").to_hex().to_string();
    assert_eq!(r.put_blob_stream(&other, 10, 0, &mut &b"0123"[..]).unwrap(), 4);
    let e = r.put_blob_stream(&other, 10, 4, &mut &b"456789"[..]).unwrap_err();
    assert_eq!(sync_code(&e), "E_SYNC_HASH");
    assert_eq!(r.upload_offset(&other).unwrap(), 0);
    assert!(r.missing(Kind::Blob, std::slice::from_ref(&other)).unwrap().contains(&other));
}

/// `MOSIO_REMOTE_TOKEN` goes only to hosts the user chose: `.mosio/remotes.json` travels with a project, so a
/// downloaded project could otherwise name any host and receive the token on the next push or pull.
#[test]
fn the_environment_token_goes_only_to_a_host_the_user_chose() {
    assert_eq!(host_of("https://Hub.Example:8443/sync/a/b"), "hub.example:8443");
    for local in ["127.0.0.1:7878", "localhost:1", "localhost", "[::1]:9", "127.9.0.1"] {
        assert!(is_loopback_host(local), "{local}");
        assert!(token_may_go(local, None, None), "{local}");
    }
    for far in ["attacker.example", "127.0.0.1.attacker.example:80", "10.0.0.1:7878", "[::2]:9", ""] {
        assert!(!is_loopback_host(far), "{far}");
        assert!(!token_may_go(far, None, None), "{far}");
    }
    // named in MOSIO_REMOTE_TOKEN_HOST, for scripts and CI
    assert!(token_may_go("nas.lan:7878", Some("hub.example, NAS.lan:7878"), None));
    assert!(!token_may_go("nas.lan:7879", Some("nas.lan:7878"), None), "the port is part of the host");
    // recorded when the user typed the URL (remote add, clone) or said yes in a terminal
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("mosio/remote-token-hosts.json");
    assert!(!token_may_go("nas.lan:7878", None, Some(&file)));
    add_chosen_host(&file, "NAS.lan:7878").unwrap();
    add_chosen_host(&file, "nas.lan:7878").unwrap();
    assert!(token_may_go("nas.lan:7878", None, Some(&file)));
    assert!(!token_may_go("attacker.example", None, Some(&file)));
    let v: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(v["hosts"], json!(["nas.lan:7878"]));
}

#[test]
fn a_refusal_says_when_the_environment_token_was_held_back() {
    let url = canned(vec![http("401 Unauthorized", "", "{}")]);
    let r = HttpRemote::with_token(&url, None).unwrap().token_held_back(true);
    let e = r.refs().unwrap_err().to_string();
    assert!(e.starts_with("E_REMOTE_AUTH") && e.contains("MOSIO_REMOTE_TOKEN was not sent") && e.contains(TOKEN_HOSTS_ENV), "{e}");
}

/// A server that answers one request with `answer` and hands back the request's head (lowercase header names).
fn recording(answer: String) -> (String, std::sync::mpsc::Receiver<String>) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let Ok((mut s, _)) = l.accept() else { return };
        let mut buf = [0u8; 8192];
        let n = std::io::Read::read(&mut s, &mut buf).unwrap_or(0);
        let _ = tx.send(String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase());
        let _ = std::io::Write::write_all(&mut s, answer.as_bytes());
    });
    (url, rx)
}

/// A Hub answers a big file's GET with a 302 to a presigned storage URL: the client follows it with its `Range` (a
/// resumed download) and without its bearer (the URL is the permission, and the storage is another origin).
#[test]
fn a_blob_redirected_to_storage_keeps_its_range_and_never_the_bearer() {
    let body = "0123456789";
    let (storage, seen) = recording(format!(
        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 4-9/10\r\nContent-Length: 6\r\nConnection: close\r\n\r\n{}",
        &body[4..]
    ));
    let target = format!("{storage}/bkt/hub/objects/o/p/x?X-Amz-Signature=abc");
    let hub = canned(vec![format!(
        "HTTP/1.1 302 Found\r\nLocation: {target}\r\nCache-Control: no-store\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )]);
    let r = HttpRemote::with_token(&format!("{hub}/sync/o/p"), Some("secret-token".into())).unwrap();
    let id = blake3::hash(body.as_bytes()).to_hex().to_string();
    let mut s = r.get_blob_stream(&id, 4).unwrap();
    let head = seen.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(head.starts_with("get /bkt/hub/objects/o/p/x?x-amz-signature=abc "), "{head}");
    assert!(head.contains("\r\nrange: bytes=4-\r\n"), "the range goes with the redirect: {head}");
    assert!(!head.contains("authorization") && !head.contains("secret-token"), "no bearer to storage: {head}");
    let mut got = String::new();
    std::io::Read::read_to_string(&mut s.reader, &mut got).unwrap();
    assert_eq!((s.start, s.total, got.as_str()), (4, 10, "456789"));
}
