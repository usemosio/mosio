//! Revision Integration: agent changes become proposals, never silent writes.
//!
//! Trust boundaries:
//! - The **base** is a host snapshot of the real project (path → BLAKE3, bytes in the host content store), taken
//!   when the workspace is (re)created. Workspace revision data is never trusted or used by the host.
//! - A **proposal** is a host snapshot of the workspace (no-follow reads), stored as blobs in the host content store
//!   outside every jail. Its `digest` binds the reviewed content: BLAKE3 over the base tree id and every
//!   `(path, kind, base_digest, new_digest)`. The UI shows it and approval must quote it.
//! - **Apply** re-verifies the digest, confines every path, verifies every blob against its digest, checks each
//!   file against its base in the project, and writes atomically under the Core's project lock. Before
//!   writing, the project state is committed as a Core revision, so revert is a Core rollback to a revision id the
//!   host recorded itself.
//! - Core commands over agent-derived trees (edits in the workspace, the semantic diff) run jailed.

use crate::core::{self, Cancel, Core, ProjectLock, RevisionMode};
use crate::error::{AResult, AgentError, E_ALREADY_RESOLVED, E_INVALID_ARGUMENT, E_NOT_FOUND, E_REVISION_CONFLICT};
use crate::permission::valid_ident;
use crate::snapshot;
use crate::store::{self, agent_dir, now_ms, valid_id, write_atomic};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

const CORE_T: Duration = Duration::from_secs(120);
const LOCK_WAIT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum EditOp {
    Text {
        id: String,
        text: String,
    },
    Style {
        id: String,
        prop: String,
        value: String,
    },
    /// Replace a declared asset with a file the agent placed in its workspace.
    Asset {
        asset: String,
        file: String,
    },
}

impl EditOp {
    fn validate(&self) -> AResult<()> {
        let bad = |m: &str| Err(AgentError::new(E_INVALID_ARGUMENT, m.to_string()));
        match self {
            EditOp::Text { id, text } if !valid_ident(id, 128) || text.len() > 4000 => bad("text op: invalid id or text longer than 4000"),
            EditOp::Style { id, prop, value }
                if !valid_ident(id, 128)
                    || prop.is_empty()
                    || !prop.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                    || value.len() > 300
                    || value.contains(['"', ';', '<', '>', '\n']) =>
            {
                bad("style op: invalid id, property or value")
            }
            EditOp::Asset { asset, file } if !valid_ident(asset, 256) || snapshot::confine_rel(file, false).is_err() => {
                bad("asset op: invalid asset or file")
            }
            _ => Ok(()),
        }
    }

