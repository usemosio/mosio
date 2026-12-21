//! The cloud side of `mosio kit` (sync and extras): Mosio Cloud's `/v1/kits…` routes (docs/KIT-FORMAT.md, "CLI"), with
//! the credential of `mosio login` or `MOSIO_API_KEY`. Only these commands need an account. Signed file URLs are fetched
//! without the token and never printed.

use super::fonts;
use super::local::{self, BASE, DOC, Lock, LockFile};
use crate::login::{Http, percent_encode, pick_issuer};
use crate::safefs::Root;
use anyhow::{Context, Result, anyhow, bail, ensure};
use mosio_tools::kit;
use serde_json::{Value, json};
use std::path::Path;

/// Largest Kit file downloaded (logos and fonts are far smaller).
pub(crate) const MAX_FILE: u64 = 64 << 20;

/// Mosio Cloud's REST API with a credential.
pub(crate) struct Cloud {
    pub http: Http,
    /// the base of the REST routes (`https://app.mosio.me`)
    pub origin: String,
    /// the OAuth issuer the credential is for (recorded in the lock)
    pub issuer: String,
    token: String,
}

impl Cloud {
    pub(crate) fn connect(issuer: Option<&str>) -> Result<Cloud> {
        let iss = pick_issuer(issuer)?;
        let token = crate::login::cloud_credential(issuer)?;
        Ok(Cloud::new(Http::new(), crate::login::cloud_origin(&iss).to_string(), iss, token))
    }

    /// [`Cloud::connect`] for the command `cmd`: without a login the answer is `E_KIT_LOGIN`, not a network call.
    pub(crate) fn connect_for(cmd: &str, issuer: Option<&str>) -> Result<Cloud> {
        Cloud::connect(issuer).map_err(|e| login_required(cmd, e))
    }

    pub(crate) fn new(http: Http, origin: String, issuer: String, token: String) -> Cloud {
        Cloud { http, origin, issuer, token }
    }

    pub(crate) fn send(&self, method: &str, path: &str, body: Option<&Value>) -> Result<(u16, Value)> {
        self.http.json(method, &format!("{}{path}", self.origin), &self.token, body)
    }

    /// A `GET` that must succeed.
    pub(crate) fn get(&self, path: &str) -> Result<Value> {
        let (status, v) = self.send("GET", path, None)?;
        if (200..300).contains(&status) {
            return Ok(v);
        }
        Err(crate::cloud::cloud_error(status, &v))
    }

    /// The Kit's page in the dashboard.
    pub(crate) fn dashboard(&self, kit_id: &str) -> String {
        format!("{}/kit/{}", self.origin, percent_encode(kit_id))
    }
}

/// `E_KIT_LOGIN` for a missing credential; any other error as it is.
pub(crate) fn login_required(cmd: &str, e: anyhow::Error) -> anyhow::Error {
    if format!("{e:#}").contains("E_NOT_LOGGED_IN") {
        anyhow!(
            "E_KIT_LOGIN: `mosio kit {cmd}` syncs with Mosio Cloud; run `mosio login` first. Everything else in `mosio kit` works offline without an account."
        )
    } else {
        e
    }
}

/// Whether a `--kit` value names a Kit in Mosio Cloud (`brd_…`, `kit_…` or `default`) rather than a library Kit
/// (a slug of lower case letters, digits and `-`, which has no `_`).
pub(crate) fn is_cloud_id(s: &str) -> bool {
    s == "default" || s.contains('_')
}

/// The cloud Kit `pull` fetches: the one named, else the one the lock is linked to. Never an implicit default.
pub(crate) fn pull_id(kit: Option<&str>, lock: Option<&Lock>) -> Result<String> {
    match kit.map(str::trim).filter(|k| !k.is_empty()).map(str::to_string).or_else(|| lock.and_then(|l| l.kit_id.clone())) {
        Some(id) => Ok(id),
        None => bail!(
            "E_KIT_NONE_NAMED: name a Kit to pull: `mosio kit pull <id>` (`mosio kit list --cloud` shows them); `mosio kit pull default` takes the one your workspace suggests"
        ),
    }
}

