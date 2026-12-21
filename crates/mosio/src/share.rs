//! `mosio render --share` and `mosio render --cloud`: put a render in the signed-in workspace of Mosio Cloud, where it
//! shows in the Video list and opens in Studio.
//!
//! `--share` renders on this machine (the plain `mosio render` path) and then sends the project tree and the MP4 as a
//! finished video (no credits). `--cloud` sends the tree and starts a cloud render (credits like any cloud render),
//! waits for it and, with `-o`, downloads the MP4. Both need a login (`mosio login`, or `MOSIO_API_KEY`) and both
//! print the Studio link and the review link for the client.
//!
//! The REST calls (`/v1/cli/...`): reserve an upload (`POST /v1/cli/uploads`) and PUT the bytes to the storage URL it
//! returns (no token is sent there, and the URL is never printed), then `POST /v1/cli/projects` (create or update),
//! then `POST /v1/cli/projects/{id}/renders` (cloud render) or `.../videos` (the local MP4). The cloud project is
//! remembered in `<project>/.mosio/cloud.json` so the next run adds a version to the same cloud video.
//!
//! The link also keeps the cloud version the CLI last shared or pulled. An update names it (`base_version`), so a video
//! edited in Studio since is never overwritten unasked: the share stops with `E_SHARE_STUDIO_NEWER` (before anything is
//! rendered when it can tell up front) and offers `mosio pull --cloud` (Studio's files into the project, after a
//! revision of the local ones) or `--force`.

use crate::cloud::cloud_error;
use crate::login::{Http, cloud_credential, cloud_origin, host_of, percent_encode, pick_issuer};
use anyhow::{Context, Result, anyhow, bail};
use base64::Engine as _;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MIB: u64 = 1024 * 1024;
/// The most raw file bytes of a project tree (the cloud takes 72 MiB of JSON; base64 adds a third).
const MAX_TREE_BYTES: u64 = 48 * MIB;
/// The cloud takes a video of at most 300 MiB, in either direction.
const MAX_VIDEO_BYTES: u64 = 300 * MIB;
/// The cloud's limit on a whole file path.
const MAX_PATH_CHARS: usize = 240;
/// How often a cloud render is asked for.
const POLL: Duration = Duration::from_secs(3);
/// The control file that remembers the cloud project, below the project's `.mosio/`.
const LINK_FILE: &str = "cloud.json";

/// What the person asked for beyond the render itself.
pub(crate) struct Opts {
    pub title: Option<String>,
    /// create a new cloud video instead of adding a version to the linked one
    pub new: bool,
    pub draft: bool,
    /// `--cloud`: the longest wait for the render
    pub timeout: Duration,
    /// `--cloud`: where to download the MP4
    pub out: Option<PathBuf>,
    /// `--progress jsonl`: JSON events on stderr instead of short lines
    pub jsonl: bool,
    pub poll: Duration,
    /// overwrite the linked cloud video even when it has newer edits (Studio, MCP, another machine)
    pub force: bool,
}

impl Opts {
    pub(crate) fn new(title: Option<String>, new: bool, draft: bool, jsonl: bool) -> Opts {
        Opts { title, new, draft, timeout: Duration::from_secs(30 * 60), out: None, jsonl, poll: POLL, force: false }
    }
}

/// The cloud to talk to and the credential to do it with (never printed).
pub(crate) struct Session {
    origin: String,
    host: String,
    credential: String,
}

impl Session {
    /// The login check: fails with `E_NOT_LOGGED_IN` before anything is rendered or sent.
    pub(crate) fn open() -> Result<Session> {
        let issuer = pick_issuer(None)?;
        let credential = cloud_credential(None)?;
        let origin = cloud_origin(&issuer).to_string();
        Ok(Session { host: host_of(&origin), origin, credential })
    }
}

fn say(o: &Opts, event: Value, line: &str) {
    if o.jsonl {
        eprintln!("{event}");
    } else if !line.is_empty() {
        eprintln!("{line}");
    }
}

// ------------------------------------------------------------------------------------------------------------ title