    /// Core argv; the workspace path is the jail's working directory, file paths stay relative to it.
    fn args(&self, ws: &Path) -> Vec<String> {
        let w = core::s(ws);
        match self {
            EditOp::Text { id, text } => vec!["edit".into(), w, "text".into(), "--".into(), id.clone(), text.clone()],
            EditOp::Style { id, prop, value } => {
                vec!["edit".into(), w, "style".into(), "--".into(), id.clone(), prop.clone(), value.clone()]
            }
            EditOp::Asset { asset, file } => vec!["edit".into(), w, "asset".into(), "--".into(), asset.clone(), core::s(ws.join(file))],
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Pending,
    Applied,
    Rejected,
    Conflict,
    Reverted,
    /// Writes are in progress (or the host stopped during them): the pre-apply revision is recorded.
    Applying,
    /// The apply did not complete; see `failure`. Never re-approved; revert rolls back to the pre-apply revision.
    ApplyFailed,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FileChange {
    pub path: String,
    pub kind: String,
    pub base_digest: Option<String>,
    pub new_digest: Option<String>,
    /// The file changed beyond element text (markup, style, script, data).
    #[serde(default)]
    pub code_changed: bool,
    /// Risky constructs on added lines: script, link, import, url, remote URL, event handler, …
    #[serde(default)]
    pub flags: Vec<String>,
    /// Up to 60 removed (`- `) and added (`+ `) lines.
    #[serde(default)]
    pub residual: Vec<String>,
}

/// Host snapshot of the project a workspace was created from.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Base {
    pub tree: String,
    pub files: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Proposal {
    pub id: String,
    pub session_id: String,
    pub title: String,
    pub rationale: String,
    pub status: Status,
    /// Project tree id the change was made against (the Core's revision id for that tree).
    pub base_revision: String,
    /// Content digest the human approves (BLAKE3, hex).
    pub digest: String,
    /// Short form of `digest`, for display.
    pub revision: String,
    pub ops: Vec<EditOp>,
    pub changes: Vec<FileChange>,
    /// Agent configuration files the agent wrote; never part of a proposal.
    #[serde(default)]
    pub excluded: Vec<String>,
    /// Core semantic diff (`mosio diff`): element-level before/after by semantic id.
    pub diff: Value,
    pub scenes: Vec<String>,
    /// The user requests behind this proposal and the model that made it; recorded with the applied revision.
    #[serde(default)]
    pub prompt: Vec<String>,
    #[serde(default)]
    pub model: Option<String>,
    pub conflicts: Vec<Value>,
    pub pre_apply_revision: Option<String>,
    /// Digests of the changed paths in the pre-apply revision (`None`: absent), recorded with the intent so recovery
    /// can tell the proposal's writes from anything else that changed.
    #[serde(default)]
    pub pre_files: BTreeMap<String, Option<String>>,
    /// Files that were merged onto a project that had moved since the base (`mosio merge-file`): path -> digest of the
    /// merged content (`None`: the merge deleted it). What is written for these paths instead of `new_digest`.
    #[serde(default)]
    pub merged: BTreeMap<String, Option<String>>,
    pub applied_revision: Option<String>,
    /// Why an apply did not complete: `{ "error", "rolled_back", "at_ms" }`.
    #[serde(default)]
    pub failure: Option<Value>,
    pub created_ms: u64,
    pub updated_ms: u64,
}

impl Proposal {
    /// What the applied revision records about why it was made.
    fn intent(&self) -> Intent {
        Intent::of_turn(&self.prompt, self.model.as_deref())
    }
}

/// The digest a human approves: base tree + every change, in path order.
pub fn content_digest(base_tree: &str, changes: &[FileChange]) -> String {
    let mut h = blake3::Hasher::new();
    h.update(b"mosio.proposal/1\n");
    h.update(base_tree.as_bytes());
    let mut c: Vec<&FileChange> = changes.iter().collect();
    c.sort_by(|a, b| a.path.cmp(&b.path));
    for ch in c {
        for part in [ch.path.as_str(), ch.kind.as_str(), ch.base_digest.as_deref().unwrap_or("-"), ch.new_digest.as_deref().unwrap_or("-")]
        {
            h.update(b"\0");
            h.update(part.as_bytes());
        }
    }
    h.finalize().to_hex().to_string()
}

fn dir(project: &Path, id: &str) -> PathBuf {
    agent_dir(project).join("proposals").join(id)
}

#[expect(clippy::disallowed_methods, reason = "host-owned proposal store")]
pub fn load(project: &Path, id: &str) -> AResult<Proposal> {
    if !valid_id(id) {
        return Err(AgentError::new(E_NOT_FOUND, "invalid proposal id"));
    }
    let b = std::fs::read(dir(project, id).join("proposal.json")).map_err(|_| AgentError::new(E_NOT_FOUND, format!("no proposal {id}")))?;
    Ok(serde_json::from_slice(&b)?)
}

fn save(project: &Path, p: &Proposal) -> AResult<()> {
    let d = dir(project, &p.id);
    store::mkdir_private(&d)?;
    write_atomic(&d.join("proposal.json"), &serde_json::to_vec_pretty(p)?)?;
    Ok(())
}

#[expect(clippy::disallowed_methods, reason = "host-owned proposal store")]
pub fn list(project: &Path, session: Option<&str>) -> Vec<Proposal> {
    let mut v: Vec<Proposal> = std::fs::read_dir(agent_dir(project).join("proposals"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| serde_json::from_slice::<Proposal>(&std::fs::read(e.path().join("proposal.json")).ok()?).ok())
        .filter(|p| session.is_none_or(|s| p.session_id == s))
        .collect();
    v.sort_by_key(|p| p.created_ms);
    v
}

// ------------------------------------------------------------------------------------------------ workspace

fn base_path(project: &Path, sid: &str) -> PathBuf {
    store::session_dir(project, sid).join("base.json")
}

#[expect(clippy::disallowed_methods, reason = "host-owned session state")]
pub fn load_base(project: &Path, sid: &str) -> AResult<Base> {
    Ok(serde_json::from_slice(
        &std::fs::read(base_path(project, sid)).map_err(|_| AgentError::new(E_NOT_FOUND, "session has no base snapshot"))?,
    )?)
}

/// (Re)create the session workspace as a fresh directory from a host snapshot of the project. A previous workspace
/// is moved aside (rename never follows symlinks), so nothing the agent planted in it is ever written through.
/// Agent configuration files are not copied.
#[expect(
    clippy::disallowed_methods,
    reason = "moves and removes the host-chosen workspace dir itself (rename and remove_dir_all never follow symlinks)"
)]
pub fn sync_workspace(project: &Path, sid: &str) -> AResult<Base> {
    let ws = store::workspace_dir(project, sid);
    let prev = ws.with_file_name(format!("{sid}.prev"));
    if prev.exists() {
        std::fs::remove_dir_all(&prev)?;
    }
    if std::fs::symlink_metadata(&ws).is_ok() {
        std::fs::rename(&ws, &prev)?;
    }
    store::mkdir_private(&ws)?;
    let blobs = store::blobs_dir(project);
    let (proj, wsr) = (crate::fsat::Root::open(project)?, crate::fsat::Root::open(&ws)?);
    let mut files = BTreeMap::new();
    for rel in snapshot::walk(project)? {
        if snapshot::is_agent_config(&rel) {
            files.insert(rel.clone(), proj.hash(&rel)?);
            continue;
        }
        // Small files go through the content store (proposal diffs need their base bytes); large ones (media) are
        // copied fd to fd and hashed on the way, never held in memory or duplicated in the store.
        let mut f = proj.open_file(&rel)?;
        let d = if f.metadata()?.len() <= snapshot::INLINE_MAX {
            let mut b = Vec::new();
            std::io::Read::read_to_end(&mut std::io::Read::take(&mut f, snapshot::INLINE_MAX + 1), &mut b)?;
            wsr.write(&rel, &b)?;
            snapshot::put(&blobs, &b)?
        } else {
            wsr.write_from(&rel, &mut f, None)?
        };
        files.insert(rel, d);
    }
    let base = Base { tree: core::tree_id(&files), files };
    store::mkdir_private(&store::session_dir(project, sid))?;
    write_atomic(&base_path(project, sid), &serde_json::to_vec(&base)?)?;
    Ok(base)
}

/// Copy one workspace into a fresh one (fork), reading the source without following symlinks.
#[expect(clippy::disallowed_methods, reason = "copies the host-owned base snapshot record")]
pub fn copy_workspace(project: &Path, from_sid: &str, to_sid: &str) -> AResult<()> {
    let src = store::workspace_dir(project, from_sid);
    let dst = store::workspace_dir(project, to_sid);
    store::mkdir_private(&dst)?;
    let (s, d) = (crate::fsat::Root::open_agent(&src)?, crate::fsat::Root::open(&dst)?);
    for rel in snapshot::walk(&src)? {
        if snapshot::is_agent_config(&rel) || snapshot::confine_rel(&rel, false).is_err() {
            continue;
        }
        if let Ok(mut f) = s.open_file(&rel) {
            d.write_from(&rel, &mut f, None)?;
        }
    }
    std::fs::copy(base_path(project, from_sid), base_path(project, to_sid))?;
    Ok(())
}

/// Workspace state as a host snapshot: (path → digest without agent config, excluded config paths). Small files are
/// stored whole; a large file is hashed by streaming and stored (fd to fd) only when it differs from the base.
fn snapshot_workspace(project: &Path, ws: &Path, base: &Base) -> AResult<(BTreeMap<String, String>, Vec<String>)> {
    let blobs = store::blobs_dir(project);
    let r = crate::fsat::Root::open_agent(ws)?;
    let (mut m, mut excluded) = (BTreeMap::new(), Vec::new());
    for rel in snapshot::walk(ws)? {
        if snapshot::is_agent_config(&rel) {
            excluded.push(rel);
            continue;
        }
        snapshot::confine_rel(&rel, false)?;
        let d = if r.open_file(&rel)?.metadata()?.len() <= snapshot::INLINE_MAX {
            snapshot::put(&blobs, &r.read(&rel, snapshot::INLINE_MAX)?)?
        } else {
            let d = r.hash(&rel)?;
            if base.files.get(&rel) == Some(&d) { d } else { snapshot::put_file(&blobs, &r, &rel)? }
        };
        m.insert(rel, d);
    }
    Ok((m, excluded))
}

pub fn diff_maps(a: &BTreeMap<String, String>, b: &BTreeMap<String, String>) -> Vec<FileChange> {
    let keys: std::collections::BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    keys.into_iter()
        .filter(|k| a.get(*k) != b.get(*k))
        .map(|k| FileChange {
            path: k.clone(),
            kind: match (a.get(k), b.get(k)) {
                (None, _) => "added",
                (_, None) => "deleted",
                _ => "modified",
            }
            .into(),
            base_digest: a.get(k).cloned(),
            new_digest: b.get(k).cloned(),
            code_changed: false,
            flags: vec![],
            residual: vec![],
        })
        .collect()
}

/// Core semantic diff computed in a fresh, host-written shadow tree (jailed), never in the workspace.
#[expect(clippy::disallowed_methods, reason = "removes the host-owned shadow tree")]
async fn semantic_diff(core: &Core, project: &Path, pid: &str, changes: &[FileChange]) -> Value {
    let shadow = agent_dir(project).join("shadow").join(pid);
    let blobs = store::blobs_dir(project);
    let r: AResult<Value> = async {
        store::mkdir_private(&shadow)?;
        // a shadow tree holds only the changed files, so it has no mosio.json: mark it as a revision store
        store::mkdir_private(&shadow.join(".mosio"))?;
        let write_side = |pick: fn(&FileChange) -> Option<&String>| -> AResult<()> {
            for c in changes {
                match pick(c) {
                    // A large unchanged base file is not in the store; the semantic diff is about scenes anyway.
                    Some(d) if snapshot::blob_len(&blobs, d).is_none() => {}
                    Some(d) => snapshot::write_blob(&shadow, &c.path, &blobs, d)?,
                    None => snapshot::remove_from(&shadow, &c.path)?,
                }
            }
            Ok(())
        };
        let commit = |msg: &str| {
            let a = vec!["commit".into(), core::s(&shadow), "-m".into(), msg.into()];
            let shadow = shadow.clone();
            async move { core.run_ws(&shadow, &a, CORE_T, &Cancel::default()).await }
        };
        write_side(|c| c.base_digest.as_ref())?;
        let a = commit("base").await?.get("revision").and_then(Value::as_str).unwrap_or_default().to_string();
        write_side(|c| c.new_digest.as_ref())?;
        let b = commit("proposal").await?.get("revision").and_then(Value::as_str).unwrap_or_default().to_string();
        core.run_ws(&shadow, &["diff".into(), core::s(&shadow), a, b], CORE_T, &Cancel::default()).await
    }
    .await;
    let _ = std::fs::remove_dir_all(&shadow);
    r.unwrap_or_else(|e| json!({ "error": e }))
}

/// Create a proposal from structured edits (applied to the workspace, jailed) and/or whatever the agent already
/// changed in the workspace since the base.
#[expect(clippy::too_many_arguments, reason = "one argument per proposal field")]
pub async fn create(
    core: &Core,
    project: &Path,
    session: &str,
    ws: &Path,
    base: &Base,
    ops: Vec<EditOp>,
    title: &str,
    rationale: &str,
    intent: &Intent,
) -> AResult<Proposal> {
    if title.trim().is_empty() || title.len() > 200 || rationale.len() > 4000 || ops.len() > 50 {
        return Err(AgentError::new(E_INVALID_ARGUMENT, "title 1..200 chars, rationale ≤ 4000 chars, at most 50 ops"));
    }
    for o in &ops {
        o.validate()?;
    }
    let mut scenes = Vec::new();
    for o in &ops {
        // Jailed: a hostile manifest or symlink can only affect the workspace. No rollback on failure:
        // the workspace is the agent's own scratch space and the proposal is simply not created.
        let v = core.run_ws(ws, &o.args(ws), CORE_T, &Cancel::default()).await?;
        scenes.extend(
            v.pointer("/edited/scenes").and_then(Value::as_array).into_iter().flatten().filter_map(|s| s.as_str().map(str::to_string)),
        );
    }
    let (new_files, excluded) = snapshot_workspace(project, ws, base)?;
    let base_files: BTreeMap<String, String> =
        base.files.iter().filter(|(k, _)| !snapshot::is_agent_config(k)).map(|(k, v)| (k.clone(), v.clone())).collect();
    let mut changes = diff_maps(&base_files, &new_files);
    if changes.is_empty() {
        return Err(AgentError::new(E_INVALID_ARGUMENT, "the proposal changes nothing relative to its base")
            .fix("make an edit first")
            .details(json!({ "excluded": excluded })));
    }
    let blobs = store::blobs_dir(project);
    let inline = |d: &Option<String>| d.as_ref().is_none_or(|d| snapshot::blob_len(&blobs, d).is_some_and(|n| n <= snapshot::INLINE_MAX));
    for c in &mut changes {
        if !(inline(&c.base_digest) && inline(&c.new_digest)) {
            // Media-sized file: not analysed as text, but always marked on the card.
            (c.code_changed, c.flags, c.residual) = (false, vec!["large file".into()], vec![]);
            continue;
        }
        let before = c.base_digest.as_ref().map(|d| snapshot::get(&blobs, d)).transpose()?;
        let after = c.new_digest.as_ref().map(|d| snapshot::get(&blobs, d)).transpose()?;
        let (code, flags, residual) = snapshot::analyse(&c.path, before.as_deref(), after.as_deref());
        (c.code_changed, c.flags, c.residual) = (code, flags, residual);
    }
    let id = format!("prop_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
    let diff = semantic_diff(core, project, &id, &changes).await;
    scenes.sort();
    scenes.dedup();
    let digest = content_digest(&base.tree, &changes);
    let now = now_ms();
    let p = Proposal {
        id,
        session_id: session.into(),
        title: title.trim().into(),
        rationale: rationale.into(),
        status: Status::Pending,
        base_revision: base.tree.clone(),
        revision: digest[..16].to_string(),
        digest,
        ops,
        changes,
        excluded,
        diff,
        scenes,
        prompt: intent.prompt.clone(),
        model: intent.model.clone(),
        conflicts: vec![],
        pre_apply_revision: None,
        pre_files: BTreeMap::new(),
        merged: BTreeMap::new(),
        applied_revision: None,
        failure: None,
        created_ms: now,
        updated_ms: now,
    };
    save(project, &p)?;
    Ok(p)
}

/// Files the project changed since the proposal's base, which the proposal also changes.
pub fn conflicts(project: &Path, p: &Proposal) -> AResult<Vec<Value>> {
    Ok(conflicts_against(&core::tree(project)?, p))
}

/// What the apply writes for a change: the merged content when the file was merged, else the proposal's own.
fn target_of<'a>(p: &'a Proposal, c: &'a FileChange) -> Option<&'a String> {
    match p.merged.get(&c.path) {
        Some(m) => m.as_ref(),
        None => c.new_digest.as_ref(),
    }
}

/// Merge every conflicting file of `p` onto the project's current content with the Core (`mosio merge-file`: base =
/// the agent's base, ours = the project now, theirs = the proposal). `None` when any of them cannot be merged, or the
/// Core has no `merge-file`. The merged bytes are put in the host's content store, so the write loop treats them like
/// any other proposal content.
async fn auto_merge(
    core: &Core,
    project: &Path,
    blobs: &Path,
    p: &Proposal,
    now: &BTreeMap<String, String>,
) -> Option<BTreeMap<String, Option<String>>> {
    let tmp = tempfile::tempdir().ok()?;
    let mut out = BTreeMap::new();
    for (i, ch) in p.changes.iter().enumerate() {
        let cur = now.get(&ch.path);
        if cur == ch.base_digest.as_ref() || cur == ch.new_digest.as_ref() {
            continue;
        }
        let side = |name: &str, bytes: Option<Vec<u8>>| -> Option<String> {
            match bytes {
                None => Some("-".to_string()),
                Some(b) => {
                    let rel = format!("{i}-{name}");
                    snapshot::write_into(tmp.path(), &rel, &b).ok()?;
                    Some(core::s(tmp.path().join(rel)))
                }
            }
        };
        let base = ch.base_digest.as_ref().map(|d| snapshot::get(blobs, d)).transpose().ok()?;
        let theirs = ch.new_digest.as_ref().map(|d| snapshot::get(blobs, d)).transpose().ok()?;
        let ours = match cur {
            Some(_) => Some(snapshot::read_confined(project, &ch.path).ok()?),
            None => None,
        };
        let dst = tmp.path().join(format!("{i}-out"));
        let args: Vec<String> = vec![
            "merge-file".into(),
            "--path".into(),
            ch.path.clone(),
            "--base".into(),
            side("base", base)?,
            "--ours".into(),
            side("ours", ours)?,
            "--theirs".into(),
            side("theirs", theirs)?,
            "--out".into(),
            core::s(&dst),
        ];
        let v = core.run(&args, CORE_T, &Cancel::default()).await.ok()?;
        if v.get("merge").and_then(Value::as_str) != Some("clean") {
            return None;
        }
        let digest = if v.get("deleted").and_then(Value::as_bool) == Some(true) {
            None
        } else {
            Some(snapshot::put(blobs, &snapshot::read_confined(tmp.path(), &format!("{i}-out")).ok()?).ok()?)
        };
        out.insert(ch.path.clone(), digest);
    }
    Some(out)
}

fn conflicts_against(now: &BTreeMap<String, String>, p: &Proposal) -> Vec<Value> {
    p.changes
        .iter()
        .filter_map(|c| {
            let cur = now.get(&c.path);
            if cur == c.base_digest.as_ref() || cur == c.new_digest.as_ref() {
                None
            } else {
                Some(json!({ "path": c.path, "reason": "changed in the project since the agent's base revision", "base": c.base_digest, "current": cur }))
            }
        })
        .collect()
}

/// Why a revision was made: the user requests that led to it and the model that made it (`mosio commit --prompt
/// --model`). Both are optional and informational.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Intent {
    pub prompt: Vec<String>,
    pub model: Option<String>,
    /// the prompt came from the user's chat, not from the caller: a credential in it drops the prompt instead of
    /// refusing the revision
    lenient: bool,
}

/// Longest prompt entry the host passes on (the Core accepts 2000; a long request is cut, not refused).
const PROMPT_CHARS: usize = 1500;
const MAX_PROMPTS: usize = 20;

impl Intent {
    pub fn is_empty(&self) -> bool {
        self.prompt.is_empty() && self.model.is_none()
    }

    /// What the host knows: the user's turn (`prompt`, cut to size) and the model. Blank text is dropped.
    pub fn of_turn(prompt: &[String], model: Option<&str>) -> Intent {
        Intent {
            prompt: prompt
                .iter()
                .map(|p| p.trim())
                .filter(|p| !p.is_empty())
                .map(|p| p.chars().take(PROMPT_CHARS).collect::<String>())
                .take(MAX_PROMPTS)
                .collect(),
            model: model.map(str::trim).filter(|m| !m.is_empty()).map(str::to_string),
            lenient: true,
        }
    }

    /// The optional `prompt` (array of strings, or one string) and `model` arguments of a tool call. The Core checks
    /// the values (length, secrets), so a bad one is its error, not a second opinion here.
    pub fn from_args(a: &Value) -> AResult<Intent> {
        let prompt = match a.get("prompt") {
            None | Some(Value::Null) => vec![],
            Some(Value::String(s)) => vec![s.clone()],
            Some(Value::Array(v)) => v
                .iter()
                .map(|x| {
                    x.as_str().map(str::to_string).ok_or_else(|| AgentError::new(E_INVALID_ARGUMENT, "prompt must be an array of strings"))
                })
                .collect::<AResult<Vec<_>>>()?,
            Some(_) => return Err(AgentError::new(E_INVALID_ARGUMENT, "prompt must be an array of strings")),
        };
        let model = match a.get("model") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(_) => return Err(AgentError::new(E_INVALID_ARGUMENT, "model must be a string")),
        };
        if prompt.len() > MAX_PROMPTS {
            return Err(AgentError::new(E_INVALID_ARGUMENT, format!("at most {MAX_PROMPTS} prompt entries")));
        }
        Ok(Intent { prompt, model, lenient: false })
    }

    /// This intent where it says something, else `base` (a call's own arguments over what the host knows).
    pub fn or(self, base: &Intent) -> Intent {
        let own_prompt = !self.prompt.is_empty();
        Intent {
            lenient: if own_prompt { false } else { base.lenient },
            prompt: if own_prompt { self.prompt } else { base.prompt.clone() },
            model: self.model.or_else(|| base.model.clone()),
        }
    }

    pub(crate) fn args(&self) -> Vec<String> {
        let mut a = Vec::new();
        for p in &self.prompt {
            a.push(format!("--prompt={p}"));
        }
        if let Some(m) = &self.model {
            a.push(format!("--model={m}"));
        }
        a
    }
}

/// The Core refused the text of a commit because it holds a credential.
fn is_secret_refusal(e: &AgentError) -> bool {
    e.details.as_ref().and_then(|d| d.get("core_code")).and_then(Value::as_str) == Some("E_SECRET_IN_TEXT")
}

/// `mosio commit` under the caller's lock: handed over (`MOSIO_LOCK_FD` + `--base-tree`) in handoff mode; in legacy
/// mode the Core takes no lock, so holding ours is enough.
/// Returns `(revision id, tree token)`. Since C-04 v2 they differ (the id also covers the parents); a Core from
/// before reports the id as its tree.
pub(crate) async fn commit(
    core: &Core,
    dir: &Path,
    msg: &str,
    base_tree: &str,
    lock: &ProjectLock,
    mode: RevisionMode,
) -> AResult<(String, String)> {
    commit_with_intent(core, dir, msg, base_tree, lock, mode, &Intent::default()).await
}

/// [`commit`] recording the `intent` with the revision. A prompt the host took from the user's chat ([`Intent::of_turn`])
/// is not the agent's to censor: when the Core refuses it for holding a credential the revision is made without the
/// prompt entries (the model is kept), so the change is never lost to an unlucky sentence in the conversation. A prompt
/// the caller passed itself ([`Intent::from_args`]) is refused.
pub(crate) async fn commit_with_intent(
    core: &Core,
    dir: &Path,
    msg: &str,
    base_tree: &str,
    lock: &ProjectLock,
    mode: RevisionMode,
    intent: &Intent,
) -> AResult<(String, String)> {
    let run = |intent: &Intent| {
        let mut a = vec!["commit".into(), core::s(dir), "-m".into(), msg.into()];
        a.extend(intent.args());
        if mode == RevisionMode::Handoff {
            a.extend(["--base-tree".into(), base_tree.into()]);
        }
        async move { core.run_locked(&a, CORE_T, &Cancel::default(), (mode == RevisionMode::Handoff).then_some(lock)).await }
    };
    let v = match run(intent).await {
        Err(e) if intent.lenient && is_secret_refusal(&e) && !intent.prompt.is_empty() => {
            run(&Intent { prompt: vec![], ..intent.clone() }).await?
        }
        r => r?,
    };
    let rev = v
        .get("revision")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| AgentError::new(crate::error::E_CORE, "commit returned no revision"))?;
    let tree = v.get("tree").and_then(Value::as_str).map_or_else(|| rev.clone(), str::to_string);
    Ok((rev, tree))
}