pub(crate) fn kit_path(id: &str) -> String {
    format!("/v1/kits/{}", percent_encode(id))
}

/// `GET /v1/kits/{id}?rev=N`: the Kit, its revision, document and files.
pub(crate) fn fetch(cloud: &Cloud, id: &str, rev: Option<u64>) -> Result<Value> {
    let q = rev.map(|n| format!("?rev={n}")).unwrap_or_default();
    cloud.get(&format!("{}{q}", kit_path(id)))
}

pub(crate) fn document_of(v: &Value) -> Result<&str> {
    let d = v.get("document").and_then(Value::as_str).context("E_CLOUD_BAD_ANSWER: the cloud's answer has no document")?;
    ensure!(d.len() <= kit::MAX_BYTES, "E_CLOUD_BAD_ANSWER: the cloud sent a document larger than {} bytes", kit::MAX_BYTES);
    Ok(d)
}

fn revision_of(v: &Value) -> Result<u64> {
    v.pointer("/revision/n").and_then(Value::as_u64).context("E_CLOUD_BAD_ANSWER: the cloud's answer has no revision number")
}

/// The document of revision `rev` (the head when `None`).
pub(crate) fn fetch_document(cloud: &Cloud, id: &str, rev: Option<u64>) -> Result<String> {
    Ok(document_of(&fetch(cloud, id, rev)?)?.to_string())
}

/// What `pull` was asked to do.
#[derive(Default)]
pub(crate) struct PullOpts {
    pub kit: Option<String>,
    pub rev: Option<u64>,
    pub force: bool,
    pub merge: bool,
}

/// One file entry of the cloud's answer, checked.
struct RemoteFile {
    path: String,
    sha256: String,
    bytes: u64,
    url: String,
}

fn files_of(v: &Value) -> Result<Vec<RemoteFile>> {
    let mut out = Vec::new();
    for f in v.get("files").and_then(Value::as_array).into_iter().flatten() {
        let s = |k: &str| f.get(k).and_then(Value::as_str).map(str::to_string);
        let (Some(path), Some(sha256), Some(bytes), Some(url)) = (s("path"), s("sha256"), f.get("bytes").and_then(Value::as_u64), s("url"))
        else {
            bail!("E_CLOUD_BAD_ANSWER: a Kit file entry lacks path, sha256, bytes or url");
        };
        local::file_path(&path)?;
        ensure!(
            sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit()),
            "E_CLOUD_BAD_ANSWER: the Kit file {path} has no SHA-256"
        );
        ensure!(bytes <= MAX_FILE, "E_KIT_FILE: the Kit file {path} is {bytes} bytes, more than {MAX_FILE}");
        crate::login::check_url(&url, "a Kit file URL").map_err(|_| anyhow!("E_KIT_FILE: the download URL of {path} is not https"))?;
        out.push(RemoteFile { path, sha256: sha256.to_ascii_lowercase(), bytes, url });
    }
    Ok(out)
}