/// `--title`, else the manifest's `title` or `name`, else the project directory's name.
pub(crate) fn default_title(project: &Path, given: Option<&str>) -> String {
    let clean = |s: &str| s.trim().to_string();
    if let Some(t) = given.map(clean).filter(|t| !t.is_empty()) {
        return t;
    }
    let manifest: Value =
        std::fs::read(project.join("mosio.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
    for k in ["title", "name"] {
        if let Some(t) = manifest.get(k).and_then(Value::as_str).map(clean).filter(|t| !t.is_empty()) {
            return t;
        }
    }
    std::fs::canonicalize(project)
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "Mosio video".into())
}

// ------------------------------------------------------------------------------------------------------- tree packing

/// The cloud's rule for a file path: forward slashes, no empty or `.`/`..` segment, only `A-Za-z0-9._@ -`, 1 to 240
/// characters.
pub(crate) fn path_ok(path: &str) -> bool {
    !path.is_empty()
        && path.chars().count() <= MAX_PATH_CHARS
        && path.split('/').all(|seg| {
            !seg.is_empty()
                && seg != "."
                && seg != ".."
                && seg.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '@' | ' ' | '-'))
        })
}

/// The project tree as the cloud takes it.
pub(crate) struct Packed {
    pub json: Vec<u8>,
    pub sha256: String,
    pub files: usize,
    pub raw_bytes: u64,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A path that may not exist yet, made absolute with its parent resolved (so `./out.mp4` and `/p/out.mp4` agree).
fn loose_canon(p: &Path) -> PathBuf {
    if let Ok(c) = std::fs::canonicalize(p) {
        return c;
    }
    let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    match (abs.parent().and_then(|d| std::fs::canonicalize(d).ok()), abs.file_name()) {
        (Some(d), Some(n)) => d.join(n),
        _ => abs,
    }
}

/// The files of the tree: the tracked files without `review/` (the cloud keeps its own review notes) and without
/// `skip` (the render's own output when it was written inside the project). `.mosio/` and `out/` are not tracked.
pub(crate) fn tree_files(project: &Path, skip: &[PathBuf]) -> Result<Vec<String>> {
    let skip: Vec<PathBuf> = skip.iter().map(|p| loose_canon(p)).collect();
    let root = std::fs::canonicalize(project).unwrap_or_else(|_| project.to_path_buf());
    let mut files = crate::revision::tracked_files(project)?;
    files.retain(|f| !(f == "review" || f.starts_with("review/")) && (skip.is_empty() || !skip.contains(&root.join(f))));
    Ok(files)
}

/// Pack the project tree into the upload body `{"entry":"mosio.json","files":[{"path","base64"}]}`, after the checks the
/// cloud makes again: every path allowed, the raw bytes within 48 MiB.
pub(crate) fn pack(project: &Path, skip: &[PathBuf]) -> Result<Packed> {
    anyhow::ensure!(
        project.join("mosio.json").is_file(),
        "E_NOT_A_PROJECT: {} has no mosio.json (mosio init creates a project)",
        project.display()
    );
    let files = tree_files(project, skip)?;
    let bad: Vec<&str> = files.iter().map(String::as_str).filter(|f| !path_ok(f)).collect();
    if !bad.is_empty() {
        let shown: Vec<String> = bad.iter().take(10).map(|b| format!("{b:?}")).collect();
        let more = if bad.len() > 10 { format!(" and {} more", bad.len() - 10) } else { String::new() };
        bail!(
            "E_SHARE_PATH: Mosio Cloud cannot take these file names: {}{more}. Rename them to use only letters, digits and . _ @ - and spaces (at most {MAX_PATH_CHARS} characters in all, no empty folder names), and update the scenes that load them",
            shown.join(", ")
        );
    }
    let mut sizes = Vec::with_capacity(files.len());
    for f in &files {
        let m = std::fs::metadata(project.join(f)).with_context(|| format!("E_SHARE_READ: cannot read {f}"))?;
        sizes.push((m.len(), f.as_str()));
    }
    let raw_bytes: u64 = sizes.iter().map(|s| s.0).sum();
    if raw_bytes > MAX_TREE_BYTES {
        sizes.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
        let top: Vec<String> = sizes.iter().take(5).map(|(n, f)| format!("{f} ({n} bytes)")).collect();
        bail!(
            "E_SHARE_TOO_LARGE: the project files add up to {raw_bytes} bytes; Mosio Cloud takes at most {MAX_TREE_BYTES} bytes ({} MiB). Biggest: {}. Put big footage in your media library with `mosio media upload FILE` instead of in the project",
            MAX_TREE_BYTES / MIB,
            top.join(", ")
        );
    }
    let b64 = base64::engine::general_purpose::STANDARD;
    let mut json = Vec::with_capacity((raw_bytes as usize / 3 + 1) * 4 + files.len() * 64 + 64);
    json.extend_from_slice(br#"{"entry":"mosio.json","files":["#);
    for (i, f) in files.iter().enumerate() {
        let bytes = std::fs::read(project.join(f)).with_context(|| format!("E_SHARE_READ: cannot read {f}"))?;
        if i > 0 {
            json.push(b',');
        }
        serde_json::to_writer(&mut json, &json!({ "path": f, "base64": b64.encode(bytes) }))?;
    }
    json.extend_from_slice(b"]}");
    let sha256 = hex(&Sha256::digest(&json));
    Ok(Packed { json, sha256, files: files.len(), raw_bytes })
}

// ---------------------------------------------------------------------------------------------------------- link file

fn link_path(project: &Path) -> PathBuf {
    project.join(".mosio").join(LINK_FILE)
}

/// A remembered cloud video: its id and the cloud version the CLI last shared or pulled (`None` for a link written by
/// a CLI before 0.1.0-next.16, which did not keep it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Link {
    pub id: String,
    pub version: Option<String>,
}

/// The cloud project this project was shared to before, on this cloud (`host[:port]`).
#[cfg(test)]
pub(crate) fn read_link(project: &Path, host: &str) -> Option<String> {
    read_link_full(project, host).map(|l| l.id)
}

/// [`read_link`] with the version.
pub(crate) fn read_link_full(project: &Path, host: &str) -> Option<Link> {
    let v: Value = serde_json::from_slice(&std::fs::read(link_path(project)).ok()?).ok()?;
    let entry = v.pointer("/links")?.get(host)?;
    let id = entry.get("project_id")?.as_str()?;
    let version = entry.get("version").and_then(Value::as_str).filter(|v| !v.is_empty() && v.len() <= 200).map(String::from);
    (!id.is_empty() && id.len() <= 200).then(|| Link { id: id.to_string(), version })
}

/// The link file's content with `host` pointing at `project_id` (at `version`); the links to other clouds are kept.
pub(crate) fn merge_link(existing: Option<Value>, host: &str, project_id: &str, version: Option<&str>, now: u64) -> Value {
    let mut links = existing.and_then(|v| v.get("links").and_then(Value::as_object).cloned()).unwrap_or_default();
    let mut entry = json!({ "project_id": project_id, "updated_at": now });
    if let Some(v) = version {
        entry["version"] = json!(v);
    }
    links.insert(host.to_string(), entry);
    json!({ "links": links })
}

/// Remember the cloud project and the version just shared or pulled (written atomically).
pub(crate) fn write_link(project: &Path, host: &str, project_id: &str, version: Option<&str>) -> Result<()> {
    let dest = link_path(project);
    let existing = std::fs::read(&dest).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let doc = merge_link(existing, host, project_id, version, now);
    std::fs::create_dir_all(dest.parent().unwrap_or(project)).context("E_SHARE_LINK: cannot create .mosio")?;
    let staged = crate::lifecycle::Staged::next_to(&dest)?;
    std::fs::write(staged.path(), serde_json::to_vec_pretty(&doc)?).context("E_SHARE_LINK: cannot write .mosio/cloud.json")?;
    staged.publish(&dest)
}

// ------------------------------------------------------------------------------------------------------- the cloud

/// A created or updated cloud project.
struct Project {
    id: String,
    created: bool,
    version: Option<String>,
    studio_url: Option<String>,
    review_url: Option<String>,
    video_url: Option<String>,
}

fn str_of(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from)
}