pub(crate) async fn supported_mode(core: &Core, project: &Path) -> AResult<RevisionMode> {
    match core.revision_mode(project).await {
        RevisionMode::Unsupported => Err(AgentError::new(
            crate::error::E_UNSUPPORTED,
            "this Core build has `mosio status` but no `lock_fd_handoff`; applying under its lock would block",
        )
        .fix("use a Core with the lock hand-off (features: lock_fd_handoff)")),
        m => Ok(m),
    }
}

fn stale(id: &str) -> AgentError {
    AgentError::new(E_REVISION_CONFLICT, format!("proposal {id} is not the content that was reviewed"))
        .fix("reload the proposal and review it again")
}

/// Apply an approved proposal to the real project. `expected_digest` is the digest the human saw and approved.
///
/// One transaction under the Core's project lock: **lock → token and per-file
/// check under the lock → pre-apply commit → write (fd walk + temp + fsync + renameat, mode kept) → commit →
/// release**. The host's locked fd is handed to the revision-writing calls only (`commit`, `rollback`; as
/// `MOSIO_LOCK_FD`), so a locking Core commits without re-locking and still verifies `--base-tree`; an older Core
/// takes no lock and gets no fd. Callers run this detached from the requester (see `Host::approve_proposal`).
pub async fn apply(core: &Core, project: &Path, id: &str, expected_digest: &str) -> AResult<Proposal> {
    let mode = supported_mode(core, project).await?;
    let lock = ProjectLock::acquire(project, LOCK_WAIT).await?;
    let mut p = load(project, id)?;
    match p.status {
        Status::Applied if p.digest == expected_digest => return Ok(p),
        Status::Pending | Status::Conflict => {}
        s => return Err(AgentError::new(E_ALREADY_RESOLVED, format!("proposal {id} is {s:?}").to_lowercase())),
    }
    // Bound to the reviewed content: the stored record must still hash to its digest, which must be the approved one.
    if p.digest != expected_digest || content_digest(&p.base_revision, &p.changes) != p.digest {
        return Err(stale(id));
    }
    let blobs = store::blobs_dir(project);
    // Everything below is computed while holding the lock: a token taken before it would be worthless.
    let snapshot_now = core::tree(project)?;
    for ch in &p.changes {
        snapshot::confine_rel(&ch.path, false)?;
        if let Some(d) = &ch.new_digest {
            snapshot::verify_blob(&blobs, d)?; // streamed, any size; verified again while writing
        }
    }
    let c = conflicts_against(&snapshot_now, &p);
    let mut merged: BTreeMap<String, Option<String>> = BTreeMap::new();
    if !c.is_empty() {
        // The project moved on in files the proposal also changed: merge them (element by element, JSON by value)
        // instead of refusing. Any file that does not merge cleanly keeps the whole proposal in conflict.
        match auto_merge(core, project, &blobs, &p, &snapshot_now).await {
            Some(m) if m.len() == c.len() => merged = m,
            _ => {
                p.status = Status::Conflict;
                p.conflicts = c.clone();
                p.updated_ms = now_ms();
                save(project, &p)?;
                return Err(AgentError::new(
                    E_REVISION_CONFLICT,
                    format!("{} file(s) changed in the project since the proposal was made", c.len()),
                )
                .fix("rebase the session on the current project and ask the agent to redo the change")
                .details(json!({ "conflicts": c })));
            }
        }
    }
    // Preserve the current state (including uncommitted human work) as a revision before writing.
    let t0 = core.tree_token(project).await?;
    let (pre, pre_tree) = commit(core, project, &format!("before agent proposal {id}"), &t0, &lock, mode).await?;
    if core.tree_token(project).await? != pre_tree {
        return Err(AgentError::new(E_REVISION_CONFLICT, "the project changed while the proposal was being applied").retryable());
    }
    // Intent record before the first write: a host that stops from here on leaves `applying` + `pre`, which
    // `recover` resolves at the next start.
    let at_pre = core::tree(project)?;
    p.status = Status::Applying;
    p.pre_apply_revision = Some(pre.clone());
    p.pre_files = p.changes.iter().map(|c| (c.path.clone(), at_pre.get(&c.path).cloned())).collect();
    p.merged = merged;
    p.conflicts.clear();
    p.failure = None;
    p.updated_ms = now_ms();
    save(project, &p)?;
    for (i, ch) in p.changes.iter().enumerate() {
        let r = match target_of(&p, ch) {
            Some(d) => snapshot::write_blob(project, &ch.path, &blobs, d),
            None => snapshot::remove_from(project, &ch.path),
        };
        if let Err(e) = r {
            // Roll back only what this apply wrote: an editor save in the meantime would be lost by a rollback.
            let rolled_back = rollback_writes(core, project, &p, i, &pre, &lock, mode).await;
            return failed(project, p, e, rolled_back);
        }
    }
    let after = match core.tree_token(project).await {
        Ok(t) => t,
        Err(e) => return failed(project, p, e, false),
    };
    let applied = match commit_with_intent(core, project, &format!("agent: {} ({id})", p.title), &after, &lock, mode, &p.intent()).await {
        Ok((r, _)) => r,
        Err(e) => {
            // undo only when the project is still exactly what this apply wrote (nobody else changed it).
            let untouched = core.tree_token(project).await.is_ok_and(|t| t == after);
            let rolled_back = untouched && rollback(core, project, &pre, &after, &lock, mode).await.is_ok();
            return failed(project, p, e, rolled_back);
        }
    };
    drop(lock);
    p.status = Status::Applied;
    p.conflicts.clear();
    p.applied_revision = Some(applied);
    p.updated_ms = now_ms();
    save(project, &p)?;
    Ok(p)
}

