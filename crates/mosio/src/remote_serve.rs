//! `mosio remote serve`: the reference server for the sync protocol, on top of a bare store ([`FileRemote`]).
//!
//! It is small on purpose (std threads, HTTP/1.1 with keep-alive, no TLS: put a reverse proxy in front for HTTPS) and it
//! is the oracle the client is tested against. All the rules (re-hashing, complete revisions, compare-and-swap refs)
//! live in `FileRemote`; this file only carries them over HTTP. A hosted service implements the same paths.
//!
//! ```text
//! GET  /v1/refs                         {"refs": {take: tip}, "tags": {tag: revision}}
//! GET  /v1/limits                       {protocol, max_blob, stream_min, max_object, max_json, batch, features}
//! POST /v1/negotiate {wants, haves}     {"revisions": [id, ...]}          what the caller lacks, parents first
//! POST /v1/missing   {kind, ids}        {"missing": [id, ...]}            kind: rev | blob | manifest | chunk
//! POST /v1/stat      {ids}              {"found": {id: {kind, size}}}     kind: blob | manifest
//! PUT  /v1/objects/{kind}/{id}  bytes   {"stored": bool}                  the server re-hashes: E_SYNC_HASH
//! GET  /v1/objects/{kind}/{id}          bytes                             a file blob of 8 MiB or more is streamed, and
//!                                                                         `Range: bytes=N-` answers 206 with Content-Range
//! GET  /v1/uploads/{id}                 {"offset": n}                     bytes of an interrupted file upload the server holds
//! PUT  /v1/uploads/{id}  bytes          {"offset": n, "complete": bool}   `Content-Range: bytes S-E/TOTAL`: appends at S (E_SYNC_OFFSET
//!                                                                         when S is not what it holds), publishes at TOTAL if the
//!                                                                         whole hashes to the id (E_SYNC_HASH)
//! POST /v1/refs {ref, old, new, force}  {}                                compare-and-swap: E_SYNC_DIVERGED + current tip;
//!                                                                         with "kind": "tag": created once, E_SYNC_TAG_EXISTS unless force
//! POST /v1/check {kind, ids, deep}      {"bad": [{id, state}]}
//! ```
//! With a token every request needs `Authorization: Bearer <token>`.

use crate::remote::STREAM_BLOCK;
use crate::remote::{BATCH, FileRemote, Kind, MAX_JSON, MAX_OBJECT, Remote, SyncError};
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

/// Connections served at once; more get 503.
pub(crate) const MAX_CONNECTIONS: usize = 64;
const MAX_HEADER_LINE: usize = 8192;
const MAX_HEADERS: usize = 64;
/// The most of an upload's body that is read and thrown away after the server has already answered.
pub(crate) const DRAIN_MAX: u64 = 64 << 20;

pub(crate) struct Req {
    pub(crate) method: String,
    pub(crate) path: String,
    pub(crate) auth: Option<String>,
    /// the body, read; empty for an upload, whose body stays on the connection to be streamed
    pub(crate) body: Vec<u8>,
    pub(crate) keep_alive: bool,
    /// Content-Length
    pub(crate) len: u64,
    pub(crate) stream: bool,
    pub(crate) content_range: Option<String>,
    pub(crate) range: Option<String>,
    /// the Host header
    pub(crate) host: Option<String>,
    /// the request came from a web page: it carries `Origin` or `Sec-Fetch-Site` (a sync client sends neither)
    pub(crate) browser: bool,
    /// the User-Agent header (logged by the Hub, at most 200 characters)
    pub(crate) user_agent: Option<String>,
}

pub(crate) enum Body<'a> {
    Bytes(Vec<u8>),
    /// a reader and the bytes it yields
    Stream(Box<dyn Read + 'a>, u64),
}

pub(crate) struct Resp<'a> {
    pub(crate) status: u16,
    pub(crate) ctype: &'static str,
    pub(crate) body: Body<'a>,
    pub(crate) content_range: Option<String>,
}

pub(crate) fn json_resp(status: u16, v: &Value) -> Resp<'static> {
    Resp { status, ctype: "application/json", body: Body::Bytes(serde_json::to_vec(v).unwrap_or_default()), content_range: None }
}