struct Client<'a> {
    s: &'a Session,
    api: Http,
    storage: Http,
}

impl<'a> Client<'a> {
    fn new(s: &'a Session) -> Client<'a> {
        Client { s, api: Http::new(), storage: Http::with_timeout(Duration::from_secs(300)) }
    }

    fn call(&self, method: &str, path: &str, body: Option<&Value>, extra: &[(&str, &str)]) -> Result<(u16, Value)> {
        self.api.json_with(method, &format!("{}{path}", self.s.origin), &self.s.credential, body, extra)
    }

    fn ok(&self, method: &str, path: &str, body: Option<&Value>, extra: &[(&str, &str)]) -> Result<Value> {
        let (status, v) = self.call(method, path, body, extra)?;
        if (200..300).contains(&status) { Ok(v) } else { Err(cloud_error(status, &v)) }
    }

    /// Reserve an upload and PUT `len` bytes of `body` to the storage; the token to name it in the next call.
    fn upload(&self, kind: &str, len: u64, sha256: &str, body: &mut dyn std::io::Read) -> Result<String> {
        let v = self.ok("POST", "/v1/cli/uploads", Some(&json!({ "kind": kind, "bytes": len, "sha256": sha256 })), &[])?;
        let (Some(token), Some(url)) = (str_of(&v, "upload"), str_of(&v, "upload_url")) else {
            bail!("E_CLOUD_UPLOAD: Mosio Cloud's answer to the upload reservation has no upload or upload_url");
        };
        if crate::login::check_url(&url, "the upload URL").is_err() {
            bail!("E_CLOUD_UPLOAD: Mosio Cloud handed out an upload URL that is not https");
        }
        if v.get("content_length").and_then(Value::as_u64).is_some_and(|n| n != len) {
            bail!("E_CLOUD_UPLOAD: Mosio Cloud reserved a different upload size than the {len} bytes to send");
        }
        let content_type =
            str_of(&v, "content_type").unwrap_or_else(|| if kind == "video" { "video/mp4" } else { "application/json" }.into());
        let headers = [("Content-Type".to_string(), content_type)];
        let code = self.storage.put_stream(&url, &headers, body, len)?;
        if !(200..300).contains(&code) {
            bail!("E_CLOUD_UPLOAD: the storage refused the {kind} (HTTP {code}); run the command again for a new upload");
        }
        Ok(token)
    }

    /// Upload the tree and create or update the cloud project. A linked project that is gone from the cloud (404
    /// `not_found`) is replaced by a new one, once, with a notice.
    fn publish_tree(&self, packed: &Packed, title: &str, mut linked: Option<Link>, o: &Opts) -> Result<Project> {
        loop {
            say(
                o,
                json!({ "event": "upload", "kind": "tree", "files": packed.files, "bytes": packed.json.len() }),
                &format!("Uploading the project ({} files, {} KiB)...", packed.files, packed.raw_bytes.div_ceil(1024)),
            );
            let token = self.upload("tree", packed.json.len() as u64, &packed.sha256, &mut packed.json.as_slice())?;
            let mut body = json!({ "upload": token, "title": title });
            if let Some(l) = &linked {
                body["project_id"] = json!(l.id);
                // the cloud refuses the update (409 studio_newer) when the video moved on since this version
                if !o.force
                    && let Some(v) = &l.version
                {
                    body["base_version"] = json!(v);
                }
            }
            let (status, v) = self.call("POST", "/v1/cli/projects", Some(&body), &[])?;
            if status == 409 && v.get("error").and_then(Value::as_str) == Some("studio_newer") {
                let cloud = v.pointer("/details/version").and_then(Value::as_str).unwrap_or("");
                return Err(studio_newer(linked.as_ref().map_or("", |l| l.id.as_str()), cloud));
            }
            if status == 404 && linked.is_some() && v.get("error").and_then(Value::as_str) == Some("not_found") {
                eprintln!("The cloud video this project was linked to is gone; creating a new one.");
                linked = None;
                continue;
            }
            if !(200..300).contains(&status) {
                return Err(cloud_error(status, &v));
            }
            let Some(id) = str_of(&v, "project_id") else {
                bail!("E_CLOUD_BAD_ANSWER: Mosio Cloud's answer has no project_id");
            };
            let created = v.get("created").and_then(Value::as_bool).unwrap_or(status == 201);
            say(o, json!({ "event": "project", "project_id": id, "created": created }), "");
            return Ok(Project {
                id,
                created,
                version: str_of(&v, "version"),
                studio_url: str_of(&v, "studio_url"),
                review_url: str_of(&v, "review_url"),
                video_url: str_of(&v, "video_url"),
            });
        }
    }
}

/// The links, for a person: Studio and the review link for the client.
fn announce(studio: Option<&str>, review: Option<&str>) {
    if let Some(u) = studio {
        eprintln!("Studio: {u}");
    }
    if let Some(u) = review {
        eprintln!("Review link (for your client): {u}");
    }
}

fn random_hex<const N: usize>() -> Result<String> {
    let mut b = [0u8; N];
    crate::platform::fill_random(&mut b).context("E_INTERNAL: no randomness")?;
    Ok(hex(&b))
}

fn pick_link(project: &Path, s: &Session, o: &Opts) -> Option<Link> {
    if o.new { None } else { read_link_full(project, &s.host) }
}

/// The refusal to overwrite newer cloud edits, with the two ways on.
fn studio_newer(project_id: &str, cloud_version: &str) -> anyhow::Error {
    let seen = if cloud_version.is_empty() { String::new() } else { format!(" (now at version {cloud_version})") };
    anyhow!(
        "E_SHARE_STUDIO_NEWER: the cloud video {project_id}{seen} has edits made in Studio (or elsewhere) since this project was last shared or pulled; sharing now would overwrite them. Get them first with `mosio pull <project> --cloud` (your local files are kept as a revision first), or overwrite them with `--force`"
    )
}

/// The check before a share or a cloud render touches anything: a linked cloud video that has moved on since the
/// version this project last shared or pulled stops the run (`E_SHARE_STUDIO_NEWER`) unless `--force` or `--new`. A
/// link without a version (an older CLI wrote it) cannot tell, so it stops too, once. A video gone from the cloud, or
/// a cloud that does not answer the question, lets the run go on: the update itself checks again.
pub(crate) fn guard(s: &Session, project: &Path, o: &Opts) -> Result<()> {
    if o.force {
        return Ok(());
    }
    let Some(link) = pick_link(project, s, o) else { return Ok(()) };
    let c = Client::new(s);
    let (status, v) = c.call("GET", &format!("/v1/cli/projects/{}?files=false", percent_encode(&link.id)), None, &[])?;
    if !(200..300).contains(&status) {
        // 404: gone (a new video is made) or a cloud without this route; anything else is the update's to report
        return Ok(());
    }
    let cloud = str_of(&v, "version").unwrap_or_default();
    match &link.version {
        Some(mine) if *mine == cloud || cloud.is_empty() => Ok(()),
        _ => Err(studio_newer(&link.id, &cloud)),
    }
}

// -------------------------------------------------------------------------------------------------------- --cloud

/// `mosio render --cloud`: send the tree, start a cloud render, wait for it, print the links (and download the MP4
/// to `o.out`).
pub(crate) fn run_cloud(s: &Session, project: &Path, o: &Opts) -> Result<Value> {
    let packed = pack(project, &[])?;
    guard(s, project, o)?;
    let title = default_title(project, o.title.as_deref());
    let c = Client::new(s);
    let proj = c.publish_tree(&packed, &title, pick_link(project, s, o), o)?;
    write_link(project, &s.host, &proj.id, proj.version.as_deref())?;
    let key = random_hex::<16>()?;
    let started = c.ok(
        "POST",
        &format!("/v1/cli/projects/{}/renders", percent_encode(&proj.id)),
        Some(&json!({ "draft": o.draft })),
        &[("Idempotency-Key", &key)],
    )?;
    let studio = str_of(&started, "studio_url").or(proj.studio_url.clone());
    let review = str_of(&started, "review_url").or(proj.review_url.clone());
    let Some(video_id) = started.pointer("/video/id").and_then(Value::as_str).map(String::from) else {
        bail!("E_CLOUD_BAD_ANSWER: Mosio Cloud's answer to the render request has no video id");
    };
    let video = wait_for_render(&c, &video_id, studio.as_deref(), o, started.get("video").cloned().unwrap_or(Value::Null))?;
    let mut cloud = json!({
        "project_id": proj.id,
        "video_id": video_id,
        "status": video["status"],
        "studio_url": studio,
        "review_url": review,
        "video_url": proj.video_url,
    });
    // the signed download link is only for a run that did not download the video itself
    if let Some(u) = video.get("output_url").and_then(Value::as_str).filter(|u| !u.is_empty())
        && o.out.is_none()
    {
        cloud["output_url"] = json!(u);
    }
    let mut result = json!({ "ok": true, "cloud": cloud });
    if let Some(dest) = &o.out {
        let u = video.get("output_url").and_then(Value::as_str).filter(|u| !u.is_empty());
        let Some(u) = u else {
            bail!("E_CLOUD_NO_OUTPUT: the render finished but Mosio Cloud gave no download link; open the Studio link to get the video")
        };
        let n = download(&c.api, u, dest)?;
        result["output"] = json!(dest);
        result["downloaded_bytes"] = json!(n);
    }
    announce(studio.as_deref(), review.as_deref());
    Ok(result)
}

/// Poll `GET /v1/videos/{id}` until the render is done, failed or canceled, or the timeout passes.
fn wait_for_render(c: &Client, id: &str, studio: Option<&str>, o: &Opts, first: Value) -> Result<Value> {
    let t0 = Instant::now();
    let mut view = first;
    let mut last = String::new();
    let mut flaky = 0;
    loop {
        let status = view.get("status").and_then(Value::as_str).unwrap_or("").to_string();
        if status != last {
            say(o, json!({ "event": "cloud", "status": status, "video": id }), &format!("Cloud render {id}: {status}"));
            last = status.clone();
        }
        match status.as_str() {
            "done" => return Ok(view),
            "failed" => {
                let code = view.pointer("/error/code").and_then(Value::as_str).unwrap_or("unknown");
                let msg = view.pointer("/error/message").and_then(Value::as_str).unwrap_or("no reason given");
                bail!("E_CLOUD_RENDER_FAILED: {code}: {msg}");
            }
            "canceled" => bail!("E_CLOUD_RENDER_CANCELED: the render {id} was canceled in Mosio Cloud"),
            _ => {}
        }
        if t0.elapsed() >= o.timeout {
            bail!(
                "E_CLOUD_TIMEOUT: the render {id} is still {} after {} min; it keeps going in Mosio Cloud. Open it in Studio{}",
                if status.is_empty() { "running" } else { &status },
                o.timeout.as_secs().div_ceil(60),
                studio.map(|s| format!(": {s}")).unwrap_or_default()
            );
        }
        let end = Instant::now() + o.poll;
        loop {
            crate::lifecycle::global().check("cloud render wait")?;
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            std::thread::sleep(left.min(Duration::from_millis(100)));
        }
        match c.call("GET", &format!("/v1/videos/{}", percent_encode(id)), None, &[]) {
            Ok((s, v)) if (200..300).contains(&s) => {
                flaky = 0;
                view = v;
            }
            // a hiccup of the cloud or the network is not the end of a render that keeps going
            Ok((s, _)) if s >= 500 && flaky < 5 => flaky += 1,
            Err(_) if flaky < 5 => flaky += 1,
            Ok((s, v)) => return Err(cloud_error(s, &v)),
            Err(e) => return Err(e),
        }
    }
}

/// Stream `url` to `dest` (at most 300 MiB), published atomically.
fn download(http: &Http, url: &str, dest: &Path) -> Result<u64> {
    if let Some(dir) = dest.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).with_context(|| format!("E_OUTPUT: cannot create {}", dir.display()))?;
    }
    let staged = crate::lifecycle::Staged::next_to(dest)?;
    let mut f = std::fs::File::create(staged.path())?;
    let (status, n) = http.get_to_writer(url, MAX_VIDEO_BYTES, &mut f)?;
    if status != 200 {
        bail!("E_CLOUD_DOWNLOAD: downloading the video answered HTTP {status}; open the Studio link to get it");
    }
    f.sync_all()?;
    drop(f);
    staged.publish(dest)?;
    Ok(n)
}

