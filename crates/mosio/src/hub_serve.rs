//! `mosio remote serve ROOT --hub`: many projects behind one server, with tokens scoped per user and per project.
//! Phase 0 of the hosted Hub (docs/design/HUB.md): the sync protocol of `remote_serve`, unchanged, per project under
//! `/sync/{owner}/{project}/v1/...`, each project a bare store in `ROOT/projects/{owner}/{project}`.
//!
//! `ROOT/access.json` (re-read when it changes, so tokens are granted and revoked without a restart):
//!
//! ```json
//! { "tokens": [ { "hash": "<blake3 hex of the token>", "user": "ana", "grants": { "acme/promo": "admin", "acme/*": "read" } } ],
//!   "quota_bytes": { "acme": 5368709120, "*": 1073741824 },
//!   "rate_per_minute": 600 }
//! ```
//!
//! Only token hashes are stored; `mosio remote hub-token ROOT --user U --grant OWNER/PROJECT=ROLE` makes a token,
//! stores its hash and prints the token once. Rules (HUB.md 4.1):
//! - a missing or unknown token is `401 E_REMOTE_AUTH`;
//! - a token that cannot read the project gets `404 E_HUB_NOT_FOUND`, so private names do not leak;
//! - reads (`GET`, and `negotiate`, `missing`, `stat`, `check`) need `read`; `PUT` and `POST refs` need `write`;
//!   `POST refs` with `force` needs `admin`; short of that is `403 E_HUB_FORBIDDEN`;
//! - an upload that would take the owner past its storage quota is `402 E_HUB_QUOTA` (`details: {used, limit}`);
//! - more requests per token than `rate_per_minute` is `429 E_HUB_RATE` with `Retry-After`.
//!
//! A project's store is created by the first request of a token that may write to it.

use crate::remote::{FileRemote, Limits, sync_err};
use crate::remote_serve::{DRAIN_MAX, MAX_CONNECTIONS, Req, error_resp, json_resp, read_request, route, write_resp, write_resp_with};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Read = 1,
    Write = 2,
    Admin = 3,
}

impl Role {
    fn parse(s: &str) -> Option<Role> {
        match s {
            "read" => Some(Role::Read),
            "write" => Some(Role::Write),
            "admin" => Some(Role::Admin),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
struct Token {
    user: String,
    /// `owner/project`, `owner/*` or `*`, and the role it gives
    grants: Vec<(String, Role)>,
}

#[derive(Debug, Default)]
struct Access {
    /// blake3 hex of the token -> its user and grants
    tokens: HashMap<String, Token>,
    /// owner (or `*`) -> bytes
    quota: HashMap<String, u64>,
    rate_per_minute: Option<u32>,
}

impl Access {
    fn parse(v: &Value) -> Result<Access> {
        let mut a = Access::default();
        for t in v["tokens"].as_array().into_iter().flatten() {
            let hash = t["hash"].as_str().filter(|h| is_hex64(h)).context("E_HUB_CONFIG: a token has no 64-hex \"hash\"")?;
            let user = t["user"].as_str().unwrap_or("").to_string();
            let mut grants = Vec::new();
            for (pat, role) in t["grants"].as_object().into_iter().flatten() {
                let role = role
                    .as_str()
                    .and_then(Role::parse)
                    .with_context(|| format!("E_HUB_CONFIG: grant {pat:?} has no read, write or admin role"))?;
                anyhow::ensure!(valid_pattern(pat), "E_HUB_CONFIG: grant {pat:?} is not owner/project, owner/* or *");
                grants.push((pat.clone(), role));
            }
            a.tokens.insert(hash.to_string(), Token { user, grants });
        }
        for (owner, n) in v["quota_bytes"].as_object().into_iter().flatten() {
            a.quota
                .insert(owner.clone(), n.as_u64().with_context(|| format!("E_HUB_CONFIG: quota of {owner:?} is not a number of bytes"))?);
        }
        a.rate_per_minute = v["rate_per_minute"].as_u64().map(|n| n.min(u32::MAX as u64) as u32);
        Ok(a)
    }

    fn quota_of(&self, owner: &str) -> Option<u64> {
        self.quota.get(owner).or_else(|| self.quota.get("*")).copied()
    }
}

pub(crate) struct Caller {
    hash: String,
    token: Token,
    cloud_owner: Option<String>,
}

impl Caller {
    pub(crate) fn user(&self) -> &str {
        &self.token.user
    }

    pub(crate) fn cloud_owner(&self) -> Option<&str> {
        self.cloud_owner.as_deref()
    }

    pub(crate) fn role(&self, owner: &str, project: &str) -> Option<Role> {
        let full = format!("{owner}/{project}");
        let any = format!("{owner}/*");
        self.token.grants.iter().filter(|(p, _)| p == &full || p == &any || p == "*").map(|(_, r)| *r).max()
    }
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// An owner or project name: lowercase letters, digits and `-`, 1 to 39 characters, not starting with `-`.
pub fn valid_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 39 && !s.starts_with('-') && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn valid_pattern(p: &str) -> bool {
    p == "*" || p.split_once('/').is_some_and(|(o, r)| valid_name(o) && (r == "*" || valid_name(r)))
}

fn token_hash(token: &str) -> String {
    blake3::hash(token.as_bytes()).to_hex().to_string()
}

/// The role a request needs: reads need `read`, writes `write`, a forced ref move `admin`.
fn needed(req: &Req, rest: &str) -> Role {
    let reading = req.method == "GET" || (req.method == "POST" && ["negotiate", "missing", "stat", "check"].contains(&rest));
    if reading {
        return Role::Read;
    }
    if req.method == "POST" && rest == "refs" {
        let force = serde_json::from_slice::<Value>(&req.body).ok().is_some_and(|v| v["force"] == true);
        return if force { Role::Admin } else { Role::Write };
    }
    Role::Write
}

/// `/sync/{owner}/{project}/v1/{rest}` -> (owner, project, rest).
fn split_path(path: &str) -> Option<(&str, &str, &str)> {
    let p = path.split('?').next()?.strip_prefix("/sync/")?;
    let mut it = p.splitn(4, '/');
    let (owner, project, v1, rest) = (it.next()?, it.next()?, it.next()?, it.next().unwrap_or(""));
    (v1 == "v1" && valid_name(owner) && valid_name(project)).then_some((owner, project, rest))
}

/// The page `GET /` answers: what a Hub is and how to use it from the CLI.
const HOME_PAGE: &str = include_str!("hub_home.html");

/// The home page with this server's own address in its commands: `https://{Host}`, or `http://` for this
/// machine and private networks (where `mosio remote serve` answers without TLS). A Host header that is not a
/// plain host name or address (with an optional port) is not echoed: the commands then say `<this address>`.
fn home_page(host: Option<&str>) -> String {
    let origin = host
        .filter(|h| valid_host(h))
        .map_or_else(|| "https://&lt;this address&gt;".to_string(), |h| format!("{}://{h}", if plain_http(h) { "http" } else { "https" }));
    HOME_PAGE.replace("{{ORIGIN}}", &origin)
}

fn valid_host(h: &str) -> bool {
    !h.is_empty()
        && h.len() <= 255
        && h.bytes().all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b))
        && !h.starts_with(['.', '-', ':'])
}

fn plain_http(h: &str) -> bool {
    let name = match h.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => h.rsplit_once(':').map_or(h, |(n, _)| n),
    };
    if name.eq_ignore_ascii_case("localhost") || name.ends_with(".localhost") || name.ends_with(".local") {
        return true;
    }
    match name.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_unspecified(),
        Ok(std::net::IpAddr::V6(ip)) => ip.is_loopback() || ip.is_unspecified() || (ip.segments()[0] & 0xfe00) == 0xfc00,
        Err(_) => false,
    }
}

struct Hub {
    root: PathBuf,
    /// the access file's stamp (mtime, size, inode) when it was read, and what it said
    access: Mutex<(Option<Stamp>, Arc<Access>)>,
    cloud: Option<crate::hub_cloud::CloudAccess>,
    stores: Mutex<HashMap<String, Arc<FileRemote>>>,
    /// owner -> bytes stored, counted once from the disk and then kept up to date by the uploads
    used: Mutex<HashMap<String, u64>>,
    /// token hash -> (window start, requests in it)
    rate: Mutex<HashMap<String, (Instant, u32)>>,
    limits: Limits,
    renders: Arc<crate::hub_render::Renders>,
    /// visitors of review links (`/review/{share}`): their rate windows and the comment writes
    review: crate::hub_review::Review,
    /// presigned uploads to S3-compatible storage, when `MOSIO_HUB_S3_*` is set
    presign: Option<Arc<crate::hub_presign::Presign>>,
}

