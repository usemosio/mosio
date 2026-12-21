//! The read API of the Hub's projects and their history, for the web dashboard ("GitHub for video"):
//!
//! ```text
//! GET /api/v1/projects                                         the projects the token can read
//! GET /api/v1/projects/{owner}/{name}/revisions?take=&limit=&before=   a page of history, newest first
//! GET /api/v1/projects/{owner}/{name}/revisions/{id}           one revision: ops, files, diff against its first parent
//! ```
//!
//! Auth is that of `GET /api/v1/renders`: a bearer, `read` on the project (a Cloud bearer reaches its own `cloud-...`
//! namespace only), and a project the token cannot read is `404 E_HUB_NOT_FOUND`. Nothing here writes. Renders are
//! matched to revisions by `job.revision` from the in-memory job table. A project listing opens every readable store
//! once per request (its refs and head records); at the current scale that is cheap, and an index is the next step.
//! Authors are shown by name only: an id that looks like an email is cut at the `@`.

use crate::hub_render::{Job, Renders, is_hex};
use crate::hub_serve::{Caller, Role, valid_name};
use crate::remote::{FileRemote, Remote};
use crate::remote_serve::{Resp, json_resp};
use crate::revision::Revision;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

const LIMIT_DEFAULT: usize = 30;
const LIMIT_MAX: usize = 100;

fn refuse(status: u16, code: &str, msg: &str) -> Resp<'static> {
    json_resp(status, &json!({ "ok": false, "code": code, "error": format!("{code}: {msg}") }))
}

fn not_found() -> Resp<'static> {
    refuse(404, "E_HUB_NOT_FOUND", "there is no such project or revision you can read")
}

fn author_name(r: &Revision) -> Value {
    match &r.author {
        Some(a) => json!(a.id.split('@').next().unwrap_or(&a.id)),
        None => Value::Null,
    }
}

fn render_view(j: &Job, root: &Renders) -> Value {
    let done = j.state == "done";
    json!({
        "id": j.id, "state": j.state, "quality": j.quality, "priority": j.priority,
        "share": if done { json!(j.share) } else { Value::Null },
        "created_unix": j.created_at,
        "comment_count": crate::hub_review::list(&root.job_dir(&j.id)).len(),
    })
}

fn open(root: &Path, caller: &Caller, owner: &str, name: &str) -> Option<FileRemote> {
    if !valid_name(owner) || !valid_name(name) || caller.role(owner, name).is_none_or(|r| r < Role::Read) {
        return None;
    }
    let dir = root.join("projects").join(owner).join(name);
    if !dir.join("revs").is_dir() {
        return None;
    }
    FileRemote::open(&dir, false).ok()
}

/// The take shown by default: `main`, else the take whose tip is newest.
fn default_take(store: &FileRemote, heads: &BTreeMap<String, String>) -> Option<String> {
    if heads.contains_key("main") {
        return Some("main".into());
    }
    heads.iter().max_by_key(|(n, t)| (store.read_revision(t).map_or(0, |r| r.created_unix), (*n).clone())).map(|(n, _)| n.clone())
}

pub(crate) fn projects(renders: &Renders, root: &Path, caller: &Caller) -> Resp<'static> {
    let mut out: Vec<(u64, Value)> = Vec::new();
    let owners: Vec<String> = match caller.cloud_owner() {
        Some(o) => vec![o.to_string()],
        None => std::fs::read_dir(root.join("projects"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect(),
    };
    for owner in owners.iter().filter(|o| valid_name(o)) {
        for e in std::fs::read_dir(root.join("projects").join(owner)).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(store) = open(root, caller, owner, &name) else { continue };
            let heads = store.refs().unwrap_or_default();
            let tips: BTreeMap<&String, Revision> = heads.iter().filter_map(|(n, t)| Some((n, store.read_revision(t)?))).collect();
            let Some(take) = default_take(&store, &heads) else { continue };
            let Some(head) = tips.get(&take) else { continue };
            let updated = tips.values().map(|r| r.created_unix).max().unwrap_or(head.created_unix);
            let mut jobs = renders.for_project(owner, &name);
            jobs.sort_by(|a, b| (b.created_at, &b.id).cmp(&(a.created_at, &a.id)));
            out.push((
                updated,
                json!({
                    "owner": owner, "name": name, "updated_unix": updated, "revisions": store.revision_count(),
                    "head": { "id": head.id, "message": head.message, "created_unix": head.created_unix, "author": author_name(head), "take": take },
                    "takes": heads.keys().collect::<Vec<_>>(),
                    "last_render": jobs.first().map(|j| json!({
                        "id": j.id, "state": j.state, "quality": j.quality,
                        "share": if j.state == "done" { json!(j.share) } else { Value::Null }, "created_unix": j.created_at,
                    })),
                    "renders": jobs.len(),
                }),
            ));
        }
    }
    out.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1["owner"].as_str().cmp(&b.1["owner"].as_str()))
            .then_with(|| a.1["name"].as_str().cmp(&b.1["name"].as_str()))
    });
    json_resp(200, &json!({ "ok": true, "projects": out.into_iter().map(|(_, v)| v).collect::<Vec<_>>() }))
}