/// Pulls a revision into the project: the document, its files (checked by SHA-256), the base, the lock, then the theme.
/// Refuses to overwrite unpushed local edits unless `force`; with `merge` they are merged onto the pulled revision
/// section by section (`kit::merge3`).
pub(crate) fn pull_in(dir: &Path, root: &Root, cloud: &Cloud, o: &PullOpts, now: &str) -> Result<Value> {
    let lock = local::read_lock(root)?;
    let id = pull_id(o.kit.as_deref(), lock.as_ref())?;
    let v = fetch(cloud, &id, o.rev)?;
    let theirs = document_of(&v)?.to_string();
    let rev = revision_of(&v)?;
    let kit_id = v.pointer("/kit/id").and_then(Value::as_str).map_or_else(|| id.clone(), str::to_string);
    ensure!(kit_id != "default", "E_CLOUD_BAD_ANSWER: the cloud's answer does not name the Kit");
    let theirs_doc = local::parse(&theirs, "the pulled document")?;
    let name = v.pointer("/kit/name").and_then(Value::as_str).map_or_else(|| theirs_doc.core().name, str::to_string);

    let state = local::local_state(root)?;
    let mut merged = None;
    // an approved suggestion makes a revision whose document is what this copy already holds: nothing to lose or merge
    let already_there = local::read_doc(root)?.is_some_and(|d| local::sha256_hex(d.as_bytes()) == local::sha256_hex(theirs.as_bytes()));
    if state.has_doc && state.modified && !already_there {
        let edits = "kit/kit.md has edits that are not in the cloud";
        if o.merge {
            let Some(l) = lock.as_ref().filter(|l| l.kit_id.is_some()) else {
                bail!(
                    "E_KIT_LOCAL_CHANGES: kit/kit.md was not pulled from the cloud, so there is nothing to merge it with; move it away or use --force"
                )
            };
            ensure!(
                l.kit_id.as_deref() == Some(kit_id.as_str()),
                "E_KIT_LOCAL_CHANGES: {edits} and belong to another Kit ({}); push them or use --force",
                l.kit_id.as_deref().unwrap_or("")
            );
            let base = local::read_base(root, l)?.with_context(|| {
                format!("E_KIT_NO_BASE: {BASE} is missing or was edited, so the edits cannot be merged; use --force to drop them")
            })?;
            let ours = local::read_doc(root)?.unwrap_or_default();
            match kit::merge3(&local::parse(&base, BASE)?, &local::parse(&ours, DOC)?, &theirs_doc) {
                Ok(t) => merged = Some(t),
                Err(c) => {
                    let what: Vec<String> = c.front.iter().cloned().chain(c.sections.iter().map(|s| format!("## {s}"))).collect();
                    bail!(
                        "E_KIT_MERGE_CONFLICT: your edits and r{rev} both change {}; edit kit/kit.md by hand, or pull with --force to take r{rev}",
                        what.join(", ")
                    );
                }
            }
        } else if !o.force {
            bail!(
                "E_KIT_LOCAL_CHANGES: {edits}; push them first (`mosio kit push`), merge them (`mosio kit pull --merge`), or drop them (`--force`)"
            );
        }
    }

    // files first: a failed download leaves the document and the lock as they were
    let files = files_of(&v)?;
    let mut downloaded = 0;
    let mut lock_files = Vec::new();
    for f in &files {
        let rel = local::file_path(&f.path)?;
        let have = root.read(&rel, MAX_FILE)?.is_some_and(|b| local::sha256_hex(&b) == f.sha256);
        if !have {
            let (status, bytes) = cloud.http.get_bytes(&f.url, f.bytes + 1)?;
            ensure!(status == 200, "E_KIT_FILE: downloading {} answered HTTP {status}; pull again (the links last 15 minutes)", f.path);
            ensure!(
                bytes.len() as u64 == f.bytes && local::sha256_hex(&bytes) == f.sha256,
                "E_KIT_FILE_HASH: {} does not match its SHA-256 or size; nothing was written for it",
                f.path
            );
            root.write_atomic(&rel, &bytes, false)?;
            downloaded += 1;
        }
        lock_files.push(LockFile { path: f.path.clone(), sha256: f.sha256.clone(), bytes: f.bytes });
    }
    let mut removed = Vec::new();
    for old in lock.as_ref().map(|l| l.files.as_slice()).unwrap_or_default() {
        if !lock_files.iter().any(|n| n.path == old.path)
            && let Ok(rel) = local::file_path(&old.path)
            && dir.join(&rel).is_file()
        {
            root.remove_file(&rel)?;
            removed.push(old.path.clone());
        }
    }

    let doc_text = merged.as_deref().unwrap_or(&theirs);
    root.write_atomic(Path::new(DOC), doc_text.as_bytes(), false)?;
    root.write_atomic(Path::new(BASE), theirs.as_bytes(), false)?;
    let new_lock = Lock {
        format: kit::FORMAT.into(),
        kit_id: Some(kit_id.clone()),
        name: name.clone(),
        revision: Some(rev),
        issuer: Some(cloud.issuer.clone()),
        pulled_at: now.into(),
        document_sha256: local::sha256_hex(theirs.as_bytes()),
        proposed_sha256: None,
        source: lock.as_ref().filter(|l| l.kit_id.as_deref() == Some(kit_id.as_str())).and_then(|l| l.source.clone()),
        files: lock_files,
        fonts: lock.as_ref().map(|l| l.fonts.clone()).unwrap_or_default(),
    };
    local::write_lock(root, &new_lock)?;
    let file_count = new_lock.files.len();
    // we are online: a font Mosio does not bundle is brought into assets/kit/fonts, so renders stay offline
    let mut fonts_lock = Some(new_lock);
    let font_report = fonts::bring(root, &local::parse(doc_text, DOC)?.core(), &mut fonts_lock)?;
    // a library Kit has no project to write a theme into: `mosio kit use` does that
    let applied = if local::has_manifest(root) { local::apply_in(root)? } else { None };
    Ok(json!({
        "ok": true,
        "kit_id": kit_id,
        "name": name,
        "revision": rev,
        "issuer": cloud.issuer,
        "document": DOC,
        "merged": merged.is_some(),
        "files": file_count,
        "downloaded": downloaded,
        "fonts": font_report.to_json(),
        "removed": removed,
        "apply": applied.unwrap_or_else(|| json!({ "applied": false, "reason": "this is not a project, or the Kit has no colors.primary" })),
    }))
}