impl Hub {
    /// A presigned-upload request (`uploads/{id}/presign|complete`, `jobs/{id}`) or the download of a big file kept in
    /// storage, answered with its extra header lines; `None` for the rest of the protocol, or when the Hub has no storage.
    fn presign_route(
        self: &Arc<Self>,
        req: &Req,
        remote: &Arc<FileRemote>,
        owner: &str,
        project: &str,
    ) -> Option<(crate::remote_serve::Resp<'static>, String)> {
        let p = self.presign.as_ref()?;
        let rest = req.path.strip_prefix("/v1/")?;
        let room = match self.access() {
            Ok(a) => a.quota_of(owner).map(|limit| limit.saturating_sub(self.used(owner))),
            Err(e) => return Some((error_resp(&e), String::new())),
        };
        let (hub, who) = (self.clone(), owner.to_string());
        let ctx = crate::hub_presign::Ctx { owner, project, remote: remote.clone(), room, added: Box::new(move |n| hub.add_used(&who, n)) };
        let out = p.route(&req.method, rest, &req.body, ctx)?;
        Some(match out {
            Ok(crate::hub_presign::Answer::Json(status, v)) => (json_resp(status, &v), String::new()),
            Ok(crate::hub_presign::Answer::Redirect(url)) => crate::remote_serve::redirect_resp(&url),
            Err(e) => (error_resp(&e), String::new()),
        })
    }

    fn caller(&self, req: &Req, access: &Access) -> Result<Option<Caller>> {
        let Some(raw) = req.auth.as_deref().and_then(|a| a.strip_prefix("Bearer ")).map(str::trim).filter(|t| !t.is_empty()) else {
            return Ok(None);
        };
        let hash = token_hash(raw);
        if let Some(token) = access.tokens.get(&hash) {
            return Ok(Some(Caller { hash, token: token.clone(), cloud_owner: None }));
        }
        let Some(cloud) = &self.cloud else { return Ok(None) };
        Ok(cloud.workspace(raw, &hash)?.map(|w| Caller {
            hash,
            token: Token { user: w.subject, grants: vec![(format!("{}/*", w.owner), if w.write { Role::Write } else { Role::Read })] },
            cloud_owner: Some(w.owner),
        }))
    }

    fn project_dir(&self, owner: &str, project: &str) -> PathBuf {
        self.root.join("projects").join(owner).join(project)
    }

    fn render_api(&self, req: &Req) -> Result<(crate::remote_serve::Resp<'static>, String)> {
        let caller = if req.path.starts_with("/api/v1/") {
            let access = self.access()?;
            let caller = self.caller(req, &access)?;
            if let (Some(caller), Some(per)) = (&caller, access.rate_per_minute)
                && let Some(wait) = self.over_rate(&caller.hash, per)
            {
                return Ok((
                    refuse(429, "E_HUB_RATE", &format!("too many requests; retry in {wait} s")),
                    format!("Retry-After: {wait}\r\n"),
                ));
            }
            caller
        } else {
            None
        };
        Ok(crate::hub_render::api(&self.renders, &self.root, caller.as_ref(), req)?
            .unwrap_or_else(|| (refuse(404, "E_HUB_NOT_FOUND", "no such path"), String::new())))
    }

    fn access(&self) -> Result<Arc<Access>> {
        let file = self.root.join("access.json");
        let stamp = std::fs::metadata(&file).ok().map(|m| stamp_of(&m));
        let mut g = self.access.lock().unwrap_or_else(|e| e.into_inner());
        if g.0 != stamp || stamp.is_none() {
            let a = match std::fs::read(&file) {
                Ok(b) => Access::parse(&serde_json::from_slice(&b).context("E_HUB_CONFIG: access.json is not JSON")?)?,
                Err(_) => Access::default(), // no file: nobody gets in
            };
            *g = (stamp, Arc::new(a));
        }
        Ok(g.1.clone())
    }

    fn store(&self, owner: &str, project: &str, create: bool) -> Result<Option<Arc<FileRemote>>> {
        let key = format!("{owner}/{project}");
        let mut g = self.stores.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(r) = g.get(&key) {
            return Ok(Some(r.clone()));
        }
        let dir = self.project_dir(owner, project);
        if !create && !dir.is_dir() {
            return Ok(None);
        }
        std::fs::create_dir_all(&dir)?;
        let r = Arc::new(FileRemote::open(&dir, true)?.with_limits(self.limits));
        g.insert(key, r.clone());
        Ok(Some(r))
    }

    /// One retention pass: renders and `ci-*` takes older than `max_age_secs`. Returns what went, for the log and tests.
    fn sweep(&self, max_age_secs: u64) -> Value {
        let renders = self.renders.expire(max_age_secs);
        let mut takes = Vec::new();
        for owner in std::fs::read_dir(self.root.join("projects")).into_iter().flatten().flatten() {
            for proj in std::fs::read_dir(owner.path()).into_iter().flatten().flatten() {
                let (o, p) = (owner.file_name().to_string_lossy().to_string(), proj.file_name().to_string_lossy().to_string());
                if !valid_name(&o) || !valid_name(&p) {
                    continue;
                }
                if let Ok(Some(store)) = self.store(&o, &p, false)
                    && let Ok(gone) = store.expire_heads("ci-", max_age_secs)
                {
                    takes.extend(gone.into_iter().map(|t| format!("{o}/{p}:{t}")));
                }
            }
        }
        let v = json!({ "expired_renders": renders, "expired_takes": takes });
        if !renders.is_empty() || !takes.is_empty() {
            eprintln!("{}", json!({ "hub": "retention", "result": v }));
        }
        v
    }

    fn used(&self, owner: &str) -> u64 {
        let mut g = self.used.lock().unwrap_or_else(|e| e.into_inner());
        *g.entry(owner.to_string()).or_insert_with(|| dir_size(&self.root.join("projects").join(owner)))
    }

    fn add_used(&self, owner: &str, n: u64) {
        let mut g = self.used.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(u) = g.get_mut(owner) {
            *u = u.saturating_add(n);
        }
    }

    /// `Some(seconds to wait)` when the token is over its rate.
    fn over_rate(&self, hash: &str, per_minute: u32) -> Option<u64> {
        let mut g = self.rate.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let e = g.entry(hash.to_string()).or_insert((now, 0));
        if now.duration_since(e.0) >= Duration::from_secs(60) {
            *e = (now, 0);
        }
        if e.1 >= per_minute {
            return Some(60u64.saturating_sub(now.duration_since(e.0).as_secs()).max(1));
        }
        e.1 += 1;
        None
    }
}

/// What identifies one version of the access file: a rewrite (temp file + rename) changes the inode even within the
/// same second, an edit in place changes the size or the mtime.
type Stamp = (Option<SystemTime>, u64, u64);

fn stamp_of(m: &std::fs::Metadata) -> Stamp {
    #[cfg(unix)]
    let ino = std::os::unix::fs::MetadataExt::ino(m);
    #[cfg(not(unix))]
    let ino = 0;
    (m.modified().ok(), m.len(), ino)
}

fn dir_size(dir: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
    rd.flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
            _ => 0,
        })
        .sum()
}

fn refuse(status: u16, code: &str, msg: &str) -> crate::remote_serve::Resp<'static> {
    json_resp(status, &json!({ "ok": false, "code": code, "error": format!("{code}: {msg}") }))
}

/// The bytes an upload will add: `Content-Length` of an object, the rest of the file for a streamed upload.
fn upload_bytes(req: &Req) -> u64 {
    if req.method != "PUT" {
        return 0;
    }
    req.content_range
        .as_deref()
        .and_then(|c| c.trim().strip_prefix("bytes ")?.split_once('/'))
        .and_then(|(range, total)| Some(total.parse::<u64>().ok()?.saturating_sub(range.split_once('-')?.0.parse().ok()?)))
        .unwrap_or(req.len)
}