/// A 302 to `url` that no cache keeps (a presigned URL expires), with the extra header lines to write after it.
pub(crate) fn redirect_resp(url: &str) -> (Resp<'static>, String) {
    let url = url.replace(['\r', '\n'], "");
    (
        Resp { status: 302, ctype: "text/plain", body: Body::Bytes(Vec::new()), content_range: None },
        format!("Location: {url}\r\nCache-Control: no-store\r\n"),
    )
}

pub(crate) fn error_resp(e: &anyhow::Error) -> Resp<'static> {
    let (code, message, details) = match e.downcast_ref::<SyncError>() {
        Some(s) => (s.code.clone(), s.message.clone(), s.details.clone()),
        None => (crate::render::error_code(e).unwrap_or_else(|| "E_REMOTE_STORE".into()), format!("{e:#}"), None),
    };
    let status = match code.as_str() {
        "E_SYNC_DIVERGED" | "E_SYNC_TAG_EXISTS" | "E_SYNC_OFFSET" | "E_SYNC_PENDING" => 409,
        "E_SYNC_HASH" => 422,
        "E_SYNC_MISSING" => 404,
        "E_SYNC_LIMIT" => 413,
        "E_REMOTE_AUTH" => 401,
        "E_REMOTE_UNREACHABLE" => 503,
        "E_HUB_QUOTA" => 402,
        "E_HUB_FORBIDDEN" => 403,
        "E_HUB_NOT_FOUND" => 404,
        "E_HUB_RATE" => 429,
        "E_SYNC_PROTOCOL" | "E_REF_NAME" => 400,
        _ => 500,
    };
    let mut v = json!({ "ok": false, "code": code, "error": format!("{code}: {message}") });
    if let Some(d) = details {
        v["details"] = d;
    }
    json_resp(status, &v)
}

fn proto(msg: &str) -> anyhow::Error {
    crate::remote::sync_err("E_SYNC_PROTOCOL", msg)
}

fn ids_of(v: &Value, key: &str) -> Result<Vec<String>> {
    let a = v[key].as_array().ok_or_else(|| proto(&format!("the request has no {key:?} list")))?;
    if a.len() > BATCH * 4 {
        return Err(proto("too many ids in one request"));
    }
    a.iter().map(|x| x.as_str().map(String::from).ok_or_else(|| proto(&format!("{key:?} holds something that is not a string")))).collect()
}

fn kind_of(v: &Value) -> Result<Kind> {
    v["kind"].as_str().and_then(Kind::parse).ok_or_else(|| proto("kind must be rev, blob, manifest or chunk"))
}

/// `bytes S-E/TOTAL` of a Content-Range header.
fn parse_content_range(v: &str) -> Option<(u64, u64, u64)> {
    let (range, total) = v.trim().strip_prefix("bytes ")?.split_once('/')?;
    let (s, e) = range.split_once('-')?;
    Some((s.parse().ok()?, e.parse().ok()?, total.parse().ok()?))
}

/// `bytes=N-` or `bytes=N-M` of a Range header (the end inclusive); anything else is not a range this server serves.
pub(crate) fn parse_range(v: &str) -> Option<(u64, Option<u64>)> {
    let (s, e) = v.trim().strip_prefix("bytes=")?.split_once('-')?;
    Some((s.parse().ok()?, if e.is_empty() { None } else { Some(e.parse().ok()?) }))
}