/// Whether `push` and `restore` save a revision at once or leave a suggestion for a person to approve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gate {
    /// at a terminal: show the diff, ask y/N
    Ask,
    /// at a terminal with `--yes`
    Apply,
    /// not at a terminal (an agent, a script, CI): the cloud stores a pending suggestion
    Suggest,
}

/// Only a person at a terminal (stdin and stdout both a TTY) can save a revision directly; `--yes` skips the question
/// there and nowhere else.
pub(crate) fn gate(stdin_tty: bool, stdout_tty: bool, yes: bool) -> Gate {
    match (stdin_tty && stdout_tty, yes) {
        (false, _) => Gate::Suggest,
        (true, true) => Gate::Apply,
        (true, false) => Gate::Ask,
    }
}

/// A y/N answer: only `y` or `yes` says yes.
pub(crate) fn confirmed(answer: &str) -> bool {
    matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

/// A document ready to send: as the next revision of a linked Kit, or as a new Kit (`lock.kit_id` is `None`).
#[derive(Debug)]
pub(crate) struct Prepared {
    pub lock: Lock,
    pub document: String,
    pub name: String,
    pub diff: kit::Diff,
}

impl Prepared {
    /// Whether this creates the Kit in the cloud (`POST /v1/kits`) rather than adding a revision.
    pub(crate) fn creates(&self) -> bool {
        self.lock.kit_id.is_none()
    }
}

fn require_linked(root: &Root) -> Result<(Lock, String)> {
    let lock = local::read_lock(root)?.context(
        "E_KIT_NOT_PULLED: this Kit is not linked to Mosio Cloud (no kit/kit.lock.json); `mosio kit push` creates it there, or `mosio kit pull <id>` copies one",
    )?;
    let id = lock.kit_id.clone().context(
        "E_KIT_NOT_PULLED: this Kit is not linked to Mosio Cloud; `mosio kit push` creates it there, or `mosio kit pull <id>` copies one",
    )?;
    Ok((lock, id))
}

fn base_doc(root: &Root, lock: &Lock) -> Result<kit::KitDoc> {
    match local::read_base(root, lock)? {
        Some(b) => local::parse(&b, BASE),
        None => local::parse("", BASE),
    }
}

pub(crate) fn valid(text: &str, what: &str) -> Result<kit::KitDoc> {
    let (doc, issues) = local::check_text(text);
    if let (Some(d), true) = (doc, issues.is_empty()) {
        return Ok(d);
    }
    let list: Vec<String> = issues.iter().map(|i| format!("{} {}: {}", i.path, i.code, i.message)).collect();
    bail!("E_KIT_INVALID: {what} has {} problem(s): {}; run `mosio kit check`", issues.len(), list.join("; "))
}

/// The local document as the next revision, or, when the copy is not linked to the cloud, as a new Kit; `None` when it
/// is the revision the lock names (nothing to push).
pub(crate) fn prepare_push(root: &Root) -> Result<Option<Prepared>> {
    let document = local::read_doc(root)?
        .with_context(|| format!("E_KIT_NOT_FOUND: {DOC} is missing; run `mosio kit init` or `mosio kit use NAME`"))?;
    let doc = valid(&document, DOC)?;
    let lock = match local::read_lock(root)? {
        Some(l) => l,
        None => Lock::local(&doc.core().name, "", String::new(), None),
    };
    if lock.kit_id.is_some() && local::sha256_hex(document.as_bytes()) == lock.document_sha256 {
        return Ok(None);
    }
    let diff = kit::diff(&base_doc(root, &lock)?, &doc);
    Ok(Some(Prepared { name: doc.core().name, lock, document, diff }))
}

/// Revision `rev` as the next revision (a restore); `None` when the head already is that document.
pub(crate) fn prepare_restore(root: &Root, cloud: &Cloud, rev: u64, force: bool) -> Result<Option<Prepared>> {
    let (lock, id) = require_linked(root)?;
    let state = local::local_state(root)?;
    if state.has_doc && state.modified && !force {
        bail!("E_KIT_LOCAL_CHANGES: kit/kit.md has edits that are not in the cloud; push them first, or use --force to drop them");
    }
    let document = fetch_document(cloud, &id, Some(rev))?;
    let doc = local::parse(&document, &format!("r{rev}"))?;
    if local::sha256_hex(document.as_bytes()) == lock.document_sha256 {
        return Ok(None);
    }
    let diff = kit::diff(&base_doc(root, &lock)?, &doc);
    Ok(Some(Prepared { name: doc.core().name, lock, document, diff }))
}

/// The body of `POST /v1/kits/{id}/revisions`.
pub(crate) fn push_body(base_rev: u64, document: &str, reason: &str, apply: bool) -> Value {
    let mut b = json!({ "base_rev": base_rev, "document": document, "apply": apply });
    if !reason.trim().is_empty() {
        b["reason"] = json!(reason.trim());
    }
    b
}

/// The body of `POST /v1/kits` (a Kit made locally, created in the cloud).
pub(crate) fn create_body(document: &str, reason: &str, apply: bool) -> Value {
    let mut b = json!({ "document": document, "apply": apply });
    if !reason.trim().is_empty() {
        b["reason"] = json!(reason.trim());
    }
    b
}

/// What the cloud wants a person to approve: a 202 answer. `waiting` is set when `apply` was sent and the workspace
/// still holds the change for approval (`approval_required`).
fn pending_answer(cloud: &Cloud, v: &Value, kit_id: Option<&str>, apply: bool, changes: Vec<String>) -> Value {
    let sid = v.pointer("/suggestion/id").and_then(Value::as_str).unwrap_or_default().to_string();
    let waiting = apply && v.get("approval_required").and_then(Value::as_bool) == Some(true);
    let mut url = match kit_id {
        Some(id) => cloud.dashboard(id),
        None => format!("{}/kit", cloud.origin),
    };
    if !sid.is_empty() {
        url.push_str(&format!("?suggestion={}", percent_encode(&sid)));
    }
    json!({
        "ok": true,
        "saved": false,
        "kit_id": kit_id,
        "suggestion": sid,
        "approve_at": url,
        "approval_required": waiting,
        "changes": changes,
        "message": if waiting {
            "this workspace requires approval: it changes nothing until a person approves it in the dashboard"
        } else {
            "sent as a suggestion: it changes nothing until a person approves it in the dashboard"
        },
    })
}

fn refused(status: u16, v: &Value) -> anyhow::Error {
    match status {
        400 | 422 => {
            let issues: Vec<String> = v
                .pointer("/details/issues")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|i| format!("{} {}", i["path"].as_str().unwrap_or(""), i["message"].as_str().unwrap_or("")))
                .collect();
            anyhow!(
                "E_KIT_INVALID: the cloud refused the document: {}",
                if issues.is_empty() { v["message"].to_string() } else { issues.join("; ") }
            )
        }
        _ => crate::cloud::cloud_error(status, v),
    }
}