// -------------------------------------------------------------------------------------------------------- --share

/// `mosio render --share` after the local render: send the tree and the MP4 (`local["output"]`) as a finished video.
/// The answer is the local render's document plus `share`.
pub(crate) fn run_share(s: &Session, project: &Path, mut local: Value, o: &Opts) -> Result<Value> {
    let video_path = local
        .get("output")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .context("E_SHARE_NO_OUTPUT: the render has no video file to share")?;
    let size = std::fs::metadata(&video_path).with_context(|| format!("E_SHARE_READ: cannot read {}", video_path.display()))?.len();
    if size == 0 || size > MAX_VIDEO_BYTES {
        bail!(
            "E_SHARE_TOO_LARGE: the video is {size} bytes; Mosio Cloud takes videos of 1 to {MAX_VIDEO_BYTES} bytes ({} MiB). Render a smaller one (--draft)",
            MAX_VIDEO_BYTES / MIB
        );
    }
    let skip = crate::cli::own_outputs(&video_path);
    let packed = pack(project, &skip)?;
    let title = default_title(project, o.title.as_deref());
    let c = Client::new(s);
    let proj = c.publish_tree(&packed, &title, pick_link(project, s, o), o)?;
    // remembered now: when the video fails to go up, the next run updates this project instead of making another
    write_link(project, &s.host, &proj.id, proj.version.as_deref())?;

    let mut hasher = Sha256::new();
    let mut f = std::fs::File::open(&video_path)?;
    std::io::copy(&mut f, &mut hasher)?;
    let sha = hex(&hasher.finalize());
    say(o, json!({ "event": "upload", "kind": "video", "bytes": size }), &format!("Uploading the video ({} KiB)...", size.div_ceil(1024)));
    let token = c.upload("video", size, &sha, &mut crate::media_upload::CancelRead(std::fs::File::open(&video_path)?))?;
    let v = c.ok(
        "POST",
        &format!("/v1/cli/projects/{}/videos", percent_encode(&proj.id)),
        Some(&json!({ "upload": token, "draft": o.draft })),
        &[],
    )?;
    let studio = str_of(&v, "studio_url").or(proj.studio_url.clone());
    let review = str_of(&v, "review_url").or(proj.review_url.clone());
    let video_id = v
        .pointer("/video/id")
        .and_then(Value::as_str)
        .map(String::from)
        .ok_or_else(|| anyhow!("E_CLOUD_BAD_ANSWER: Mosio Cloud's answer has no video id"))?;
    say(o, json!({ "event": "shared", "project_id": proj.id, "video": video_id, "studio_url": studio, "review_url": review }), "");
    local["share"] = json!({
        "project_id": proj.id,
        "video_id": video_id,
        "created": proj.created,
        "studio_url": studio,
        "review_url": review,
        "video_url": proj.video_url,
    });
    announce(studio.as_deref(), review.as_deref());
    Ok(local)
}

