//! `mosio media upload FILE [--wait]`: put a local photo, footage or sound file into the signed-in workspace's Mosio
//! Cloud media library in one command, and print the path a cloud composition loads it from (`assets/media/<id>.<ext>`).
//!
//! Three REST calls with the `mosio login` token: reserve a slot (`POST /v1/media/uploads`), stream the bytes to the
//! presigned storage URL it returns (no token is sent there), then `POST /v1/media/{id}/complete`. The cloud then
//! prepares an edit copy; `--wait` polls `GET /v1/media` (ready files only) until the upload is listed with its path.
//! The presigned URL can write the file for 30 minutes, so it is never printed, not even in an error; nor is the token.

use crate::login::{Http, IssuerArgs, percent_encode, pick_issuer};
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Mosio Cloud counts a megabyte as 1024 * 1024 bytes.
const MB: u64 = 1024 * 1024;

/// What Mosio Cloud accepts: extensions, the content type sent for them, the kind and the size limit (the cloud's
/// `media::types`; the cloud checks again and answers `upload_invalid` with `details.max_bytes`).
const TYPES: [(&[&str], &str, &str, u64); 9] = [
    (&["jpg", "jpeg"], "image/jpeg", "image", 8 * MB),
    (&["png"], "image/png", "image", 8 * MB),
    (&["webp"], "image/webp", "image", 8 * MB),
    (&["mp4", "m4v"], "video/mp4", "video", 300 * MB),
    (&["mov"], "video/quicktime", "video", 300 * MB),
    (&["mp3"], "audio/mpeg", "audio", 50 * MB),
    (&["m4a"], "audio/mp4", "audio", 50 * MB),
    (&["wav"], "audio/wav", "audio", 50 * MB),
    (&["flac"], "audio/flac", "audio", 50 * MB),
];

const ALLOWED: &str =
    "jpg, jpeg, png, webp (photos, up to 8 MB), mp4, m4v, mov (footage, up to 300 MB), mp3, m4a, wav, flac (sound, up to 50 MB)";

/// The cloud's limit on a file name.
const MAX_NAME_CHARS: usize = 200;
/// `--wait`: how often the library is asked, and for how long.
const POLL: Duration = Duration::from_secs(3);
const WAIT_MAX: Duration = Duration::from_secs(300);

#[derive(clap::Args)]
pub struct UploadArgs {
    /// the photo, footage or sound file (jpg, png, webp, mp4, mov, mp3, m4a, wav, flac)
    pub file: PathBuf,
    /// wait until Mosio Cloud has prepared the file (up to 5 minutes) and print its path
    #[arg(long)]
    pub wait: bool,
    #[command(flatten)]
    pub issuer: IssuerArgs,
}

/// The upload type of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MediaType {
    content_type: &'static str,
    kind: &'static str,
    max_bytes: u64,
}

/// The type from the file's extension (case does not matter).
fn media_type(path: &Path) -> Result<MediaType> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    TYPES
        .iter()
        .find(|(exts, ..)| exts.contains(&ext.as_str()))
        .map(|&(_, content_type, kind, max_bytes)| MediaType { content_type, kind, max_bytes })
        .ok_or_else(|| anyhow!("E_INVALID_ARGUMENT: Mosio Cloud does not take .{ext} files; it takes {ALLOWED}"))
}

/// The file is not empty and within the cloud's limit for its kind.
fn check_size(t: &MediaType, size: u64) -> Result<()> {
    if size == 0 {
        bail!("E_INVALID_ARGUMENT: the file is empty");
    }
    if size > t.max_bytes {
        bail!(
            "E_MEDIA_TOO_LARGE: the file is {size} bytes; Mosio Cloud takes {} files up to {} MB ({} bytes)",
            t.kind,
            t.max_bytes / MB,
            t.max_bytes
        );
    }
    Ok(())
}