/// One protocol request. `features` are what `GET /v1/limits` lists beyond the base protocol (a Hub's `presign`).
pub(crate) fn route<'a>(remote: &'a FileRemote, req: &Req, body: &mut dyn Read, features: &[&str]) -> Result<Resp<'a>> {
    let path = req.path.split('?').next().unwrap_or("");
    let Some(rest) = path.strip_prefix("/v1/") else {
        return Ok(json_resp(404, &json!({ "ok": false, "code": "E_SYNC_PROTOCOL", "error": "E_SYNC_PROTOCOL: not a Mosio remote path" })));
    };
    let parts: Vec<&str> = rest.split('/').collect();
    let json_body = || -> Result<Value> { serde_json::from_slice(&req.body).map_err(|_| proto("the request body is not JSON")) };
    match (req.method.as_str(), parts.as_slice()) {
        ("GET", ["refs"]) => Ok(json_resp(200, &json!({ "ok": true, "refs": remote.refs()?, "tags": remote.tags()? }))),
        ("GET", ["limits"]) => {
            let l = remote.limits();
            Ok(json_resp(
                200,
                &json!({ "ok": true, "protocol": 1, "max_blob": l.max_blob, "stream_min": l.stream_min, "max_object": MAX_OBJECT,
                    "max_json": MAX_JSON, "batch": BATCH, "features": features }),
            ))
        }
        ("POST", ["negotiate"]) => {
            let v = json_body()?;
            Ok(json_resp(200, &json!({ "ok": true, "revisions": remote.negotiate(&ids_of(&v, "wants")?, &ids_of(&v, "haves")?)? })))
        }
        ("POST", ["missing"]) => {
            let v = json_body()?;
            Ok(json_resp(200, &json!({ "ok": true, "missing": remote.missing(kind_of(&v)?, &ids_of(&v, "ids")?)? })))
        }
        ("POST", ["stat"]) => {
            let v = json_body()?;
            let found: serde_json::Map<String, Value> = remote
                .stat(&ids_of(&v, "ids")?)?
                .into_iter()
                .map(|(id, f)| (id, json!({ "kind": if f.chunked { "manifest" } else { "blob" }, "size": f.size })))
                .collect();
            Ok(json_resp(200, &json!({ "ok": true, "found": found })))
        }
        ("POST", ["check"]) => {
            let v = json_body()?;
            let bad: Vec<Value> = remote
                .check(kind_of(&v)?, &ids_of(&v, "ids")?, v["deep"].as_bool().unwrap_or(false))?
                .into_iter()
                .map(|d| json!({ "id": d.id, "state": d.state }))
                .collect();
            Ok(json_resp(200, &json!({ "ok": true, "bad": bad })))
        }
        ("POST", ["refs"]) => {
            let v = json_body()?;
            let name = v["ref"].as_str().ok_or_else(|| proto("the request has no ref"))?;
            let new = v["new"].as_str().ok_or_else(|| proto("the request has no new tip"))?;
            let old = v["old"].as_str();
            let who = v["who"].as_str().unwrap_or("unknown");
            let force = v["force"].as_bool().unwrap_or(false);
            match v["kind"].as_str() {
                None | Some("head") => remote.cas_ref(name, old, new, force, who)?,
                Some("tag") => remote.cas_tag(name, old, new, force, who)?,
                Some(_) => return Err(proto("kind must be head or tag")),
            }
            Ok(json_resp(200, &json!({ "ok": true })))
        }
        ("GET", ["uploads", id]) => Ok(json_resp(200, &json!({ "ok": true, "offset": remote.upload_offset(id)? }))),
        ("PUT", ["uploads", id]) => {
            let cr = req
                .content_range
                .as_deref()
                .and_then(parse_content_range)
                .ok_or_else(|| proto("an upload needs Content-Range: bytes START-END/TOTAL"))?;
            let (start, end, total) = cr;
            if end < start || end >= total || end - start + 1 != req.len {
                return Err(proto("Content-Range does not match Content-Length"));
            }
            let held = remote.put_blob_stream(id, total, start, body)?;
            Ok(json_resp(200, &json!({ "ok": true, "offset": held, "complete": held == total })))
        }
        ("GET", ["objects", "blob", id]) if is_stream_get(remote, id, req.range.as_deref()) => {
            let (start, end) = req.range.as_deref().and_then(parse_range).unwrap_or((0, None));
            let size = remote.stat(&[id.to_string()])?.get(*id).map_or(0, |f| f.size);
            if start > size || (start == size && size > 0) {
                return Ok(json_resp(
                    416,
                    &json!({ "ok": false, "code": "E_SYNC_OFFSET", "error": format!("E_SYNC_OFFSET: the blob has {size} bytes"), "details": { "offset": size, "asked": start } }),
                ));
            }
            let last = end.map_or(size, |e| (e + 1).min(size));
            let s = remote.get_blob_stream(id, start)?;
            let partial = req.range.is_some();
            Ok(Resp {
                status: if partial { 206 } else { 200 },
                ctype: "application/octet-stream",
                body: Body::Stream(Box::new(s.reader.take(last - start)), last - start),
                content_range: partial.then(|| format!("bytes {start}-{}/{size}", last.saturating_sub(1))),
            })
        }
        ("PUT", ["objects", kind, id]) => {
            let kind = Kind::parse(kind).ok_or_else(|| proto("unknown object kind"))?;
            let stored = remote.put(kind, id, &req.body)?;
            Ok(json_resp(200, &json!({ "ok": true, "stored": stored })))
        }
        ("GET", ["objects", kind, id]) => {
            let kind = Kind::parse(kind).ok_or_else(|| proto("unknown object kind"))?;
            Ok(Resp { status: 200, ctype: "application/octet-stream", body: Body::Bytes(remote.get(kind, id)?), content_range: None })
        }
        _ => Ok(json_resp(404, &json!({ "ok": false, "code": "E_SYNC_PROTOCOL", "error": "E_SYNC_PROTOCOL: unknown endpoint" }))),
    }
}