/// What kind of request this is, for the log: never names, ids or tokens.
fn route_class(method: &str, path: &str) -> String {
    let path = path.split('?').next().unwrap_or("");
    let lower = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_lowercase());
    let class = if matches!(path, "/" | "/index.html") {
        "home".to_string()
    } else if path.starts_with("/review/") || path.starts_with("/r/") {
        "review".to_string()
    } else if path.starts_with("/v/") {
        "video".to_string()
    } else if let Some(api) = path.strip_prefix("/api/v1/") {
        let segs: Vec<&str> = api.split('/').collect();
        match segs.as_slice() {
            ["projects", _, _, "renders"] => "api:renders.create".into(),
            ["renders", _, "video"] => "api:renders.video".into(),
            ["renders", _, _] => "api:renders.comments".into(),
            ["renders", _] => "api:render".into(),
            [first, ..] if lower(first) => format!("api:{first}"),
            _ => "api:other".into(),
        }
    } else if let Some(i) = path.find("/v1/") {
        let mut segs = path[i + 4..].split('/');
        match (segs.next(), segs.next()) {
            (Some("objects"), Some(kind)) if crate::remote::Kind::parse(kind).is_some() => format!("sync:objects.{kind}"),
            (Some(first), _) if lower(first) => format!("sync:{first}"),
            _ => "sync:other".into(),
        }
    } else {
        "other".to_string()
    };
    format!("{} {class}", method.chars().filter(char::is_ascii_uppercase).take(7).collect::<String>())
}

/// One JSON line per request on stderr (`MOSIO_HUB_LOG=off` turns it off): the route class, status, bytes in and out,
/// milliseconds and user agent, so the operator sees which requests are long and which clients still use an old path.
/// Tokens, paths and addresses are left out.
fn log_request(req: &Req, class: &str, status: u16, bytes_out: u64, started: Instant) {
    if std::env::var("MOSIO_HUB_LOG").is_ok_and(|v| v == "off") {
        return;
    }
    let at = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let line = json!({
        "at": at,
        "route": class,
        "status": status,
        "in": req.len,
        "out": bytes_out,
        "ms": u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        "ua": req.user_agent.as_deref().unwrap_or(""),
    });
    eprintln!("{line}");
}

fn body_len(r: &crate::remote_serve::Resp<'_>) -> u64 {
    match &r.body {
        crate::remote_serve::Body::Bytes(b) => b.len() as u64,
        crate::remote_serve::Body::Stream(_, n) => *n,
    }
}

fn handle(stream: TcpStream, hub: &Arc<Hub>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(120)));
    let _ = stream.set_nodelay(true);
    let Ok(mut out) = stream.try_clone() else { return };
    let peer = stream.peer_addr().map_or(std::net::IpAddr::from([0, 0, 0, 0]), |a| a.ip());
    let mut reader = BufReader::new(stream);
    loop {
        let mut req = match read_request(&mut reader, hub.limits.max_blob) {
            Ok(Some(r)) => r,
            Ok(None) => return,
            Err(resp) => {
                let _ = write_resp(&mut out, resp, false);
                return;
            }
        };
        let keep = req.keep_alive;
        let started = Instant::now();
        let class = route_class(&req.method, &req.path);
        // the home page: what this server is and how to use it (a browser that opens the address gets a page, not an error)
        if req.method == "GET" && matches!(req.path.split('?').next(), Some("/" | "/index.html")) {
            let resp = crate::remote_serve::Resp {
                status: 200,
                ctype: "text/html; charset=utf-8",
                body: crate::remote_serve::Body::Bytes(home_page(req.host.as_deref()).into_bytes()),
                content_range: None,
            };
            let extra = "Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n";
            let (status, n) = (resp.status, body_len(&resp));
            let sent = write_resp_with(&mut out, resp, keep, extra);
            log_request(&req, &class, status, n, started);
            if sent.is_err() || !keep {
                return;
            }
            continue;
        }
        // review links: no token, the share id is the capability
        if req.path.starts_with("/review/") || req.path.starts_with("/r/") {
            let (resp, extra) = crate::hub_review::handle(&hub.review, &hub.renders, &req, peer);
            let (status, n) = (resp.status, body_len(&resp));
            let sent = write_resp_with(&mut out, resp, keep, &extra);
            log_request(&req, &class, status, n, started);
            if sent.is_err() || !keep {
                return;
            }
            continue;
        }
        // the render API and public video links; everything else is the sync protocol
        if req.path.starts_with("/api/") || req.path.starts_with("/v/") {
            let (resp, extra) = hub.render_api(&req).unwrap_or_else(|e| (error_resp(&e), String::new()));
            let (status, n) = (resp.status, body_len(&resp));
            let sent = write_resp_with(&mut out, resp, keep, &extra);
            log_request(&req, &class, status, n, started);
            if sent.is_err() || !keep {
                return;
            }
            continue;
        }
        let gate = authorize(hub, &mut req);
        let ok = match gate {
            Err(e) => {
                let resp = error_resp(&e);
                let (status, n) = (resp.status, body_len(&resp));
                let _ = write_resp(&mut out, resp, false); // an upload body may be unread
                log_request(&req, &class, status, n, started);
                false
            }
            Ok(Gate::Refuse(r, wait)) => {
                let extra = wait.map(|w| format!("Retry-After: {w}\r\n")).unwrap_or_default();
                let (status, n) = (r.status, body_len(&r));
                let _ = write_resp_with(&mut out, r, false, &extra);
                log_request(&req, &class, status, n, started);
                false
            }
            Ok(Gate::Pass(remote, owner, project)) => {
                let mut keep = keep;
                if let Some((resp, extra)) = hub.presign_route(&req, &remote, &owner, &project) {
                    let (status, n) = (resp.status, body_len(&resp));
                    let sent = write_resp_with(&mut out, resp, keep, &extra).is_ok();
                    log_request(&req, &class, status, n, started);
                    if !sent || !keep {
                        return;
                    }
                    continue;
                }
                let features: &[&str] = if hub.presign.is_some() { &["presign"] } else { &[] };
                let mut body = (&mut reader).take(if req.stream { req.len } else { 0 });
                let resp = route(&remote, &req, &mut body, features).unwrap_or_else(|e| {
                    keep = false;
                    error_resp(&e)
                });
                if resp.status == 200 && req.method == "PUT" {
                    hub.add_used(&owner, upload_bytes(&req));
                }
                if req.stream && body.limit() > 0 {
                    if body.limit() <= DRAIN_MAX {
                        let _ = std::io::copy(&mut body, &mut std::io::sink());
                    } else {
                        keep = false;
                    }
                }
                let (status, n) = (resp.status, body_len(&resp));
                let sent = write_resp(&mut out, resp, keep).is_ok();
                log_request(&req, &class, status, n, started);
                sent && keep
            }
        };
        if !ok {
            return;
        }
    }
}