/// The name the library shows: the file's name, cut to the cloud's 200 characters with its extension kept.
fn upload_filename(path: &Path) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if name.chars().count() <= MAX_NAME_CHARS {
        return name;
    }
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).filter(|e| e.chars().count() < MAX_NAME_CHARS);
    let ext = ext.unwrap_or_default();
    let stem: String = name.chars().take(MAX_NAME_CHARS - ext.chars().count()).collect();
    format!("{stem}{ext}")
}

/// What is uploaded: the request body of the reservation.
struct Upload {
    filename: String,
    t: MediaType,
    size: u64,
}

impl Upload {
    fn reserve_body(&self) -> Value {
        json!({ "filename": self.filename, "content_type": self.t.content_type, "size_bytes": self.size })
    }
}

/// The reserved slot: the upload id, the presigned URL and the headers to send with the bytes.
#[derive(Debug, PartialEq)]
struct Slot {
    id: String,
    url: String,
    headers: Vec<(String, String)>,
}

fn read_slot(v: &Value, content_type: &str) -> Result<Slot> {
    let id = v.pointer("/upload/id").and_then(Value::as_str).filter(|s| !s.is_empty() && s.len() <= 512);
    let url = v.get("upload_url").and_then(Value::as_str).filter(|s| !s.is_empty());
    let (Some(id), Some(url)) = (id, url) else {
        bail!("E_CLOUD_UPLOAD: Mosio Cloud's answer to the upload reservation has no upload.id or upload_url");
    };
    // the bytes go to the storage, never to a plain network (http only to this machine, for tests)
    if crate::login::check_url(url, "the upload URL").is_err() {
        bail!("E_CLOUD_UPLOAD: Mosio Cloud handed out an upload URL that is not https");
    }
    let mut headers: Vec<(String, String)> = v
        .get("headers")
        .and_then(Value::as_object)
        .map(|h| h.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
        .unwrap_or_default();
    // ureq sets the length itself from the file; a second one would be refused
    headers.retain(|(k, _)| !k.eq_ignore_ascii_case("content-length"));
    if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-type")) {
        headers.push(("content-type".into(), content_type.into()));
    }
    Ok(Slot { id: id.to_string(), url: url.to_string(), headers })
}

/// Where an upload stands in `GET /v1/media` (`{media: [{id, path, kind}], processing: n}`, ready files only).
#[derive(Debug, PartialEq)]
enum Look {
    Ready {
        path: String,
        kind: Option<String>,
    },
    Processing,
    /// not listed and nothing is being prepared: the cloud could not prepare it
    Missing,
}

fn look(list: &Value, id: &str) -> Look {
    let item = list.get("media").and_then(Value::as_array).and_then(|m| m.iter().find(|x| x.get("id").and_then(Value::as_str) == Some(id)));
    if let Some(path) = item.and_then(|x| x.get("path")).and_then(Value::as_str) {
        let kind = item.and_then(|x| x.get("kind")).and_then(Value::as_str).map(String::from);
        return Look::Ready { path: path.to_string(), kind };
    }
    if list.get("processing").and_then(Value::as_u64) == Some(0) { Look::Missing } else { Look::Processing }
}

/// The file, read while it is sent; stops at a Ctrl-C (the cancel token) instead of sending the rest.
pub(crate) struct CancelRead(pub(crate) std::fs::File);

impl Read for CancelRead {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if crate::lifecycle::global().is_cancelled() {
            return Err(std::io::Error::other("cancelled"));
        }
        self.0.read(buf)
    }
}

fn sleep_cancellable(d: Duration) -> Result<()> {
    let end = Instant::now() + d;
    loop {
        crate::lifecycle::global().check("media upload --wait")?;
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(());
        }
        std::thread::sleep(left.min(Duration::from_millis(100)));
    }
}