/// `mosio rollback` under the caller's lock; in handoff mode bound to the tree the caller checked (`--base-tree`), so a
/// change made after that check is refused by the Core instead of being overwritten.
pub(crate) async fn rollback(
    core: &Core,
    project: &Path,
    to: &str,
    base_tree: &str,
    lock: &ProjectLock,
    mode: RevisionMode,
) -> AResult<Value> {
    let mut a = vec!["rollback".into(), core::s(project), to.into()];
    if mode == RevisionMode::Handoff {
        a.extend(["--base-tree".into(), base_tree.into()]);
    }
    core.run_locked(&a, CORE_T, &Cancel::default(), (mode == RevisionMode::Handoff).then_some(lock)).await
}

/// After a write error at `changes[failed]`: roll back only when the project holds nothing but this apply's writes
/// (written paths have the new content, the failed one either, the rest their pre-apply content, every other file
/// the pre-apply tree). The current state is committed first and the rollback is bound to it, so even an edit
/// that slips in stays in the history.
async fn rollback_writes(
    core: &Core,
    project: &Path,
    p: &Proposal,
    failed: usize,
    pre: &str,
    lock: &ProjectLock,
    mode: RevisionMode,
) -> bool {
    let Ok(now) = core::tree(project) else { return false };
    let pre_of = |c: &FileChange| p.pre_files.get(&c.path).cloned().unwrap_or_else(|| c.base_digest.clone());
    let paths_ok = p.changes.iter().enumerate().all(|(i, c)| {
        let cur = now.get(&c.path).cloned();
        match i.cmp(&failed) {
            std::cmp::Ordering::Less => cur == c.new_digest,
            std::cmp::Ordering::Equal => cur == c.new_digest || cur == pre_of(c),
            std::cmp::Ordering::Greater => cur == pre_of(c),
        }
    });
    if !paths_ok || !only_proposal_changed(&now, p, pre) {
        return false;
    }
    let Ok(t) = core.tree_token(project).await else { return false };
    if commit(core, project, &format!("state before rolling back failed agent proposal {}", p.id), &t, lock, mode).await.is_err() {
        return false;
    }
    rollback(core, project, pre, &t, lock, mode).await.is_ok()
}