/// A file blob goes out as a stream when it is big, or when the client asks for a range of it.
fn is_stream_get(remote: &FileRemote, id: &str, range: Option<&str>) -> bool {
    let Ok(found) = remote.stat(&[id.to_string()]) else { return false };
    match found.get(id) {
        Some(f) if !f.chunked => range.and_then(parse_range).is_some() || f.size >= remote.limits().stream_min,
        _ => false,
    }
}

fn read_line(r: &mut impl BufRead) -> std::io::Result<Option<String>> {
    let mut buf = Vec::new();
    let n = r.by_ref().take(MAX_HEADER_LINE as u64 + 1).read_until(b'\n', &mut buf)?;
    if n == 0 {
        return Ok(None);
    }
    if buf.len() > MAX_HEADER_LINE {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "header line too long"));
    }
    Ok(Some(String::from_utf8_lossy(&buf).trim_end_matches(['\r', '\n']).to_string()))
}

/// One request. `Ok(None)`: the peer closed the connection. `Err`: a malformed or oversized request (the reply names it).
pub(crate) fn read_request(r: &mut BufReader<TcpStream>, max_blob: u64) -> Result<Option<Req>, Resp<'static>> {
    let bad = |m: &str| json_resp(400, &json!({ "ok": false, "code": "E_SYNC_PROTOCOL", "error": format!("E_SYNC_PROTOCOL: {m}") }));
    let line = match read_line(r) {
        Ok(Some(l)) if !l.is_empty() => l,
        Ok(_) => return Ok(None),
        Err(_) => return Ok(None),
    };
    let mut it = line.split(' ');
    let (Some(method), Some(path), Some(ver)) = (it.next(), it.next(), it.next()) else { return Err(bad("malformed request line")) };
    let mut len: Option<u64> = None;
    let (mut auth, mut keep_alive) = (None, ver == "HTTP/1.1");
    let (mut content_range, mut range) = (None, None);
    let (mut host, mut browser) = (None, false);
    let mut user_agent: Option<String> = None;
    for _ in 0..=MAX_HEADERS {
        let Ok(Some(h)) = read_line(r) else { return Err(bad("malformed headers")) };
        if h.is_empty() {
            // the protocol path: /v1/... here, /sync/{owner}/{project}/v1/... on a Hub
            let v1 = path.find("/v1/").map_or(path, |i| &path[i..]);
            let stream = method == "PUT" && v1.starts_with("/v1/uploads/");
            let cap = if stream {
                max_blob
            } else if v1.starts_with("/v1/objects/") {
                MAX_OBJECT
            } else {
                MAX_JSON
            };
            let n = len.unwrap_or(0);
            if n > cap {
                return Err(json_resp(
                    413,
                    &json!({ "ok": false, "code": "E_SYNC_LIMIT", "error": "E_SYNC_LIMIT: the body is over the limit" }),
                ));
            }
            if stream {
                let req = Req {
                    method: method.to_string(),
                    path: path.to_string(),
                    auth,
                    body: vec![],
                    keep_alive,
                    len: n,
                    stream,
                    content_range,
                    range,
                    host,
                    browser,
                    user_agent,
                };
                return Ok(Some(req));
            }
            let mut body = Vec::with_capacity(n.min(8 << 20) as usize);
            if r.by_ref().take(n).read_to_end(&mut body).is_err() || body.len() as u64 != n {
                return Err(bad("the body is shorter than its Content-Length"));
            }
            return Ok(Some(Req {
                method: method.to_string(),
                path: path.to_string(),
                auth,
                body,
                keep_alive,
                len: n,
                stream,
                content_range,
                range,
                host,
                browser,
                user_agent,
            }));
        }
        let Some((k, v)) = h.split_once(':') else { return Err(bad("malformed header")) };
        let v = v.trim();
        match k.trim().to_ascii_lowercase().as_str() {
            "content-length" => len = Some(v.parse().map_err(|_| bad("bad Content-Length"))?),
            "authorization" => auth = Some(v.to_string()),
            "content-range" => content_range = Some(v.to_string()),
            "range" => range = Some(v.to_string()),
            "host" if host.is_some() => return Err(bad("more than one Host header")),
            "host" => host = Some(v.to_string()),
            "origin" | "sec-fetch-site" | "sec-fetch-mode" => browser = true,
            "user-agent" => user_agent = Some(v.chars().take(200).collect()),
            "connection" => keep_alive = v.eq_ignore_ascii_case("keep-alive") || (keep_alive && !v.eq_ignore_ascii_case("close")),
            "transfer-encoding" => return Err(bad("chunked request bodies are not supported; send Content-Length")),
            _ => {}
        }
    }
    Err(bad("too many headers"))
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        206 => "Partial Content",
        301 => "Moved Permanently",
        302 => "Found",
        400 => "Bad Request",
        401 => "Unauthorized",
        402 => "Payment Required",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Payload Too Large",
        416 => "Range Not Satisfiable",
        422 => "Unprocessable Content",
        429 => "Too Many Requests",
        503 => "Service Unavailable",
        _ => "Internal Server Error",
    }
}