/// Tags by the revision they name.
fn tags_by_rev(store: &FileRemote) -> BTreeMap<String, Vec<String>> {
    let mut m: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, rev) in store.tags().unwrap_or_default() {
        m.entry(rev).or_default().push(name);
    }
    m
}

fn revision_view(r: &Revision, tags: &BTreeMap<String, Vec<String>>, jobs: &[Job], renders: &Renders) -> Value {
    let mine: Vec<Value> = jobs.iter().filter(|j| j.revision == r.id).map(|j| render_view(j, renders)).collect();
    json!({
        "id": r.id, "parents": r.parents, "message": r.message, "prompt": r.prompt, "model": r.model, "author": author_name(r),
        "created_unix": r.created_unix, "take": r.take, "tags": tags.get(&r.id).cloned().unwrap_or_default(),
        "ops_count": r.ops.len(), "renders": mine,
    })
}

pub(crate) fn revisions(renders: &Renders, root: &Path, caller: &Caller, owner: &str, name: &str, query: &str) -> Resp<'static> {
    let Some(store) = open(root, caller, owner, name) else { return not_found() };
    let (mut limit, mut take, mut before) = (LIMIT_DEFAULT, None, None);
    for (k, v) in query.split('&').filter_map(|kv| kv.split_once('=')) {
        match k {
            "limit" => match v.parse::<usize>() {
                Ok(n) if (1..=LIMIT_MAX).contains(&n) => limit = n,
                _ => return refuse(400, "E_SYNC_PROTOCOL", &format!("limit is 1 to {LIMIT_MAX}")),
            },
            "take" if !v.is_empty() => take = Some(v.to_string()),
            "before" if !v.is_empty() => {
                if !is_hex(v, 16) {
                    return refuse(400, "E_SYNC_PROTOCOL", "before is a revision id");
                }
                before = Some(v.to_string());
            }
            _ => {}
        }
    }
    let heads = store.refs().unwrap_or_default();
    let Some(take) = take.or_else(|| default_take(&store, &heads)) else {
        return json_resp(200, &json!({ "ok": true, "take": Value::Null, "revisions": [], "next_before": Value::Null }));
    };
    let Some(tip) = heads.get(&take) else { return refuse(404, "E_HUB_NOT_FOUND", &format!("there is no take {take:?}")) };
    // history follows first parents; a page after `before` starts at that revision's parent, so a request never walks
    // the history it skips
    let mut next = match &before {
        Some(b) => match store.read_revision(b) {
            Some(r) => r.parents.first().cloned(),
            None => return not_found(),
        },
        None => Some(tip.clone()),
    };
    let (tags, jobs) = (tags_by_rev(&store), renders.for_project(owner, name));
    let mut items = Vec::new();
    while let Some(id) = next.take() {
        if items.len() == limit {
            next = Some(id);
            break;
        }
        let Some(r) = store.read_revision(&id) else { break };
        next = r.parents.first().cloned();
        items.push(r);
    }
    let next_before = if next.is_some() { items.last().map(|r| json!(r.id)) } else { None };
    let views: Vec<Value> = items.iter().map(|r| revision_view(r, &tags, &jobs, renders)).collect();
    json_resp(200, &json!({ "ok": true, "take": take, "revisions": views, "next_before": next_before.unwrap_or(Value::Null) }))
}

pub(crate) fn revision(renders: &Renders, root: &Path, caller: &Caller, owner: &str, name: &str, id: &str) -> Resp<'static> {
    let Some(store) = open(root, caller, owner, name) else { return not_found() };
    let Some(r) = store.read_revision(id) else { return not_found() };
    let parent = r.parents.first().and_then(|p| store.read_revision(p));
    let none = Revision::default();
    let mut diff = crate::revision::diff_with(&|d| store.blob_text(d), parent.as_ref().unwrap_or(&none), &r);
    diff["from"] = parent.as_ref().map_or(Value::Null, |p| json!(p.id));
    let mut rev = revision_view(&r, &tags_by_rev(&store), &renders.for_project(owner, name), renders);
    rev["ops"] = json!(r.ops);
    let files: Vec<Value> = r.files.iter().map(|(p, d)| json!({ "path": p, "bytes": store.blob_size(d) })).collect();
    json_resp(200, &json!({ "ok": true, "revision": rev, "files": files, "diff": diff }))
}