/// Sends a prepared document. `apply` saves it as a revision (201); without it the cloud keeps a pending suggestion
/// (202) that a person approves in the dashboard; a 202 with `approval_required` answers `apply` in a workspace that
/// requires approval. On a revision the document, base, lock and (in a project) theme are updated. A Kit that is not
/// linked yet is created with `POST /v1/kits`; on 201 the lock gets its id, revision and issuer, on 202 it stays local.
pub(crate) fn send(root: &Root, cloud: &Cloud, p: &Prepared, reason: &str, apply: bool) -> Result<Value> {
    let (status, v) = match &p.lock.kit_id {
        Some(id) => {
            let path = format!("{}/revisions", kit_path(id));
            cloud.send("POST", &path, Some(&push_body(p.lock.revision.unwrap_or(0), &p.document, reason, apply)))?
        }
        None => cloud.send("POST", "/v1/kits", Some(&create_body(&p.document, reason, apply)))?,
    };
    match status {
        200 | 201 => {
            let n = revision_of(&v)?;
            let kit_id = match &p.lock.kit_id {
                Some(id) => id.clone(),
                None => v
                    .pointer("/kit/id")
                    .and_then(Value::as_str)
                    .context("E_CLOUD_BAD_ANSWER: the cloud's answer has no Kit id")?
                    .to_string(),
            };
            if local::read_doc(root)?.as_deref() != Some(p.document.as_str()) {
                root.write_atomic(Path::new(DOC), p.document.as_bytes(), false)?;
            }
            root.write_atomic(Path::new(BASE), p.document.as_bytes(), false)?;
            let mut lock = Lock {
                kit_id: Some(kit_id.clone()),
                revision: Some(n),
                issuer: Some(cloud.issuer.clone()),
                name: p.name.clone(),
                document_sha256: local::sha256_hex(p.document.as_bytes()),
                proposed_sha256: None,
                ..p.lock.clone()
            };
            if p.creates() {
                lock.pulled_at = super::now();
            }
            local::write_lock(root, &lock)?;
            let applied = if local::has_manifest(root) { local::apply_in(root)? } else { None };
            Ok(json!({
                "ok": true,
                "saved": true,
                "created": p.creates(),
                "kit_id": kit_id,
                "revision": n,
                "changes": p.diff.summary(),
                "dashboard": cloud.dashboard(&kit_id),
                "apply": applied.unwrap_or(Value::Null),
            }))
        }
        202 => {
            // remember what was proposed: `status` says it waits for approval, and once a person approves it the cloud's
            // new revision is the document this copy holds, so `pull` fast-forwards
            if p.lock.kit_id.is_some() {
                let lock = Lock { proposed_sha256: Some(local::sha256_hex(p.document.as_bytes())), ..p.lock.clone() };
                local::write_lock(root, &lock)?;
            }
            Ok(pending_answer(cloud, &v, p.lock.kit_id.as_deref(), apply, p.diff.summary()))
        }
        409 => {
            let head = v.pointer("/details/head_rev").or_else(|| v.get("head_rev")).and_then(Value::as_u64);
            let head = head.map(|h| format!("r{h}")).unwrap_or_else(|| "a newer revision".into());
            bail!(
                "E_KIT_CONFLICT: the Kit is at {head} in the cloud and this copy is r{}; run `mosio kit pull --merge`, then push again",
                p.lock.revision.unwrap_or(0)
            )
        }
        _ => Err(refused(status, &v)),
    }
}

/// The cloud's head revision of the Kit the lock names.
pub(crate) fn cloud_head(cloud: &Cloud, lock: &Lock) -> Result<Value> {
    let id = lock.kit_id.as_deref().context("E_KIT_NOT_PULLED: this Kit is not linked to Mosio Cloud")?;
    let v = fetch(cloud, id, None)?;
    let head = v.pointer("/kit/head_rev").and_then(Value::as_u64).or_else(|| v.pointer("/revision/n").and_then(Value::as_u64));
    let pending = v.pointer("/kit/pending").and_then(Value::as_u64);
    Ok(json!({
        "head_rev": head,
        "behind": head.map(|h| h.saturating_sub(lock.revision.unwrap_or(0))),
        "pending": pending,
        "url": cloud.dashboard(id),
    }))
}