pub(crate) fn write_resp(s: &mut TcpStream, r: Resp<'_>, keep_alive: bool) -> std::io::Result<()> {
    write_resp_with(s, r, keep_alive, "")
}

/// `write_resp` with extra header lines (each ending in `\r\n`), for example `Retry-After`.
pub(crate) fn write_resp_with(s: &mut TcpStream, r: Resp<'_>, keep_alive: bool, extra: &str) -> std::io::Result<()> {
    let len = match &r.body {
        Body::Bytes(b) => b.len() as u64,
        Body::Stream(_, n) => *n,
    };
    let head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\n{}{extra}Connection: {}\r\n\r\n",
        r.status,
        reason(r.status),
        r.ctype,
        len,
        r.content_range.as_ref().map(|c| format!("Content-Range: {c}\r\n")).unwrap_or_default(),
        if keep_alive { "keep-alive" } else { "close" }
    );
    s.write_all(head.as_bytes())?;
    match r.body {
        Body::Bytes(b) => s.write_all(&b)?,
        Body::Stream(mut src, n) => {
            let mut buf = vec![0u8; STREAM_BLOCK];
            let mut left = n;
            while left > 0 {
                let want = buf.len().min(left as usize);
                let got = src.read(&mut buf[..want])?;
                if got == 0 {
                    return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "the blob ended before its size"));
                }
                s.write_all(&buf[..got])?;
                left -= got as u64;
            }
        }
    }
    s.flush()
}

fn authorized(req: &Req, token: Option<&str>) -> bool {
    let Some(t) = token else { return true };
    let want = format!("Bearer {t}");
    req.auth.as_deref().is_some_and(|a| blake3::hash(a.as_bytes()) == blake3::hash(want.as_bytes()))
}