/// Record a failed apply (never re-approved) and return its error.
fn failed(project: &Path, mut p: Proposal, e: AgentError, rolled_back: bool) -> AResult<Proposal> {
    p.status = Status::ApplyFailed;
    p.failure = Some(json!({ "error": e, "rolled_back": rolled_back, "at_ms": now_ms() }));
    p.updated_ms = now_ms();
    save(project, &p)?;
    Err(e.details(json!({ "proposal_status": "apply_failed", "rolled_back": rolled_back })))
}

/// Resolve a proposal the host left `applying` (it stopped during the writes or before the final commit), under the
/// project lock:
/// - nothing of it is in the project → back to `pending` (the pre-apply revision stays in the history);
/// - every changed file has the proposal's content and nothing else differs from `pre` → roll forward: commit it and
///   mark it `applied`;
/// - anything else (part of it, or edits made after the host stopped) → `apply_failed`, needing attention; revert
///   rolls back to `pre`. Nobody else's edits are ever committed under the agent's name.
pub async fn recover(core: &Core, project: &Path, id: &str) -> AResult<Proposal> {
    let mode = supported_mode(core, project).await?;
    let lock = ProjectLock::acquire(project, LOCK_WAIT).await?;
    let mut p = load(project, id)?;
    if p.status != Status::Applying {
        return Ok(p);
    }
    if content_digest(&p.base_revision, &p.changes) != p.digest {
        return failed(project, p, stale(id), false);
    }
    let now = core::tree(project)?;
    let (none_written, all_written) = (
        p.changes.iter().all(|c| now.get(&c.path) == c.base_digest.as_ref()),
        p.changes.iter().all(|c| now.get(&c.path) == target_of(&p, c)),
    );
    let pre = p.pre_apply_revision.clone().unwrap_or_default();
    // the pre-apply revision's tree (C-04 v2: a revision id is not a tree token)
    let Some(pre_tree) = core::revision_tree(project, &pre) else {
        let e = AgentError::new(E_REVISION_CONFLICT, format!("the pre-apply revision {pre} has no record in the project"));
        return failed(project, p, e.fix("review the project; the proposal can be applied again from a new base"), false);
    };
    if none_written && core.tree_token(project).await? == pre_tree {
        p.status = Status::Pending;
        p.pre_apply_revision = None;
    } else if all_written && only_proposal_changed(&now, &p, &pre_tree) {
        let after = core.tree_token(project).await?;
        match commit_with_intent(core, project, &format!("agent: {} ({id})", p.title), &after, &lock, mode, &p.intent()).await {
            Ok((applied, _)) => {
                p.status = Status::Applied;
                p.applied_revision = Some(applied);
            }
            Err(e) => return failed(project, p, e, false),
        }
    } else {
        let e = AgentError::new(
            E_REVISION_CONFLICT,
            "the host stopped while applying this proposal; the project holds part of it or later changes",
        );
        return failed(project, p, e.fix("review the project; revert rolls it back to the revision recorded before the apply"), false);
    }
    drop(lock);
    p.updated_ms = now_ms();
    save(project, &p)?;
    Ok(p)
}