enum Gate {
    /// the project's store, its owner and its name
    Pass(Arc<FileRemote>, String, String),
    /// the refusal, and the `Retry-After` seconds of a rate limit
    Refuse(crate::remote_serve::Resp<'static>, Option<u64>),
}

/// Resolve the project, check the token, its role, the rate and the quota; on success the request path is rewritten
/// to the protocol path (`/v1/...`) `route` serves.
fn authorize(hub: &Hub, req: &mut Req) -> Result<Gate> {
    let path = req.path.clone();
    let Some((owner, project, rest)) = split_path(&path) else {
        return Ok(Gate::Refuse(refuse(404, "E_HUB_NOT_FOUND", "not a project path: /sync/{owner}/{project}/v1/..."), None));
    };
    let access = hub.access()?;
    let Some(caller) = hub.caller(req, &access)? else {
        return Ok(Gate::Refuse(refuse(401, "E_REMOTE_AUTH", "this Hub needs a valid token (mosio login, or MOSIO_REMOTE_TOKEN)"), None));
    };
    if let Some(per) = access.rate_per_minute
        && let Some(wait) = hub.over_rate(&caller.hash, per)
    {
        return Ok(Gate::Refuse(refuse(429, "E_HUB_RATE", &format!("too many requests; retry in {wait} s")), Some(wait)));
    }
    let not_found = || Gate::Refuse(refuse(404, "E_HUB_NOT_FOUND", &format!("there is no project {owner}/{project} you can read")), None);
    let Some(role) = caller.role(owner, project) else { return Ok(not_found()) };
    let need = needed(req, rest.split('/').next().unwrap_or(""));
    if role < need {
        let msg = format!("this token can {role:?} {owner}/{project}; this request needs {need:?}").to_lowercase();
        return Ok(Gate::Refuse(refuse(403, "E_HUB_FORBIDDEN", &msg), None));
    }
    let adds = upload_bytes(req);
    if adds > 0
        && let Some(limit) = access.quota_of(owner)
    {
        let used = hub.used(owner);
        if used.saturating_add(adds) > limit {
            let v = json!({ "ok": false, "code": "E_HUB_QUOTA",
                "error": format!("E_HUB_QUOTA: {owner} has {used} of {limit} bytes stored; this upload needs {adds} more"),
                "details": { "owner": owner, "used": used, "limit": limit, "needed": adds } });
            return Ok(Gate::Refuse(json_resp(402, &v), None));
        }
    }
    // a token that may write creates the project with its first request (a push starts by reading the refs); for anyone
    // else a project that does not exist is the same 404 as one they cannot read
    let Some(remote) = hub.store(owner, project, role >= Role::Write)? else { return Ok(not_found()) };
    // the reflog names the token's user, not what the client says
    if req.method == "POST"
        && rest == "refs"
        && let Ok(mut v) = serde_json::from_slice::<Value>(&req.body)
    {
        v["who"] = json!(format!("hub:{}", caller.user()));
        req.body = serde_json::to_vec(&v)?;
    }
    req.path = format!("/v1/{rest}");
    Ok(Gate::Pass(remote, owner.to_string(), project.to_string()))
}

/// Serve the Hub in `root` on `listener` until `stop` is set.
pub fn serve_on(listener: TcpListener, root: &Path, stop: Arc<AtomicBool>) -> Result<()> {
    let issuer = std::env::var("MOSIO_HUB_CLOUD_ISSUER").ok();
    serve_full(listener, root, stop, issuer.as_deref(), crate::hub_presign::S3::from_env()?)
}

#[cfg(test)]
fn serve_with_cloud(listener: TcpListener, root: &Path, stop: Arc<AtomicBool>, issuer: Option<&str>) -> Result<()> {
    serve_full(listener, root, stop, issuer, None)
}

fn serve_full(
    listener: TcpListener,
    root: &Path,
    stop: Arc<AtomicBool>,
    issuer: Option<&str>,
    s3: Option<crate::hub_presign::S3>,
) -> Result<()> {
    let renders =
        crate::hub_render::Renders::start(root, std::env::var("MOSIO_HUB_RENDER_WORKERS").ok().and_then(|n| n.parse().ok()).unwrap_or(1))?;
    if let Some(s) = &s3 {
        renders.set_storage(s.clone());
    }
    let presign = s3.map(|s| crate::hub_presign::Presign::new(s, root)).transpose()?.map(Arc::new);
    let hub = Arc::new(Hub {
        root: root.to_path_buf(),
        access: Mutex::new((None, Arc::new(Access::default()))),
        cloud: issuer.map(crate::hub_cloud::CloudAccess::new).transpose()?,
        stores: Mutex::new(HashMap::new()),
        used: Mutex::new(HashMap::new()),
        rate: Mutex::new(HashMap::new()),
        limits: Limits::from_env()?,
        review: crate::hub_review::Review::new(crate::hub_review::Limits::from_env()),
        renders,
        presign,
    });
    hub.access()?; // a broken access.json fails at start, not on the first request
    // retention: finished renders and throwaway ci-* takes go after MOSIO_HUB_RENDER_TTL_DAYS (default 14; 0 keeps them)
    let ttl_days: u64 = std::env::var("MOSIO_HUB_RENDER_TTL_DAYS").ok().and_then(|d| d.parse().ok()).unwrap_or(14);
    if ttl_days > 0 {
        let (h, s2) = (hub.clone(), stop.clone());
        std::thread::spawn(move || {
            while !s2.load(Ordering::SeqCst) {
                h.sweep(ttl_days * 86_400);
                for _ in 0..3600 {
                    if s2.load(Ordering::SeqCst) {
                        return;
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        });
    }
    listener.set_nonblocking(true)?;
    let active = Arc::new(AtomicUsize::new(0));
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((mut s, _)) => {
                let _ = s.set_nonblocking(false);
                if active.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                    active.fetch_sub(1, Ordering::SeqCst);
                    let _ =
                        write_resp_with(&mut s, refuse(503, "E_REMOTE_UNREACHABLE", "too many connections"), false, "Retry-After: 1\r\n");
                    continue;
                }
                let (hub, active) = (hub.clone(), active.clone());
                std::thread::spawn(move || {
                    handle(s, &hub);
                    active.fetch_sub(1, Ordering::SeqCst);
                });
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(5)),
            Err(e) => bail!("E_REMOTE_UNREACHABLE: accepting a connection: {e}"),
        }
    }
    Ok(())
}

/// `mosio remote serve ROOT --hub --listen ADDR`: blocks. Prints one JSON line when it is listening.
pub fn serve(root: &Path, listen: &str) -> Result<()> {
    std::fs::create_dir_all(root.join("projects"))?;
    let listener = TcpListener::bind(listen).map_err(|e| sync_err("E_REMOTE_UNREACHABLE", format!("cannot listen on {listen}: {e}")))?;
    let addr = listener.local_addr()?;
    println!("{}", json!({ "ok": true, "listening": addr.to_string(), "hub": root, "access": root.join("access.json") }));
    let _ = std::io::stdout().flush();
    serve_on(listener, root, Arc::new(AtomicBool::new(false)))
}

/// `mosio remote hub-token ROOT --user U --grant OWNER/PROJECT=ROLE...`: a new random token for `U`, its hash added to
/// `ROOT/access.json` (written atomically, mode 600). The token is in the result once and is not stored.
pub fn new_token(root: &Path, user: &str, grants: &[String]) -> Result<Value> {
    anyhow::ensure!(valid_name(user), "E_HUB_CONFIG: user {user:?} must be lowercase letters, digits and -");
    anyhow::ensure!(!grants.is_empty(), "E_HUB_CONFIG: give at least one --grant OWNER/PROJECT=read|write|admin");
    let mut g = serde_json::Map::new();
    for x in grants {
        let (pat, role) = x.split_once('=').with_context(|| format!("E_HUB_CONFIG: {x:?} is not OWNER/PROJECT=ROLE"))?;
        anyhow::ensure!(valid_pattern(pat), "E_HUB_CONFIG: {pat:?} is not owner/project, owner/* or *");
        anyhow::ensure!(Role::parse(role).is_some(), "E_HUB_CONFIG: role {role:?} is not read, write or admin");
        g.insert(pat.to_string(), json!(role));
    }
    std::fs::create_dir_all(root)?;
    let file = root.join("access.json");
    let mut v: Value = match std::fs::read(&file) {
        Ok(b) => serde_json::from_slice(&b).context("E_HUB_CONFIG: access.json is not JSON")?,
        Err(_) => json!({ "tokens": [] }),
    };
    let mut raw = [0u8; 32];
    crate::platform::fill_random(&mut raw).map_err(|e| anyhow::anyhow!("E_INTERNAL: no randomness: {e}"))?;
    let token = format!("mhub_{}", raw.iter().map(|b| format!("{b:02x}")).collect::<String>());
    let hash = token_hash(&token);
    v["tokens"]
        .as_array_mut()
        .context("E_HUB_CONFIG: access.json \"tokens\" is not a list")?
        .push(json!({ "hash": hash, "user": user, "grants": g }));
    Access::parse(&v)?; // the file stays valid
    let tmp = root.join(".access.json.tmp");
    {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        let mut f = opts.open(&tmp)?;
        f.write_all(serde_json::to_string_pretty(&v)?.as_bytes())?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, &file)?;
    Ok(json!({ "ok": true, "user": user, "grants": g, "token": token, "hash": hash,
        "note": "the token is shown once and only its hash is stored; give it to the user (MOSIO_REMOTE_TOKEN or the credentials file)" }))
}

#[cfg(test)]
mod projects_tests;

#[cfg(test)]
mod presign_tests;

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) struct Running {
        pub(super) url: String,
        pub(super) root: tempfile::TempDir,
        pub(super) stop: Arc<AtomicBool>,
        th: Option<std::thread::JoinHandle<()>>,
    }

    impl Drop for Running {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(t) = self.th.take() {
                let _ = t.join();
            }
        }
    }

    fn start(extra: Value) -> Running {
        start_in(tempfile::tempdir().unwrap(), extra)
    }

    pub(super) fn start_in(root: tempfile::TempDir, extra: Value) -> Running {
        start_with_issuer(root, extra, None)
    }

    pub(super) fn start_with_issuer(root: tempfile::TempDir, extra: Value, issuer: Option<String>) -> Running {
        let mut v = json!({ "tokens": [] });
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        std::fs::write(root.path().join("access.json"), v.to_string()).unwrap();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let stop = Arc::new(AtomicBool::new(false));
        let (r, s2) = (root.path().to_path_buf(), stop.clone());
        let th = std::thread::spawn(move || serve_with_cloud(l, &r, s2, issuer.as_deref()).unwrap());
        Running { url, root, stop, th: Some(th) }
    }

    pub(super) fn token(h: &Running, user: &str, grants: &[&str]) -> String {
        let g: Vec<String> = grants.iter().map(|x| x.to_string()).collect();
        new_token(h.root.path(), user, &g).unwrap()["token"].as_str().unwrap().to_string()
    }

    fn remote(h: &Running, project: &str, tok: Option<&str>) -> crate::remote::HttpRemote {
        crate::remote::HttpRemote::with_token(&format!("{}/sync/{project}", h.url), tok.map(String::from)).unwrap()
    }

    fn code(e: &anyhow::Error) -> String {
        e.downcast_ref::<crate::remote::SyncError>().map(|s| s.code.clone()).unwrap_or_else(|| format!("{e:#}"))
    }

    #[test]
    fn cloud_tokens_are_workspace_scoped_and_legacy_tokens_still_work() {
        use crate::remote::{Kind, Remote};
        let verifier = TcpListener::bind("127.0.0.1:0").unwrap();
        let issuer = format!("http://{}/api/auth", verifier.local_addr().unwrap());
        // renders already on the Hub, one per workspace (the owner is derived from the issuer and the workspace id)
        let root = tempfile::tempdir().unwrap();
        let ws_owner = |ws: &str| format!("cloud-{}", &blake3::hash(format!("{issuer}\0{ws}").as_bytes()).to_hex().as_str()[..32]);
        let now = SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        job_file(root.path(), "00000000000000e1", &format!("{}/promo", ws_owner("workspace-1")), now, "done", &"1".repeat(32));
        job_file(root.path(), "00000000000000e2", &format!("{}/promo", ws_owner("workspace-2")), now, "done", &"2".repeat(32));
        let h = start_with_issuer(root, json!({}), Some(issuer));
        let stop = h.stop.clone();
        let requests = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = requests.clone();
        verifier.set_nonblocking(true).unwrap();
        let worker = std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                let Ok((mut stream, _)) = verifier.accept() else {
                    std::thread::sleep(Duration::from_millis(2));
                    continue;
                };
                // macOS (BSD) hands out accepted sockets with the listener's O_NONBLOCK; Linux does not
                let _ = stream.set_nonblocking(false);
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let Ok(Some(req)) = read_request(&mut reader, 8192) else { continue };
                count.fetch_add(1, Ordering::Relaxed);
                let expires_at = SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() + 60;
                let reply = match (req.path.as_str(), req.auth.as_deref()) {
                    ("/api/auth/hub-access", Some("Bearer cloud.workspace.writer")) => json_resp(
                        200,
                        &json!({ "workspace_id": "workspace-1", "subject": "member-1", "write": true, "expires_at": expires_at }),
                    ),
                    ("/api/auth/hub-access", Some("Bearer cloud.workspace.reader")) => json_resp(
                        200,
                        &json!({ "workspace_id": "workspace-1", "subject": "member-2", "write": false, "expires_at": expires_at }),
                    ),
                    ("/api/auth/hub-access", Some("Bearer cloud.other.writer")) => json_resp(
                        200,
                        &json!({ "workspace_id": "workspace-2", "subject": "member-3", "write": true, "expires_at": expires_at }),
                    ),
                    _ => json_resp(401, &json!({ "error": "unauthorized" })),
                };
                let _ = write_resp(&mut stream, reply, false);
            }
        });
        let http = crate::login::Http::new();
        let me = format!("{}/api/v1/me", h.url);
        let (status, who) = http.json("GET", &me, "cloud.workspace.writer", None).unwrap();
        assert_eq!(status, 200);
        let owner = who["owner"].as_str().unwrap();
        assert!(valid_name(owner) && owner.starts_with("cloud-"));
        assert_eq!(who["user"], "member-1");
        let project = format!("{owner}/promo");
        let id = blake3::hash(b"qa").to_hex().to_string();
        let writer = remote(&h, &project, Some("cloud.workspace.writer"));
        let reader = remote(&h, &project, Some("cloud.workspace.reader"));
        assert!(writer.put(Kind::Blob, &id, b"qa").unwrap());
        assert_eq!(reader.get(Kind::Blob, &id).unwrap(), b"qa");
        assert_eq!(code(&reader.put(Kind::Blob, &id, b"qa").unwrap_err()), "E_HUB_FORBIDDEN");
        assert_eq!(code(&reader.cas_ref("main", None, "0123456789abcdef", false, "x").unwrap_err()), "E_HUB_FORBIDDEN");
        assert_eq!(code(&writer.cas_ref("main", None, "0123456789abcdef", true, "x").unwrap_err()), "E_HUB_FORBIDDEN");

        let (status, other) = http.json("GET", &me, "cloud.other.writer", None).unwrap();
        assert_eq!(status, 200);
        let other_owner = other["owner"].as_str().unwrap();
        assert_ne!(other_owner, owner);
        let other_project = format!("{other_owner}/promo");
        assert!(remote(&h, &other_project, Some("cloud.other.writer")).put(Kind::Blob, &id, b"qa").unwrap());
        let cross = remote(&h, &other_project, Some("cloud.workspace.writer"));
        assert_eq!(code(&cross.get(Kind::Blob, &id).unwrap_err()), "E_HUB_NOT_FOUND");
        assert_eq!(code(&cross.put(Kind::Blob, &id, b"qa").unwrap_err()), "E_HUB_NOT_FOUND");
        assert_eq!(requests.load(Ordering::Relaxed), 3, "one introspection per valid bearer");

        assert_eq!(code(&remote(&h, &project, Some("cloud.workspace.invalid")).refs().unwrap_err()), "E_REMOTE_AUTH");
        let legacy = token(&h, "legacy", &["acme/promo=write"]);
        assert!(remote(&h, "acme/promo", Some(&legacy)).put(Kind::Blob, &id, b"qa").unwrap());
        assert_eq!(http.json("GET", &me, &legacy, None).unwrap().1, json!({ "ok": true, "user": "legacy", "owner": null }));
        assert_eq!(requests.load(Ordering::Relaxed), 4, "legacy grants stay local");
        // the render list: a workspace's bearers (a read-only one too) see its renders, nobody else's
        let list = format!("{}/api/v1/renders", h.url);
        for (tok, want) in [
            ("cloud.workspace.writer", "00000000000000e1"),
            ("cloud.workspace.reader", "00000000000000e1"),
            ("cloud.other.writer", "00000000000000e2"),
        ] {
            let (status, v) = get_json(&list, Some(tok));
            assert_eq!((status, ids(&v)), (200, vec![want.to_string()]), "{tok}");
        }
        assert_eq!(ids(&get_json(&list, Some(&legacy)).1).len(), 0);
        drop(h);
        worker.join().unwrap();
    }

    #[test]
    fn roles_decide_who_reads_writes_and_forces_and_private_names_do_not_leak() {
        use crate::remote::{Kind, Remote};
        let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
        let h = start(json!({}));
        let admin = token(&h, "ana", &["acme/promo=admin"]);
        let writer = token(&h, "budi", &["acme/promo=write"]);
        let reader = token(&h, "citra", &["acme/*=read"]);
        let data = b"one file";
        let id = blake3::hash(data).to_hex().to_string();
        // no token, or one the Hub does not know: 401
        assert_eq!(code(&remote(&h, "acme/promo", None).refs().unwrap_err()), "E_REMOTE_AUTH");
        assert_eq!(code(&remote(&h, "acme/promo", Some("mhub_nope")).refs().unwrap_err()), "E_REMOTE_AUTH");
        // a project the token cannot read, existing or not: the same 404
        assert_eq!(code(&remote(&h, "beta/secret", Some(&admin)).refs().unwrap_err()), "E_HUB_NOT_FOUND");
        assert_eq!(code(&remote(&h, "acme/nothing", Some(&reader)).refs().unwrap_err()), "E_HUB_NOT_FOUND");
        // a reader cannot write; a writer creates the project with its first write
        assert_eq!(code(&remote(&h, "acme/promo", Some(&reader)).put(Kind::Blob, &id, data).unwrap_err()), "E_HUB_FORBIDDEN");
        assert!(remote(&h, "acme/promo", Some(&writer)).put(Kind::Blob, &id, data).unwrap());
        assert_eq!(remote(&h, "acme/promo", Some(&reader)).get(Kind::Blob, &id).unwrap(), data);
        assert!(remote(&h, "acme/promo", Some(&reader)).refs().unwrap().is_empty());
        // the store rules still hold behind the Hub
        assert_eq!(code(&remote(&h, "acme/promo", Some(&writer)).put(Kind::Blob, &id, b"other").unwrap_err()), "E_SYNC_HASH");
        // limits are published per project
        assert!(remote(&h, "acme/promo", Some(&reader)).server_limits().unwrap().is_some());
        // a forced ref move needs admin (the store answers for the rest: here the revision does not exist)
        let w = remote(&h, "acme/promo", Some(&writer));
        assert_eq!(code(&w.cas_ref("main", None, "0123456789abcdef", true, "x").unwrap_err()), "E_HUB_FORBIDDEN");
        assert_eq!(code(&w.cas_ref("main", None, "0123456789abcdef", false, "x").unwrap_err()), "E_SYNC_MISSING");
        let a = remote(&h, "acme/promo", Some(&admin));
        assert_eq!(code(&a.cas_ref("main", None, "0123456789abcdef", true, "x").unwrap_err()), "E_SYNC_MISSING");
        // the projects live apart: acme/promo's file is not in acme/other
        let other = remote(&h, "acme/other", Some(&token(&h, "dewi", &["acme/other=write"])));
        assert!(other.put(Kind::Blob, blake3::hash(b"x").to_hex().as_ref(), b"x").unwrap()); // created by its first write
        assert!(other.stat(std::slice::from_ref(&id)).unwrap().is_empty());
        // a revoked token (access.json changed) is refused at once, without a restart
        std::fs::write(h.root.path().join("access.json"), json!({ "tokens": [] }).to_string()).unwrap();
        assert_eq!(code(&remote(&h, "acme/promo", Some(&admin)).refs().unwrap_err()), "E_REMOTE_AUTH");
    }

    #[test]
    fn an_owner_over_its_quota_gets_402_with_the_numbers() {
        use crate::remote::{Kind, Remote};
        let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
        let h = start(json!({ "quota_bytes": { "acme": 100 } }));
        let w = token(&h, "ana", &["acme/*=write"]);
        let r = remote(&h, "acme/promo", Some(&w));
        let small = b"forty bytes of data....................";
        assert!(r.put(Kind::Blob, blake3::hash(small).to_hex().as_ref(), small).unwrap());
        let big = vec![7u8; 200];
        let e = r.put(Kind::Blob, blake3::hash(&big).to_hex().as_ref(), &big).unwrap_err();
        assert_eq!(code(&e), "E_HUB_QUOTA", "{e:#}");
        let d = e.downcast_ref::<crate::remote::SyncError>().unwrap().details.clone().unwrap();
        assert_eq!((d["limit"].as_u64(), d["needed"].as_u64()), (Some(100), Some(200)), "{d}");
        assert!(d["used"].as_u64().unwrap() >= small.len() as u64, "{d}");
        // another owner has no quota set: no limit
        let other = remote(&h, "beta/x", Some(&token(&h, "budi", &["beta/x=write"])));
        assert!(other.put(Kind::Blob, blake3::hash(&big).to_hex().as_ref(), &big).unwrap());
    }

    #[test]
    fn a_token_over_its_rate_gets_429_with_retry_after() {
        let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
        let h = start(json!({ "rate_per_minute": 2 }));
        let t = token(&h, "ana", &["acme/promo=write"]);
        let agent: ureq::Agent = mosio_telemetry::net::agent_config().http_status_as_error(false).build().into();
        let get =
            || agent.get(&format!("{}/sync/acme/promo/v1/limits", h.url)).header("Authorization", format!("Bearer {t}")).call().unwrap();
        assert_eq!(get().status().as_u16(), 200, "a writer's first request creates the project");
        assert_eq!(get().status().as_u16(), 200);
        let r = get();
        assert_eq!(r.status().as_u16(), 429);
        let wait: u64 = r.headers().get("retry-after").unwrap().to_str().unwrap().parse().unwrap();
        assert!((1..=60).contains(&wait), "{wait}");
    }

    /// A finished render job on disk (what a Hub that rendered would hold), loaded by the Hub at start.
    fn done_job(root: &Path, id: &str, share: &str) {
        // finished now: an old job would be expired by the Hub's retention pass at start
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        job_file(root, id, "acme/promo", now, "done", share);
    }

    /// A job of `owner/project` created at `at`, in `state` (done or failed), with a video when done.
    fn job_file(root: &Path, id: &str, project: &str, at: u64, state: &str, share: &str) {
        let d = root.join("renders").join(id);
        std::fs::create_dir_all(&d).unwrap();
        let (owner, project) = project.split_once('/').unwrap();
        let job = json!({ "id": id, "owner": owner, "project": project, "revision": "0123456789abcdef", "priority": "preview",
            "state": state, "requested_by": "ana", "created_at": at, "finished_at": at, "share": share, "frames": 90, "fps": 30.0 });
        std::fs::write(d.join("job.json"), job.to_string()).unwrap();
        if state == "done" {
            std::fs::write(d.join("video.mp4"), (0..=255u8).cycle().take(1000).collect::<Vec<u8>>()).unwrap();
        }
    }

    pub(super) fn get_json(url: &str, tok: Option<&str>) -> (u16, Value) {
        let agent: ureq::Agent = mosio_telemetry::net::agent_config().http_status_as_error(false).build().into();
        let mut r = agent.get(url);
        if let Some(t) = tok {
            r = r.header("Authorization", format!("Bearer {t}"));
        }
        let mut res = r.call().unwrap();
        let status = res.status().as_u16();
        (status, serde_json::from_str(&res.body_mut().read_to_string().unwrap()).unwrap_or(Value::Null))
    }

    fn ids(v: &Value) -> Vec<String> {
        v["items"].as_array().unwrap().iter().map(|j| j["id"].as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn the_render_list_shows_what_the_token_reads_newest_first_in_pages() {
        let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
        let root = tempfile::tempdir().unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let share = |n: u8| format!("{:032x}", n);
        job_file(root.path(), "00000000000000a1", "acme/promo", now - 30, "done", &share(1));
        job_file(root.path(), "00000000000000a2", "acme/promo", now - 20, "failed", &share(2));
        // the same second: the id breaks the tie
        job_file(root.path(), "00000000000000a3", "acme/promo", now - 10, "done", &share(3));
        job_file(root.path(), "00000000000000a4", "acme/promo", now - 10, "done", &share(4));
        job_file(root.path(), "00000000000000b1", "acme/other", now - 5, "done", &share(5));
        job_file(root.path(), "00000000000000c1", "beta/x", now - 1, "done", &share(6));
        let comments = root.path().join("renders/00000000000000a3/comments.jsonl");
        let c = json!({ "id": "c1", "name": "Budi", "text": "ok", "frame": 1, "time_s": 0.03, "at": now });
        std::fs::write(&comments, format!("{c}\n{c}\n")).unwrap();
        let h = start_in(root, json!({}));
        let reader = token(&h, "budi", &["acme/promo=read"]);
        let all_acme = token(&h, "ana", &["acme/*=write"]);
        let stranger = token(&h, "eva", &["zeta/other=admin"]);
        let list = format!("{}/api/v1/renders", h.url);

        let (status, v) = get_json(&list, Some(&reader));
        assert_eq!(status, 200, "{v}");
        assert_eq!(ids(&v), ["00000000000000a4", "00000000000000a3", "00000000000000a2", "00000000000000a1"]);
        assert_eq!(v["next_cursor"], Value::Null);
        let a3 = &v["items"][1];
        assert_eq!((a3["comment_count"].as_u64(), a3["review_url"].as_str()), (Some(2), Some(format!("/review/{}", share(3)).as_str())));
        assert_eq!((a3["project"].as_str(), a3["state"].as_str(), a3["frames"].as_u64()), (Some("promo"), Some("done"), Some(90)));
        let a2 = &v["items"][2];
        assert_eq!((a2["state"].as_str(), a2["comment_count"].as_u64()), (Some("failed"), Some(0)));
        assert!(a2.get("review_url").is_none(), "a failed render has no link: {a2}");
        // the item is the job view of GET /api/v1/renders/{id}, plus the count
        let (_, one) = get_json(&format!("{list}/00000000000000a3"), Some(&reader));
        let mut item = a3.clone();
        item.as_object_mut().unwrap().remove("comment_count");
        assert_eq!(item, one["job"]);

        // pages: limit 2, then the rest by the cursor
        let (_, p1) = get_json(&format!("{list}?limit=2"), Some(&reader));
        assert_eq!(ids(&p1), ["00000000000000a4", "00000000000000a3"]);
        let cursor = p1["next_cursor"].as_str().unwrap().to_string();
        let (_, p2) = get_json(&format!("{list}?limit=2&cursor={cursor}"), Some(&reader));
        assert_eq!(ids(&p2), ["00000000000000a2", "00000000000000a1"]);
        assert_eq!(p2["next_cursor"], Value::Null, "an exact last page says so");

        let (_, v) = get_json(&list, Some(&all_acme));
        assert_eq!(ids(&v)[0], "00000000000000b1", "owner/* sees every project of the owner, not beta's");
        assert_eq!(ids(&v).len(), 5);
        let (status, v) = get_json(&list, Some(&stranger));
        assert_eq!((status, ids(&v).len()), (200, 0), "nothing it can read: an empty list, not an error");
        assert_eq!(get_json(&list, None).0, 401);
        assert_eq!(get_json(&list, Some("not-a-token")).0, 401);
        for bad in ["limit=0", "limit=101", "limit=x", "cursor=nope", "cursor=12-zz"] {
            let (status, v) = get_json(&format!("{list}?{bad}"), Some(&reader));
            assert_eq!((status, v["code"].as_str()), (400, Some("E_SYNC_PROTOCOL")), "{bad}");
        }
    }

    #[test]
    fn a_review_link_needs_no_account_and_its_comments_reach_the_owner() {
        let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
        let root = tempfile::tempdir().unwrap();
        let (id, share) = ("00112233aabbccdd", "0123456789abcdef0123456789abcdef");
        done_job(root.path(), id, share);
        let h = start_in(root, json!({}));
        let reader = token(&h, "budi", &["acme/promo=read"]);
        let stranger = token(&h, "eva", &["beta/other=read"]);
        let agent: ureq::Agent = mosio_telemetry::net::agent_config().http_status_as_error(false).build().into();
        let base = &h.url;
        // the page: HTML, with the CSP, and no token
        let mut page = agent.get(&format!("{base}/review/{share}")).call().unwrap();
        assert_eq!(page.status().as_u16(), 200);
        assert!(page.headers()["content-type"].to_str().unwrap().starts_with("text/html"));
        let csp = page.headers()["content-security-policy"].to_str().unwrap().to_string();
        assert!(csp.starts_with("default-src 'none'") && csp.contains("script-src 'sha256-"), "{csp}");
        assert_eq!(page.headers()["x-content-type-options"].to_str().unwrap(), "nosniff");
        let html = page.body_mut().read_to_string().unwrap();
        assert!(html.contains(&format!("src=\"/v/{share}.mp4\"")) && html.contains("data-frames=\"90\""));
        // unknown or malformed shares are the same 404
        for bad in ["f".repeat(32), "short".into(), format!("{share}/x/y")] {
            assert_eq!(agent.get(&format!("{base}/review/{bad}")).call().unwrap().status().as_u16(), 404, "{bad}");
        }
        // the old /r/ path: the page redirects, the comments answer as an alias, anything else is the same 404
        let still: ureq::Agent = mosio_telemetry::net::agent_config().http_status_as_error(false).max_redirects(0).build().into();
        let old = still.get(&format!("{base}/r/{share}")).call().unwrap();
        assert_eq!((old.status().as_u16(), old.headers()["location"].to_str().unwrap()), (301, format!("/review/{share}").as_str()));
        assert_eq!(agent.get(&format!("{base}/r/{share}")).call().unwrap().status().as_u16(), 200, "followed to the page");
        assert_eq!(agent.get(&format!("{base}/r/{share}/comments")).call().unwrap().status().as_u16(), 200);
        assert_eq!(still.get(&format!("{base}/r/short")).call().unwrap().status().as_u16(), 404);
        // comments: two good, refusals that store nothing
        let post = |body: Value| agent.post(&format!("{base}/review/{share}/comments")).send(body.to_string()).unwrap();
        let ok1 = post(json!({ "name": "Budi", "text": "Title is too small", "frame": 20 }));
        assert_eq!(ok1.status().as_u16(), 201);
        assert_eq!(post(json!({ "name": "Citra", "text": "Cut earlier <b>please</b>", "frame": 75 })).status().as_u16(), 201);
        assert_eq!(post(json!({ "name": "Budi", "text": "x", "frame": 90 })).status().as_u16(), 400);
        assert_eq!(post(json!({ "name": "", "text": "x", "frame": 1 })).status().as_u16(), 400);
        assert_eq!(post(json!({ "name": "n".repeat(61), "text": "x", "frame": 1 })).status().as_u16(), 400);
        let key = format!("{}{}", "sk-ant-api03-", "A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6");
        let mut secret = post(json!({ "name": "Budi", "text": format!("login with {key}"), "frame": 1 }));
        assert_eq!(secret.status().as_u16(), 422);
        let body = secret.body_mut().read_to_string().unwrap();
        assert!(body.contains("E_SECRET_IN_TEXT") && !body.contains(&key), "{body}");
        let mut listed = agent.get(&format!("{base}/review/{share}/comments")).call().unwrap();
        let v: Value = serde_json::from_str(&listed.body_mut().read_to_string().unwrap()).unwrap();
        let texts: Vec<&str> = v["comments"].as_array().unwrap().iter().map(|c| c["text"].as_str().unwrap()).collect();
        assert_eq!(texts, ["Title is too small", "Cut earlier <b>please</b>"], "stored as typed, shown by textContent");
        // the file the owner's side reads, appended and complete
        let file = std::fs::read_to_string(h.root.path().join("renders").join(id).join("comments.jsonl")).unwrap();
        assert_eq!(file.lines().count(), 2);
        // the owner: a token with read gets them with the job; no token 401; a token without the project 404
        let owner = |tok: Option<&str>| {
            let mut r = agent.get(&format!("{base}/api/v1/renders/{id}/comments"));
            if let Some(t) = tok {
                r = r.header("Authorization", format!("Bearer {t}"));
            }
            r.call().unwrap()
        };
        assert_eq!(owner(None).status().as_u16(), 401);
        assert_eq!(owner(Some(&stranger)).status().as_u16(), 404);
        let mut mine = owner(Some(&reader));
        assert_eq!(mine.status().as_u16(), 200);
        let v: Value = serde_json::from_str(&mine.body_mut().read_to_string().unwrap()).unwrap();
        assert_eq!(
            (v["job"]["revision"].as_str(), v["job"]["frames"].as_u64(), v["comments"].as_array().unwrap().len()),
            (Some("0123456789abcdef"), Some(90), 2)
        );
        // the job view carries the link
        let mut job = agent.get(&format!("{base}/api/v1/renders/{id}")).header("Authorization", format!("Bearer {reader}")).call().unwrap();
        let v: Value = serde_json::from_str(&job.body_mut().read_to_string().unwrap()).unwrap();
        assert_eq!(v["job"]["review_url"], format!("/review/{share}"));
        // the video answers Range, so the page can seek
        let mut part = agent.get(&format!("{base}/v/{share}.mp4")).header("Range", "bytes=10-19").call().unwrap();
        assert_eq!(part.status().as_u16(), 206);
        assert_eq!(part.headers()["content-range"].to_str().unwrap(), "bytes 10-19/1000");
        assert_eq!(part.body_mut().read_to_vec().unwrap(), (10..20u8).collect::<Vec<u8>>());
        assert_eq!(agent.get(&format!("{base}/v/{share}.mp4")).header("Range", "bytes=5000-").call().unwrap().status().as_u16(), 416);
        assert_eq!(agent.get(&format!("{base}/v/{share}.mp4")).call().unwrap().body_mut().read_to_vec().unwrap().len(), 1000);
        // a visitor who keeps posting meets the Hub's 429 with Retry-After (10 a minute per address)
        let mut limited = None;
        for _ in 0..12 {
            let r = post(json!({ "name": "Spam", "text": "again", "frame": 1 }));
            if r.status().as_u16() == 429 {
                limited = Some(r);
                break;
            }
        }
        let r = limited.expect("a 429 within 12 posts");
        let wait: u64 = r.headers()["retry-after"].to_str().unwrap().parse().unwrap();
        assert!((1..=60).contains(&wait), "{wait}");
    }

    #[test]
    fn a_new_token_is_shown_once_and_only_its_hash_is_kept() {
        let d = tempfile::tempdir().unwrap();
        let v = new_token(d.path(), "ana", &["acme/promo=admin".into()]).unwrap();
        let t = v["token"].as_str().unwrap();
        assert!(t.starts_with("mhub_") && t.len() == 69, "{t}");
        let file = std::fs::read_to_string(d.path().join("access.json")).unwrap();
        assert!(!file.contains(t) && file.contains(&token_hash(t)));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(d.path().join("access.json")).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        assert!(new_token(d.path(), "ana", &["acme/promo=owner".into()]).is_err());
        assert!(new_token(d.path(), "Ana", &["acme/promo=read".into()]).is_err());
    }

    #[test]
    fn the_home_page_says_what_this_is_without_a_token() {
        let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
        let h = start(json!({}));
        let agent: ureq::Agent = mosio_telemetry::net::agent_config().http_status_as_error(false).build().into();
        let mut r = agent.get(&format!("{}/", h.url)).call().unwrap();
        assert_eq!(r.status().as_u16(), 200);
        assert!(r.headers()["content-type"].to_str().unwrap().starts_with("text/html"));
        assert!(r.headers()["content-security-policy"].to_str().unwrap().starts_with("default-src 'none'"));
        let body = r.body_mut().read_to_string().unwrap();
        assert!(body.contains("Mosio Hub") && body.contains("mosio remote add") && !body.contains("<script"));
        // the commands name this server, and the page links the source and the installers
        let port = h.url.rsplit(':').next().unwrap();
        assert!(body.contains(&format!("mosio remote add my-video origin http://127.0.0.1:{port}/sync/OWNER/PROJECT")), "{body}");
        assert!(!body.contains("{{ORIGIN}}") && !body.contains("this address"));
        for needle in [
            "https://github.com/usemosio/mosio",
            "https://mosio.me/install | sh",
            "https://mosio.me/install.ps1 | iex",
            "og:title",
            "rel=\"icon\"",
        ] {
            assert!(body.contains(needle), "{needle}");
        }
        // everything else still needs its own rules
        assert_eq!(agent.get(&format!("{}/nothing", h.url)).call().unwrap().status().as_u16(), 404);
    }

    #[test]
    fn the_home_page_names_its_own_address_and_never_echoes_a_strange_host() {
        let p = home_page(Some("hub.mosio.me"));
        assert!(p.contains("mosio clone https://hub.mosio.me/sync/OWNER/PROJECT copy") && p.contains("content=\"https://hub.mosio.me/\""));
        assert!(home_page(Some("localhost:7420")).contains("http://localhost:7420/sync/"));
        assert!(home_page(Some("192.168.1.9:7420")).contains("http://192.168.1.9:7420/sync/"));
        assert!(home_page(Some("[::1]:7420")).contains("http://[::1]:7420/sync/"));
        assert!(home_page(Some("hub.example.com:8443")).contains("https://hub.example.com:8443/sync/"));
        for bad in [None, Some(""), Some("evil\"><script>"), Some("a b"), Some("x/y"), Some("-x")] {
            let p = home_page(bad);
            assert!(p.contains("https://&lt;this address&gt;/sync/") && !p.contains("<script>") && !p.contains("{{ORIGIN}}"), "{bad:?}");
        }
    }

    #[test]
    fn paths_names_and_patterns() {
        assert_eq!(split_path("/sync/acme/promo/v1/refs"), Some(("acme", "promo", "refs")));
        assert_eq!(split_path("/sync/acme/promo/v1/objects/blob/ab?x=1"), Some(("acme", "promo", "objects/blob/ab")));
        assert_eq!(split_path("/sync/Acme/promo/v1/refs"), None);
        assert_eq!(split_path("/sync/acme/../v1/refs"), None);
        assert_eq!(split_path("/v1/refs"), None);
        assert!(valid_pattern("acme/*") && valid_pattern("*") && valid_pattern("a-b/c1"));
        assert!(!valid_pattern("acme") && !valid_pattern("acme/") && !valid_pattern("-x/y"));
    }

    #[test]
    fn the_highest_matching_grant_wins() {
        let h = "a".repeat(64);
        let a = Access::parse(&json!({ "tokens": [{ "hash": h, "user": "ana", "grants": { "acme/*": "read", "acme/promo": "admin" } }] }))
            .unwrap();
        let caller = Caller { hash: h.clone(), token: a.tokens[&h].clone(), cloud_owner: None };
        assert_eq!(caller.role("acme", "promo"), Some(Role::Admin));
        assert_eq!(caller.role("acme", "other"), Some(Role::Read));
        assert_eq!(caller.role("beta", "promo"), None);
        assert!(!a.tokens.contains_key(&"b".repeat(64)));
        assert!(Access::parse(&json!({ "tokens": [{ "hash": "short", "grants": {} }] })).is_err());
        assert!(Access::parse(&json!({ "tokens": [{ "hash": h, "grants": { "acme/promo": "owner" } }] })).is_err());
    }

    #[test]
    fn the_log_names_the_route_but_never_its_owner_project_or_id() {
        let id = "a".repeat(64);
        assert_eq!(route_class("GET", "/"), "GET home");
        assert_eq!(route_class("PUT", &format!("/sync/acme/promo/v1/uploads/{id}")), "PUT sync:uploads");
        assert_eq!(route_class("GET", &format!("/sync/acme/promo/v1/objects/blob/{id}")), "GET sync:objects.blob");
        assert_eq!(route_class("POST", "/sync/acme/promo/v1/check?x=1"), "POST sync:check");
        assert_eq!(route_class("POST", "/api/v1/projects/acme/promo/renders"), "POST api:renders.create");
        assert_eq!(route_class("GET", "/api/v1/renders/r_secret/video"), "GET api:renders.video");
        assert_eq!(route_class("GET", "/v/share123.mp4"), "GET video");
        assert_eq!(route_class("GET", "/review/share123"), "GET review");
        for c in [route_class("GET", "/api/v1/renders/r_secret"), route_class("PUT", "/sync/acme/promo/v1/Evil/x")] {
            assert!(!c.contains("secret") && !c.contains("acme") && !c.contains("Evil"), "{c}");
        }
    }

    #[test]
    fn upload_size_from_the_content_range_or_length() {
        let mut r = Req {
            method: "PUT".into(),
            path: String::new(),
            auth: None,
            body: vec![],
            keep_alive: true,
            len: 10,
            stream: true,
            content_range: Some("bytes 100-199/1000".into()),
            range: None,
            host: None,
            browser: false,
            user_agent: None,
        };
        assert_eq!(upload_bytes(&r), 900);
        r.content_range = None;
        assert_eq!(upload_bytes(&r), 10);
        r.method = "GET".into();
        assert_eq!(upload_bytes(&r), 0);
    }
}