// --------------------------------------------------------------------------------------------------- pull --cloud

/// The most bytes of one workspace media a pull downloads.
const MAX_MEDIA_BYTES: u64 = 2048 * MIB;

/// `mosio pull P --cloud`: the linked cloud video's current files into the project, so edits made in Studio come
/// back. The local files are recorded as a revision first (`mosio undo` brings them back), the project's tracked files
/// then become the cloud's (files the cloud no longer has are removed; `review/` and `.mosio/` are left alone), the
/// workspace media the video uses are downloaded to their paths, the result is a revision, and the link remembers the
/// version so the next `render --share` updates it without a question.
pub(crate) fn pull_cloud(s: &Session, project: &Path) -> Result<Value> {
    anyhow::ensure!(
        project.join("mosio.json").is_file(),
        "E_NOT_A_PROJECT: {} has no mosio.json (mosio init creates a project)",
        project.display()
    );
    let Some(link) = read_link_full(project, &s.host) else {
        bail!(
            "E_PULL_NO_LINK: this project is not linked to a video in Mosio Cloud ({}) yet; `mosio render --share` puts it there",
            s.host
        );
    };
    let c = Client::new(s);
    let v = c.ok("GET", &format!("/v1/cli/projects/{}", percent_encode(&link.id)), None, &[])?;
    let version = str_of(&v, "version");
    let b64 = base64::engine::general_purpose::STANDARD;
    let mut incoming: Vec<(String, Vec<u8>)> = Vec::new();
    for f in v.get("files").and_then(Value::as_array).into_iter().flatten() {
        let (Some(path), Some(data)) = (f.get("path").and_then(Value::as_str), f.get("base64").and_then(Value::as_str)) else {
            bail!("E_CLOUD_BAD_ANSWER: a file in Mosio Cloud's answer has no path or base64");
        };
        let keep = path_ok(path) && !(path == "review" || path.starts_with("review/") || path.starts_with(".mosio/"));
        anyhow::ensure!(keep, "E_CLOUD_BAD_ANSWER: Mosio Cloud sent a file path this project cannot take: {path:?}");
        incoming.push((path.to_string(), b64.decode(data).map_err(|_| anyhow!("E_CLOUD_BAD_ANSWER: {path} is not base64"))?));
    }
    anyhow::ensure!(
        incoming.iter().any(|(p, _)| p == "mosio.json"),
        "E_CLOUD_BAD_ANSWER: the cloud video has no mosio.json; open it in Studio"
    );
    let media_paths: Vec<&str> =
        v.get("media").and_then(Value::as_array).into_iter().flatten().filter_map(|m| m.get("path").and_then(Value::as_str)).collect();
    let _held = crate::revision::lock(project)?;
    let store = crate::revision::Store::open(project)?;
    let (before, _) = store.commit("before pull from Mosio Cloud")?;
    let gone: Vec<String> = tree_files(project, &[])?
        .into_iter()
        .filter(|f| !incoming.iter().any(|(p, _)| p == f) && !media_paths.contains(&f.as_str()))
        .collect();
    for f in &gone {
        let _ = std::fs::remove_file(project.join(f));
    }
    let mut written = 0usize;
    for (path, data) in &incoming {
        let dst = project.join(path);
        if std::fs::read(&dst).ok().as_deref() == Some(data.as_slice()) {
            continue;
        }
        if let Some(dir) = dst.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("E_PULL_WRITE: cannot create {}", dir.display()))?;
        }
        crate::revision::atomic_write(project, &dst, data).with_context(|| format!("E_PULL_WRITE: cannot write {path}"))?;
        written += 1;
    }
    let mut media = 0usize;
    for m in v.get("media").and_then(Value::as_array).into_iter().flatten() {
        let (Some(path), Some(url)) = (m.get("path").and_then(Value::as_str), m.get("url").and_then(Value::as_str)) else { continue };
        anyhow::ensure!(path_ok(path), "E_CLOUD_BAD_ANSWER: Mosio Cloud sent a media path this project cannot take: {path:?}");
        let dst = project.join(path);
        let bytes = m.get("bytes").and_then(Value::as_u64);
        if bytes.is_some_and(|n| std::fs::metadata(&dst).is_ok_and(|md| md.len() == n)) {
            continue;
        }
        let staged = crate::lifecycle::Staged::next_to(&dst).or_else(|_| {
            std::fs::create_dir_all(dst.parent().unwrap_or(project))?;
            crate::lifecycle::Staged::next_to(&dst)
        })?;
        let mut f = std::fs::File::create(staged.path())?;
        let (status, _) = c.storage.get_to_writer(url, MAX_MEDIA_BYTES, &mut f)?;
        if status != 200 {
            bail!("E_PULL_MEDIA: downloading {path} answered HTTP {status}; run the pull again");
        }
        f.sync_all()?;
        drop(f);
        staged.publish(&dst)?;
        media += 1;
    }
    let (after, changed) =
        store.commit(&format!("pull from Mosio Cloud{}", version.as_deref().map(|v| format!(" ({v})")).unwrap_or_default()))?;
    write_link(project, &s.host, &link.id, version.as_deref())?;
    let studio = str_of(&v, "studio_url");
    eprintln!(
        "Pulled {} from Mosio Cloud: {written} file(s) updated, {} removed, {media} media downloaded.{}",
        link.id,
        gone.len(),
        if changed { format!(" Your previous files are revision {} (`mosio undo` goes back).", before.id) } else { String::new() }
    );
    Ok(json!({
        "ok": true,
        "project_id": link.id,
        "version": version,
        "written": written,
        "removed": gone,
        "media": media,
        "before": before.id,
        "revision": after.id,
        "changed": changed,
        "studio_url": studio,
    }))
}

#[cfg(test)]
#[path = "share_tests.rs"]
mod tests;