/// The project is the pre-apply tree plus exactly this proposal's writes: undoing them gives back `pre_tree`.
fn only_proposal_changed(now: &BTreeMap<String, String>, p: &Proposal, pre_tree: &str) -> bool {
    let mut undone = now.clone();
    for c in &p.changes {
        match p.pre_files.get(&c.path).cloned().unwrap_or_else(|| c.base_digest.clone()) {
            Some(d) => undone.insert(c.path.clone(), d),
            None => undone.remove(&c.path),
        };
    }
    core::tree_id(&undone) == pre_tree
}

/// After an apply, the owning session's base is the applied content (its later proposals diff from there).
pub fn advance_base(project: &Path, p: &Proposal) -> AResult<Base> {
    let mut base = load_base(project, &p.session_id)?;
    for c in &p.changes {
        match target_of(p, c) {
            Some(d) => base.files.insert(c.path.clone(), d.clone()),
            None => base.files.remove(&c.path),
        };
    }
    base.tree = p.applied_revision.as_deref().and_then(|r| core::revision_tree(project, r)).unwrap_or_else(|| core::tree_id(&base.files));
    write_atomic(&base_path(project, &p.session_id), &serde_json::to_vec(&base)?)?;
    Ok(base)
}

pub fn reject(project: &Path, id: &str) -> AResult<Proposal> {
    let mut p = load(project, id)?;
    if !matches!(p.status, Status::Pending | Status::Conflict) {
        return Err(AgentError::new(E_ALREADY_RESOLVED, format!("proposal {id} is {:?}", p.status).to_lowercase()));
    }
    p.status = Status::Rejected;
    p.updated_ms = now_ms();
    save(project, &p)?;
    Ok(p)
}