/// Why a request is refused before anything else is looked at, if it is. Web pages never talk to a remote: a request
/// with `Origin` or `Sec-Fetch-*` is refused, so a page open in the user's browser cannot post to a store on loopback.
/// Without a token the server answers only its loopback name (`127.0.0.1`, `localhost` or `[::1]` with its port): a page
/// that re-points its own domain at 127.0.0.1 (DNS rebinding) sends that domain as Host.
fn refusal(req: &Req, token: Option<&str>, port: u16) -> Option<Resp<'static>> {
    let no =
        |status, code: &str, msg: &str| Some(json_resp(status, &json!({ "ok": false, "code": code, "error": format!("{code}: {msg}") })));
    if req.browser {
        return no(403, "E_REMOTE_AUTH", "a web page cannot use a Mosio remote");
    }
    if token.is_none() && !loopback_host(req.host.as_deref(), port) {
        return no(
            421,
            "E_REMOTE_AUTH",
            "this remote has no token and answers only on its loopback address (fix: use http://127.0.0.1:PORT, or start it with --token)",
        );
    }
    None
}

/// `127.0.0.1:<port>`, `localhost:<port>` or `[::1]:<port>`.
fn loopback_host(host: Option<&str>, port: u16) -> bool {
    host.is_some_and(|h| {
        let h = h.trim().to_ascii_lowercase();
        ["127.0.0.1", "localhost", "[::1]"].iter().any(|n| h == format!("{n}:{port}"))
    })
}

fn handle(stream: TcpStream, remote: &FileRemote, token: Option<&str>, port: u16) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(120)));
    let _ = stream.set_nodelay(true);
    let Ok(mut out) = stream.try_clone() else { return };
    let mut reader = BufReader::new(stream);
    let max_blob = remote.limits().max_blob;
    loop {
        let req = match read_request(&mut reader, max_blob) {
            Ok(Some(r)) => r,
            Ok(None) => return,
            Err(resp) => {
                let _ = write_resp(&mut out, resp, false);
                return;
            }
        };
        let mut keep = req.keep_alive;
        let resp = if let Some(r) = refusal(&req, token, port) {
            keep = false; // an upload body may be unread
            r
        } else if !authorized(&req, token) {
            keep = false; // an upload body may be unread
            json_resp(
                401,
                &json!({ "ok": false, "code": "E_REMOTE_AUTH", "error": "E_REMOTE_AUTH: this remote needs a bearer token (MOSIO_REMOTE_TOKEN)" }),
            )
        } else {
            let mut body = (&mut reader).take(if req.stream { req.len } else { 0 });
            let resp = route(remote, &req, &mut body, &[]).unwrap_or_else(|e| {
                keep = false; // the rest of an upload body, if any, is still on the connection
                error_resp(&e)
            });
            if req.stream && body.limit() > 0 {
                // an answer that came before the whole upload was read (a refusal, or a blob it already had): read the rest
                // when it is not too much, so a client that is still sending gets the answer and not a reset
                if body.limit() <= DRAIN_MAX {
                    let _ = std::io::copy(&mut body, &mut std::io::sink());
                } else {
                    keep = false;
                }
            }
            resp
        };
        if write_resp(&mut out, resp, keep).is_err() || !keep {
            return;
        }
    }
}

/// Serve `remote` on `listener` until `stop` is set. Each connection gets a thread.
pub fn serve_on(listener: TcpListener, remote: Arc<FileRemote>, token: Option<String>, stop: Arc<AtomicBool>) -> Result<()> {
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let active = Arc::new(AtomicUsize::new(0));
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((mut s, _)) => {
                let _ = s.set_nonblocking(false);
                if active.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                    active.fetch_sub(1, Ordering::SeqCst);
                    let _ = write_resp(
                        &mut s,
                        json_resp(
                            503,
                            &json!({ "ok": false, "code": "E_REMOTE_UNREACHABLE", "error": "E_REMOTE_UNREACHABLE: too many connections" }),
                        ),
                        false,
                    );
                    continue;
                }
                let (remote, token, active) = (remote.clone(), token.clone(), active.clone());
                std::thread::spawn(move || {
                    handle(s, &remote, token.as_deref(), port);
                    active.fetch_sub(1, Ordering::SeqCst);
                });
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(5)),
            Err(e) => bail!("E_REMOTE_UNREACHABLE: accepting a connection: {e}"),
        }
    }
    Ok(())
}