pub fn run(a: &UploadArgs) -> Result<Value> {
    // everything that can be checked offline comes before the login
    let t = media_type(&a.file)?;
    let file = std::fs::File::open(&a.file).map_err(|e| anyhow!("E_INVALID_ARGUMENT: cannot open {}: {e}", a.file.display()))?;
    let meta = file.metadata().context("E_INVALID_ARGUMENT: cannot read the file's size")?;
    if !meta.is_file() {
        bail!("E_INVALID_ARGUMENT: {} is not a regular file", a.file.display());
    }
    check_size(&t, meta.len())?;
    let up = Upload { filename: upload_filename(&a.file), t, size: meta.len() };
    let issuer = pick_issuer(a.issuer.issuer.as_deref())?;
    let token = crate::login::cloud_credential(a.issuer.issuer.as_deref())?;
    let wait = a.wait.then_some(WAIT_MAX);
    upload_with(&Http::new(), crate::login::cloud_origin(&issuer), &token, &up, file, wait, POLL)
}

/// The three calls, and with `wait` the polling. `origin` is the base of the cloud's `/v1` routes.
fn upload_with(
    http: &Http,
    origin: &str,
    token: &str,
    up: &Upload,
    file: std::fs::File,
    wait: Option<Duration>,
    poll: Duration,
) -> Result<Value> {
    let (status, v) = http.json("POST", &format!("{origin}/v1/media/uploads"), token, Some(&up.reserve_body()))?;
    if !(200..300).contains(&status) {
        return Err(crate::cloud::cloud_error(status, &v));
    }
    let slot = read_slot(&v, up.t.content_type)?;
    let code = http.put_stream(&slot.url, &slot.headers, &mut CancelRead(file), up.size)?;
    if !(200..300).contains(&code) {
        bail!("E_CLOUD_UPLOAD: the storage refused the file (HTTP {code}); run `mosio media upload` again for a new upload slot");
    }
    let id = percent_encode(&slot.id);
    let (status, view) = http.json("POST", &format!("{origin}/v1/media/{id}/complete"), token, None)?;
    if !(200..300).contains(&status) {
        return Err(crate::cloud::cloud_error(status, &view));
    }
    if view.pointer("/edit/status").and_then(Value::as_str) == Some("failed") {
        let why = view.pointer("/edit/error").and_then(Value::as_str).unwrap_or("no reason given");
        bail!("E_CLOUD_MEDIA_FAILED: Mosio Cloud could not prepare {} ({why}); check that the file plays, then upload it again", slot.id);
    }
    let mut kind = view.get("kind").and_then(Value::as_str).unwrap_or(up.t.kind).to_string();
    let mut path = view.pointer("/edit/path").and_then(Value::as_str).map(String::from);
    let mut warning = None;
    if let Some(max) = wait {
        let end = Instant::now() + max;
        let mut missing = 0;
        while path.is_none() && Instant::now() < end {
            sleep_cancellable(poll)?;
            let list = match http.json("GET", &format!("{origin}/v1/media"), token, None) {
                Ok((s, l)) if (200..300).contains(&s) => l,
                Ok((s, l)) => {
                    warning = Some(format!("{:#}", crate::cloud::cloud_error(s, &l)));
                    break;
                }
                Err(e) => {
                    warning = Some(format!("{e:#}"));
                    break;
                }
            };
            match look(&list, &slot.id) {
                Look::Ready { path: p, kind: k } => {
                    path = Some(p);
                    kind = k.unwrap_or(kind);
                }
                Look::Processing => missing = 0,
                // twice in a row, so a file between two states is not taken for a failure
                Look::Missing => {
                    missing += 1;
                    if missing >= 2 {
                        bail!(
                            "E_CLOUD_MEDIA_FAILED: Mosio Cloud finished preparing files but {} is not in the media library; check that the file plays, then upload it again",
                            slot.id
                        );
                    }
                }
            }
        }
    }
    let list_cmd = "`mosio cloud call list_media` (or the list_media tool)";
    let next = match &path {
        Some(p) => format!("write src=\"{p}\" in a Mosio Cloud composition; the cloud adds the file to the preview and the render"),
        None if wait.is_some() => {
            format!("Mosio Cloud is still preparing {}; run {list_cmd} later and use its path once it is listed", slot.id)
        }
        None => format!(
            "Mosio Cloud is preparing {} (usually under a minute or two); run {list_cmd} until it is listed and use its path, or pass --wait next time",
            slot.id
        ),
    };
    let status = if path.is_some() { "ready" } else { "processing" };
    let mut out = json!({ "ok": true, "upload_id": slot.id, "filename": up.filename, "kind": kind, "content_type": up.t.content_type,
        "size_bytes": up.size, "status": status, "next": next });
    if let Some(p) = path {
        out["path"] = json!(p);
    }
    if let Some(w) = warning {
        out["warning"] = json!(w);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::sync::{Arc, Mutex};

    #[test]
    fn the_type_comes_from_the_extension() {
        let t = |p: &str| media_type(Path::new(p)).map(|t| (t.content_type, t.kind));
        assert_eq!(t("a/b/photo.JPG").unwrap(), ("image/jpeg", "image"));
        assert_eq!(t("photo.jpeg").unwrap(), ("image/jpeg", "image"));
        assert_eq!(t("x.png").unwrap(), ("image/png", "image"));
        assert_eq!(t("x.webp").unwrap(), ("image/webp", "image"));
        assert_eq!(t("clip.m4v").unwrap(), ("video/mp4", "video"));
        assert_eq!(t("clip.mov").unwrap(), ("video/quicktime", "video"));
        assert_eq!(t("song.mp3").unwrap(), ("audio/mpeg", "audio"));
        assert_eq!(t("voice.m4a").unwrap(), ("audio/mp4", "audio"));
        assert_eq!(t("take.wav").unwrap(), ("audio/wav", "audio"));
        assert_eq!(t("take.flac").unwrap(), ("audio/flac", "audio"));
        for bad in ["doc.pdf", "noext", "clip.webm", "x.gif"] {
            let e = t(bad).unwrap_err().to_string();
            assert!(e.starts_with("E_INVALID_ARGUMENT") && e.contains("mp4, m4v, mov"), "{bad}: {e}");
        }
    }

    #[test]
    fn sizes_are_checked_against_the_cloud_limits_before_anything_is_sent() {
        let img = media_type(Path::new("a.png")).unwrap();
        let vid = media_type(Path::new("a.mp4")).unwrap();
        let aud = media_type(Path::new("a.wav")).unwrap();
        assert!(check_size(&img, 8 * 1024 * 1024).is_ok());
        assert!(check_size(&img, 8 * 1024 * 1024 + 1).unwrap_err().to_string().starts_with("E_MEDIA_TOO_LARGE"));
        assert!(check_size(&vid, 300 * 1024 * 1024).is_ok());
        assert!(check_size(&vid, 300 * 1024 * 1024 + 1).is_err());
        assert!(check_size(&aud, 50 * 1024 * 1024).is_ok());
        let e = check_size(&aud, 50 * 1024 * 1024 + 1).unwrap_err().to_string();
        assert!(e.contains("audio files up to 50 MB"), "{e}");
        assert!(check_size(&img, 0).unwrap_err().to_string().starts_with("E_INVALID_ARGUMENT"));
    }

    #[test]
    fn the_reservation_names_the_file_within_200_characters() {
        let up = Upload { filename: upload_filename(Path::new("/tmp/My Song.m4a")), t: media_type(Path::new("x.m4a")).unwrap(), size: 42 };
        assert_eq!(up.reserve_body(), json!({ "filename": "My Song.m4a", "content_type": "audio/mp4", "size_bytes": 42 }));
        let long = format!("{}.mp4", "é".repeat(300));
        let n = upload_filename(Path::new(&long));
        assert_eq!(n.chars().count(), 200);
        assert!(n.ends_with("é.mp4"));
    }

    #[test]
    fn a_slot_keeps_the_given_headers_and_refuses_a_plain_network_url() {
        let v = json!({ "upload": { "id": "upl_1" }, "upload_url": "https://s.example/k?sig=x", "headers": { "content-type": "audio/mp4", "Content-Length": "9" } });
        let s = read_slot(&v, "audio/mp4").unwrap();
        assert_eq!(
            s,
            Slot {
                id: "upl_1".into(),
                url: "https://s.example/k?sig=x".into(),
                headers: vec![("content-type".into(), "audio/mp4".into())]
            }
        );
        let no_headers = read_slot(&json!({ "upload": { "id": "upl_1" }, "upload_url": "https://s.example/k" }), "image/png").unwrap();
        assert_eq!(no_headers.headers, vec![("content-type".to_string(), "image/png".to_string())]);
        let e = read_slot(&json!({ "upload": { "id": "upl_1" }, "upload_url": "http://s.example/k?sig=secret" }), "image/png").unwrap_err();
        assert!(!e.to_string().contains("secret"), "the URL is never printed: {e}");
        assert!(read_slot(&json!({ "upload_url": "https://s.example/k" }), "image/png").is_err());
    }

    #[test]
    fn the_library_says_ready_processing_or_missing() {
        let list = json!({ "media": [{ "id": "upl_2", "path": "assets/media/upl_2.m4a", "kind": "audio" }], "processing": 1 });
        assert_eq!(look(&list, "upl_2"), Look::Ready { path: "assets/media/upl_2.m4a".into(), kind: Some("audio".into()) });
        assert_eq!(look(&list, "upl_3"), Look::Processing);
        assert_eq!(look(&json!({ "media": [], "processing": 0 }), "upl_3"), Look::Missing);
        assert_eq!(look(&json!({}), "upl_3"), Look::Processing, "an answer without the count is not a failure");
    }

    /// One request as the mock cloud saw it.
    #[derive(Debug, Clone)]
    struct Seen {
        method: String,
        path: String,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    }

    impl Seen {
        fn header(&self, k: &str) -> Option<&str> {
            self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str())
        }
    }

    /// A mock of Mosio Cloud and its storage on 127.0.0.1: one request per connection, answered by `reply`.
    fn serve(reply: impl Fn(&Seen) -> (u16, String) + Send + 'static) -> (String, Arc<Mutex<Vec<Seen>>>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let base = format!("http://{}", l.local_addr().expect("addr"));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { continue };
                let mut r = BufReader::new(c.try_clone().expect("clone"));
                let mut line = String::new();
                r.read_line(&mut line).expect("request line");
                let mut parts = line.split_whitespace();
                let (method, path) = (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string());
                let mut headers = Vec::new();
                loop {
                    let mut h = String::new();
                    if r.read_line(&mut h).expect("header") <= 2 {
                        break;
                    }
                    if let Some((k, v)) = h.trim_end().split_once(':') {
                        headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
                    }
                }
                let len = headers.iter().find(|(k, _)| k == "content-length").and_then(|(_, v)| v.parse::<usize>().ok()).unwrap_or(0);
                let mut body = vec![0u8; len];
                r.read_exact(&mut body).expect("body");
                let s = Seen { method, path, headers, body };
                let (code, text) = reply(&s);
                log.lock().expect("log").push(s);
                let head = format!(
                    "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    text.len()
                );
                let _ = c.write_all(head.as_bytes()).and_then(|()| c.write_all(text.as_bytes()));
            }
        });
        (base, seen)
    }

    fn file_with(bytes: &[u8], name: &str) -> (tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().expect("tempdir");
        let p = d.path().join(name);
        std::fs::write(&p, bytes).expect("write");
        (d, p)
    }

    #[test]
    fn upload_reserves_streams_completes_and_waits_for_the_path() {
        let n = Arc::new(Mutex::new(0u32));
        let view = json!({ "id": "upl_7", "kind": "audio", "status": "ready", "url": "https://s.example/dl?sig=dl",
            "edit": { "status": "processing" } });
        let listed = json!({ "media": [{ "id": "upl_7", "path": "assets/media/upl_7.m4a", "kind": "audio" }], "processing": 0 });
        let (base, seen) = serve(move |s| match (s.method.as_str(), s.path.as_str()) {
            ("POST", "/v1/media/uploads") => {
                let url = format!("http://{}/store/upl_7?sig=secret", s.header("host").unwrap_or(""));
                (201, json!({ "upload": { "id": "upl_7" }, "upload_url": url, "headers": { "content-type": "audio/mp4" } }).to_string())
            }
            ("PUT", p) if p.starts_with("/store/upl_7") => (200, String::new()),
            ("POST", "/v1/media/upl_7/complete") => (200, view.to_string()),
            ("GET", "/v1/media") => {
                let mut k = n.lock().expect("n");
                *k += 1;
                if *k == 1 { (200, json!({ "media": [], "processing": 1 }).to_string()) } else { (200, listed.to_string()) }
            }
            _ => (404, json!({ "error": "not_found", "message": "no route" }).to_string()),
        });
        let bytes: Vec<u8> = (0..70_000u32).map(|i| (i % 251) as u8).collect();
        let (_d, p) = file_with(&bytes, "voice.m4a");
        let up = Upload { filename: upload_filename(&p), t: media_type(&p).unwrap(), size: bytes.len() as u64 };
        let file = std::fs::File::open(&p).unwrap();
        let out = upload_with(&Http::new(), &base, "tok-secret", &up, file, Some(Duration::from_secs(10)), Duration::ZERO).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["upload_id"], "upl_7");
        assert_eq!(out["status"], "ready");
        assert_eq!(out["path"], "assets/media/upl_7.m4a");
        assert_eq!(out["kind"], "audio");
        let text = out.to_string();
        assert!(!text.contains("secret") && !text.contains("sig="), "no token or signed URL in the output: {text}");

        let seen = seen.lock().unwrap().clone();
        let calls: Vec<_> = seen.iter().map(|s| format!("{} {}", s.method, s.path.split('?').next().unwrap_or(""))).collect();
        assert_eq!(
            calls,
            ["POST /v1/media/uploads", "PUT /store/upl_7", "POST /v1/media/upl_7/complete", "GET /v1/media", "GET /v1/media"]
        );
        let reserve: Value = serde_json::from_slice(&seen[0].body).unwrap();
        assert_eq!(reserve, json!({ "filename": "voice.m4a", "content_type": "audio/mp4", "size_bytes": 70_000 }));
        assert_eq!(seen[0].header("authorization"), Some("Bearer tok-secret"));
        let put = &seen[1];
        assert_eq!(put.header("authorization"), None, "no token goes to the storage");
        assert_eq!(put.header("content-type"), Some("audio/mp4"));
        assert_eq!(put.header("content-length"), Some("70000"));
        assert_eq!(put.body, bytes);
        assert_eq!(seen[2].header("authorization"), Some("Bearer tok-secret"));
    }

    #[test]
    fn a_workspace_api_key_goes_in_x_api_key_and_never_to_the_storage() {
        let (base, seen) = serve(|s| match (s.method.as_str(), s.path.as_str()) {
            ("POST", "/v1/media/uploads") => {
                let url = format!("http://{}/store/upl_8?sig=secret", s.header("host").unwrap_or(""));
                (201, json!({ "upload": { "id": "upl_8" }, "upload_url": url, "headers": { "content-type": "image/png" } }).to_string())
            }
            ("PUT", p) if p.starts_with("/store/upl_8") => (200, String::new()),
            ("POST", "/v1/media/upl_8/complete") => (200, json!({ "id": "upl_8", "status": "ready" }).to_string()),
            _ => (404, json!({ "error": "not_found", "message": "no route" }).to_string()),
        });
        let (_d, p) = file_with(b"\x89PNG\r\n\x1a\n", "logo.png");
        let up = Upload { filename: upload_filename(&p), t: media_type(&p).unwrap(), size: 8 };
        let file = std::fs::File::open(&p).unwrap();
        upload_with(&Http::new(), &base, "ms_keysecret", &up, file, None, Duration::ZERO).unwrap();
        let seen = seen.lock().unwrap().clone();
        for (i, s) in seen.iter().enumerate() {
            assert_eq!(s.header("authorization"), None, "call {i}");
            assert_eq!(s.header("x-api-key"), if s.method == "PUT" { None } else { Some("ms_keysecret") }, "call {i}");
        }
    }

    #[test]
    fn without_wait_the_answer_says_how_to_find_the_path_later_and_refusals_keep_the_cloud_code() {
        let (base, seen) = serve(|s| match (s.method.as_str(), s.path.as_str()) {
            ("POST", "/v1/media/uploads") => {
                let url = format!("http://{}/store/upl_8?sig=secret", s.header("host").unwrap_or(""));
                (201, json!({ "upload": { "id": "upl_8" }, "upload_url": url, "headers": { "content-type": "image/png" } }).to_string())
            }
            ("PUT", _) => (200, String::new()),
            ("POST", "/v1/media/upl_8/complete") => (200, json!({ "id": "upl_8", "kind": "image", "edit": null }).to_string()),
            _ => (404, "{}".into()),
        });
        let (_d, p) = file_with(b"png bytes", "a.png");
        let up = Upload { filename: "a.png".into(), t: media_type(&p).unwrap(), size: 9 };
        let out = upload_with(&Http::new(), &base, "t", &up, std::fs::File::open(&p).unwrap(), None, Duration::ZERO).unwrap();
        assert_eq!((out["status"].as_str(), out.get("path")), (Some("processing"), None));
        assert!(out["next"].as_str().unwrap().contains("list_media"), "{out}");
        assert_eq!(seen.lock().unwrap().len(), 3, "no polling without --wait");

        let (base, _) =
            serve(|_| (422, json!({ "error": "upload_invalid", "message": "too big", "details": { "max_bytes": 8 } }).to_string()));
        let e = upload_with(&Http::new(), &base, "t", &up, std::fs::File::open(&p).unwrap(), None, Duration::ZERO).unwrap_err().to_string();
        assert!(e.starts_with("E_CLOUD_UPLOAD_INVALID") && e.contains("8 bytes"), "{e}");

        // the storage refuses the bytes: the error does not name the signed URL
        let (base, _) = serve(|s| match s.method.as_str() {
            "POST" => {
                let url = format!("http://{}/store/x?sig=secret", s.header("host").unwrap_or(""));
                (201, json!({ "upload": { "id": "upl_9" }, "upload_url": url }).to_string())
            }
            _ => (403, String::new()),
        });
        let e = upload_with(&Http::new(), &base, "t", &up, std::fs::File::open(&p).unwrap(), None, Duration::ZERO).unwrap_err().to_string();
        assert!(e.starts_with("E_CLOUD_UPLOAD:") && !e.contains("secret"), "{e}");
    }

    #[test]
    fn wait_stops_when_the_cloud_drops_the_file() {
        let (base, _) = serve(|s| match (s.method.as_str(), s.path.as_str()) {
            ("POST", "/v1/media/uploads") => {
                let url = format!("http://{}/store/upl_5", s.header("host").unwrap_or(""));
                (201, json!({ "upload": { "id": "upl_5" }, "upload_url": url }).to_string())
            }
            ("PUT", _) => (200, String::new()),
            ("POST", _) => (200, json!({ "id": "upl_5", "edit": { "status": "processing" } }).to_string()),
            _ => (200, json!({ "media": [], "processing": 0 }).to_string()),
        });
        let (_d, p) = file_with(b"x", "a.mp4");
        let up = Upload { filename: "a.mp4".into(), t: media_type(&p).unwrap(), size: 1 };
        let e = upload_with(&Http::new(), &base, "t", &up, std::fs::File::open(&p).unwrap(), Some(Duration::from_secs(10)), Duration::ZERO)
            .unwrap_err()
            .to_string();
        assert!(e.starts_with("E_CLOUD_MEDIA_FAILED"), "{e}");
    }
}