/// Undo an applied proposal with a Core rollback of the **project** to the pre-apply revision the host recorded
/// Refused when the project has moved on, so later human work is never discarded.
pub async fn revert(core: &Core, project: &Path, id: &str) -> AResult<Proposal> {
    let mode = supported_mode(core, project).await?;
    let lock = ProjectLock::acquire(project, LOCK_WAIT).await?;
    let mut p = load(project, id)?;
    if p.status == Status::ApplyFailed {
        return revert_failed(core, project, p, &lock, mode).await;
    }
    let (Status::Applied, Some(pre), Some(applied)) = (p.status, p.pre_apply_revision.clone(), p.applied_revision.clone()) else {
        return Err(AgentError::new(E_ALREADY_RESOLVED, format!("proposal {id} is not applied")));
    };
    if !pre.bytes().all(|b| b.is_ascii_hexdigit()) || pre.len() != 16 {
        return Err(AgentError::new(E_REVISION_CONFLICT, "invalid pre-apply revision"));
    }
    let tree_now = core.tree_token(project).await?;
    // C-04 v2: compare HEAD with the applied revision (an id from before the migration maps to its new id) and the
    // working tree with that revision's tree
    let applied_now = core::current_id(project, &applied);
    let applied_tree = core::revision_tree(project, &applied)
        .ok_or_else(|| AgentError::new(E_REVISION_CONFLICT, format!("the applied revision {applied} has no record in the project")))?;
    if core::head(project).as_deref() != Some(applied_now.as_str()) || tree_now != applied_tree {
        return Err(AgentError::new(E_REVISION_CONFLICT, "the project changed after this proposal was applied")
            .fix("use the revision history to roll back explicitly")
            .details(json!({ "head": core::head(project), "applied_revision": applied })));
    }
    let mut a = vec!["rollback".into(), core::s(project), pre];
    if mode == RevisionMode::Handoff {
        a.extend(["--base-tree".into(), applied_tree]);
    }
    core.run_locked(&a, CORE_T, &Cancel::default(), (mode == RevisionMode::Handoff).then_some(&lock)).await?;
    drop(lock);
    p.status = Status::Reverted;
    p.updated_ms = now_ms();
    save(project, &p)?;
    Ok(p)
}