/// `mosio remote serve STORE --listen ADDR [--token T]`: blocks. Prints one JSON line when it is listening.
pub fn serve(store: &Path, listen: &str, token: Option<String>) -> Result<()> {
    let token = token.or_else(|| std::env::var("MOSIO_REMOTE_TOKEN").ok().filter(|t| !t.trim().is_empty()));
    let listener = TcpListener::bind(listen)
        .map_err(|e| crate::remote::sync_err("E_REMOTE_UNREACHABLE", format!("cannot listen on {listen}: {e}")))?;
    let addr = listener.local_addr()?;
    if !addr.ip().is_loopback() && token.is_none() {
        return Err(crate::remote::sync_err(
            "E_REMOTE_AUTH",
            format!(
                "{addr} is reachable from other machines: give --token (or MOSIO_REMOTE_TOKEN) so that not everyone can write to the store"
            ),
        ));
    }
    let remote = Arc::new(FileRemote::open(store, true)?.with_limits(crate::remote::Limits::from_env()?));
    println!("{}", json!({ "ok": true, "listening": addr.to_string(), "store": remote.dir(), "auth": token.is_some() }));
    let _ = std::io::stdout().flush();
    serve_on(listener, remote, token, Arc::new(AtomicBool::new(false)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// a server on loopback over a fresh store; the stop flag ends it
    fn start(token: Option<&str>) -> (String, Arc<AtomicBool>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let remote = Arc::new(FileRemote::open(&dir.path().join("store"), true).unwrap());
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let stop = Arc::new(AtomicBool::new(false));
        let (s2, tok) = (stop.clone(), token.map(String::from));
        std::thread::spawn(move || serve_on(l, remote, tok, s2).unwrap());
        (addr, stop, dir)
    }

    fn send(addr: &str, head: &str, body: &str) -> String {
        let mut c = TcpStream::connect(addr).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let req = format!("{head}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        c.write_all(req.as_bytes()).unwrap();
        let mut out = String::new();
        let _ = c.read_to_string(&mut out);
        out
    }

    #[test]
    fn without_a_token_only_the_loopback_name_is_answered_and_never_a_web_page() {
        let (addr, stop, _d) = start(None);
        let port = addr.rsplit(':').next().unwrap();
        let get = |host: &str| send(&addr, &format!("GET /v1/refs HTTP/1.1\r\nHost: {host}\r\n"), "");
        for ok in [addr.clone(), format!("localhost:{port}"), format!("[::1]:{port}")] {
            assert!(get(&ok).starts_with("HTTP/1.1 200"), "{ok}");
        }
        // DNS rebinding: the page's own name; and a request with no Host at all
        assert!(get(&format!("attacker.example:{port}")).starts_with("HTTP/1.1 421"));
        assert!(send(&addr, "GET /v1/refs HTTP/1.0\r\n", "").starts_with("HTTP/1.1 421"));
        // a page posting to 127.0.0.1 itself (no preflight for text/plain): it carries Origin / Sec-Fetch-*
        let post = |extra: &str| {
            send(
                &addr,
                &format!("POST /v1/refs HTTP/1.1\r\nHost: {addr}\r\nContent-Type: text/plain\r\n{extra}"),
                r#"{"ref":"main","new":"0123456789abcdef","force":true}"#,
            )
        };
        assert!(post("Origin: https://attacker.example\r\n").starts_with("HTTP/1.1 403"));
        assert!(post("Sec-Fetch-Site: cross-site\r\n").starts_with("HTTP/1.1 403"));
        assert!(post("Origin: null\r\n").starts_with("HTTP/1.1 403"));
        assert!(!post("").starts_with("HTTP/1.1 403"));
        stop.store(true, Ordering::SeqCst);
    }

    #[test]
    fn with_a_token_any_host_is_answered_behind_a_proxy() {
        let (addr, stop, _d) = start(Some("t0ken"));
        let get = |extra: &str| send(&addr, &format!("GET /v1/refs HTTP/1.1\r\nHost: store.example.com\r\n{extra}"), "");
        assert!(get("Authorization: Bearer t0ken\r\n").starts_with("HTTP/1.1 200"));
        assert!(get("").starts_with("HTTP/1.1 401"));
        assert!(get("Authorization: Bearer t0ken\r\nOrigin: https://attacker.example\r\n").starts_with("HTTP/1.1 403"));
        stop.store(true, Ordering::SeqCst);
    }
}