/// Roll a failed apply back to its pre-apply revision (a human decision). The current state is committed first,
/// so nothing made since (by anyone) is lost from the history.
async fn revert_failed(core: &Core, project: &Path, mut p: Proposal, lock: &ProjectLock, mode: RevisionMode) -> AResult<Proposal> {
    let rolled = p.failure.as_ref().and_then(|f| f.get("rolled_back")).and_then(Value::as_bool).unwrap_or(false);
    let Some(pre) = p.pre_apply_revision.clone().filter(|r| r.len() == 16 && r.bytes().all(|b| b.is_ascii_hexdigit())) else {
        return Err(AgentError::new(E_ALREADY_RESOLVED, format!("proposal {} has no pre-apply revision", p.id)));
    };
    if !rolled {
        let t = core.tree_token(project).await?;
        commit(core, project, &format!("before reverting failed agent proposal {}", p.id), &t, lock, mode).await?;
        rollback(core, project, &pre, &t, lock, mode).await?;
    }
    p.status = Status::Reverted;
    p.updated_ms = now_ms();
    save(project, &p)?;
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(path: &str, base: Option<&str>, new: Option<&str>) -> FileChange {
        FileChange {
            path: path.into(),
            kind: "modified".into(),
            base_digest: base.map(str::to_string),
            new_digest: new.map(str::to_string),
            code_changed: false,
            flags: vec![],
            residual: vec![],
        }
    }

    #[test]
    fn diff_maps_kinds() {
        let a: BTreeMap<String, String> = [("x".into(), "1".into()), ("y".into(), "2".into())].into();
        let b: BTreeMap<String, String> = [("x".into(), "1".into()), ("y".into(), "3".into()), ("z".into(), "4".into())].into();
        let d = diff_maps(&a, &b);
        assert_eq!(d.iter().map(|c| (c.path.as_str(), c.kind.as_str())).collect::<Vec<_>>(), vec![("y", "modified"), ("z", "added")]);
    }

    #[test]
    fn digest_binds_paths_and_content() {
        let a = vec![ch("scenes/a.html", Some("b1"), Some("n1"))];
        let d = content_digest("t", &a);
        assert_eq!(d, content_digest("t", &a));
        assert_ne!(d, content_digest("t2", &a));
        assert_ne!(d, content_digest("t", &[ch("../a.html", Some("b1"), Some("n1"))]));
        assert_ne!(d, content_digest("t", &[ch("scenes/a.html", Some("b1"), Some("n2"))]));
        assert_ne!(d, content_digest("t", &[ch("scenes/a.html", Some("b1"), Some("n1")), ch("b", None, Some("x"))]));
    }

    #[test]
    fn op_validation_rejects_injection() {
        assert!(EditOp::Style { id: "a".into(), prop: "top".into(), value: "1px\"><script>".into() }.validate().is_err());
        assert!(EditOp::Text { id: "../x".into(), text: "t".into() }.validate().is_err());
        assert!(EditOp::Asset { asset: "assets/a.png".into(), file: "/etc/passwd".into() }.validate().is_err());
        assert!(EditOp::Text { id: "hook/title".into(), text: "--help; rm -rf /".into() }.validate().is_ok()); // argv after "--", not a shell
    }
}
