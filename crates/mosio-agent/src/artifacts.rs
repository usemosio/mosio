//! Artifact Registry: typed, versioned planning artifacts (brief, script, storyboard, …).
//!
//! Artifacts are data, never executable UI: each kind has a schema (`mosio.artifact.<kind>/1`) validated here, and
//! the UI renders them with trusted components. Every edit creates a new version (author agent or user); edits use
//! optimistic concurrency (`base_version`). Approval is explicit and pins one version.
//! Media references inside artifacts are project-relative paths served by the host, never remote URLs.

use crate::error::{AResult, AgentError, E_ALREADY_RESOLVED, E_INVALID_ARGUMENT, E_NOT_FOUND, E_STALE_VERSION};
use crate::store::{agent_dir, now_ms, valid_id, write_atomic};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::path::Path;

pub const KINDS: &[&str] = &[
    "brief",
    "creative_direction",
    "script",
    "storyboard",
    "reference_analysis",
    "styleframes",
    "asset_plan",
    "scene_alternatives",
    "revision_proposal",
    "render_report",
];

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Draft,
    Proposed,
    Approved,
    Rejected,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Version {
    pub version: u32,
    pub data: Value,
    pub author: String,
    pub created_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Artifact {
    pub id: String,
    pub kind: String,
    pub schema: String,
    pub title: String,
    pub session_id: String,
    pub status: Status,
    pub approved_version: Option<u32>,
    /// For kinds with options (scene_alternatives, styleframes): the option id the human selected.
    pub selected: Option<String>,
    pub versions: Vec<Version>,
    pub updated_ms: u64,
}

impl Artifact {
    pub fn latest(&self) -> &Version {
        self.versions.last().expect("an artifact has at least one version")
    }
    /// Compact form for listings and events (latest data included; history omitted).
    pub fn summary(&self) -> Value {
        json!({
            "id": self.id, "kind": self.kind, "schema": self.schema, "title": self.title, "session_id": self.session_id,
            "status": self.status, "approved_version": self.approved_version, "selected": self.selected,
            "version": self.latest().version, "author": self.latest().author, "data": self.latest().data, "updated_ms": self.updated_ms,
        })
    }
}

// ---------------------------------------------------------------------------------------------------- schemas

fn s(max: usize) -> Value {
    json!({ "type": "string", "minLength": 1, "maxLength": max })
}

fn so(max: usize) -> Value {
    json!({ "type": "string", "maxLength": max })
}

fn n(min: f64, max: f64) -> Value {
    json!({ "type": "number", "minimum": min, "maximum": max })
}

fn strs(max_items: usize) -> Value {
    json!({ "type": "array", "maxItems": max_items, "items": so(500) })
}

fn media() -> Value {
    json!({ "type": "object", "required": ["uri"], "properties": {
        "uri": { "type": "string", "minLength": 1, "maxLength": 512, "description": "relative project path, e.g. .mosio/previews/…/hook-00045.png (no scheme, no '..')" },
        "alt": so(300) } })
}

fn object(required: &[&str], props: Value) -> Value {
    json!({ "type": "object", "required": required, "properties": props })
}

fn items(min: usize, max: usize, item: Value) -> Value {
    json!({ "type": "array", "minItems": min, "maxItems": max, "items": item })
}

/// JSON Schema of `data` for one artifact kind: the same rules [`validate`] enforces (validate stays the authority;
/// the schema lets an agent get the shape right the first time).
pub fn data_schema(kind: &str) -> Option<Value> {
    let v = match kind {
        "brief" => object(
            &["goal", "audience", "message"],
            json!({ "goal": s(2000), "audience": s(1000), "message": s(2000), "call_to_action": so(500), "tone": strs(20), "constraints": strs(50),
                "format": { "type": "object", "properties": { "width": n(16.0, 8192.0), "height": n(16.0, 8192.0), "fps": n(1.0, 120.0), "duration_s": n(0.1, 3600.0) } } }),
        ),
        "creative_direction" => object(
            &["summary"],
            json!({ "summary": s(4000), "motion": so(2000),
                "palette": { "type": "array", "maxItems": 16, "items": { "type": "string", "pattern": "^#[0-9a-fA-F]{1,8}$" } },
                "typography": { "type": "object", "properties": { "display": so(100), "body": so(100) } } }),
        ),
        "script" => object(
            &["beats"],
            json!({ "beats": items(1, 100, object(&["id", "on_screen"], json!({ "id": s(64), "on_screen": s(1000), "voiceover": so(2000), "duration_s": n(0.1, 600.0) }))) }),
        ),
        "storyboard" => object(
            &["frames"],
            json!({ "frames": items(1, 60, object(&["id", "title", "description"], json!({ "id": s(64), "title": s(200), "description": s(2000),
                "on_screen": so(500), "beat_id": so(64), "scene_id": so(64), "duration_s": n(0.1, 600.0), "image": media() }))) }),
        ),
        "reference_analysis" => object(
            &["source"],
            json!({ "source": object(&["label"], json!({ "label": s(300), "media": media() })), "observations": strs(50), "takeaways": strs(50) }),
        ),
        "styleframes" => object(
            &["frames"],
            json!({ "frames": items(1, 24, object(&["id", "title", "image"], json!({ "id": s(64), "title": s(200), "notes": so(1000), "image": media() }))) }),
        ),
        "asset_plan" => object(
            &["assets"],
            json!({ "assets": items(1, 200, object(&["id", "description", "kind", "status"], json!({ "id": s(64), "description": s(1000),
                "kind": { "enum": ["image", "video", "audio", "font", "other"] }, "status": { "enum": ["needed", "available", "generated"] }, "path": so(512) }))) }),
        ),
        "scene_alternatives" => object(
            &["question", "options"],
            json!({ "question": s(500), "options": items(1, 8, object(&["id", "label"], json!({ "id": s(64), "label": s(100), "description": so(1000),
                "proposal_id": so(64), "image": media() }))) }),
        ),
        "revision_proposal" => object(&["proposal_id", "summary"], json!({ "proposal_id": s(64), "summary": s(2000) })),
        "render_report" => object(
            &[],
            json!({ "preset": so(64), "output": so(512), "revision": so(64), "frames": n(0.0, 1e9), "wall_ms": n(0.0, 1e12),
                "findings": { "type": "array", "items": {} } }),
        ),
        _ => return None,
    };
    let mut v = v;
    v["title"] = json!(kind);
    v["description"] = json!(format!("data when kind is {kind} (mosio.artifact.{kind}/1)"));
    Some(v)
}

/// `data` for `create_artifact` / `update_artifact`: one schema per kind (the one whose title is the kind applies).
pub fn data_schema_any() -> Value {
    json!({
        "type": "object",
        "description": "Shape depends on the artifact kind: use the anyOf entry whose title is the kind. At most 256 KiB.",
        "anyOf": KINDS.iter().filter_map(|k| data_schema(k)).collect::<Vec<_>>(),
    })
}

// ------------------------------------------------------------------------------------------------ validation

type V = AResult<()>;

fn bad(path: &str, why: &str) -> AgentError {
    AgentError::new(E_INVALID_ARGUMENT, format!("artifact data {path}: {why}"))
}

fn obj<'a>(v: &'a Value, path: &str) -> AResult<&'a Map<String, Value>> {
    v.as_object().ok_or_else(|| bad(path, "must be an object"))
}

fn str_req(o: &Map<String, Value>, k: &str, path: &str, max: usize) -> V {
    match o.get(k) {
        Some(Value::String(s)) if !s.trim().is_empty() && s.len() <= max => Ok(()),
        Some(Value::String(_)) => Err(bad(&format!("{path}.{k}"), &format!("must be 1..{max} characters"))),
        _ => Err(bad(&format!("{path}.{k}"), "is required (string)")),
    }
}

fn str_opt(o: &Map<String, Value>, k: &str, path: &str, max: usize) -> V {
    match o.get(k) {
        None | Some(Value::Null) => Ok(()),
        Some(Value::String(s)) if s.len() <= max => Ok(()),
        _ => Err(bad(&format!("{path}.{k}"), &format!("must be a string of at most {max} characters"))),
    }
}

fn num_opt(o: &Map<String, Value>, k: &str, path: &str, min: f64, max: f64) -> V {
    match o.get(k) {
        None | Some(Value::Null) => Ok(()),
        Some(Value::Number(n)) if n.as_f64().is_some_and(|x| (min..=max).contains(&x)) => Ok(()),
        _ => Err(bad(&format!("{path}.{k}"), &format!("must be a number in {min}..={max}"))),
    }
}

fn arr<'a>(o: &'a Map<String, Value>, k: &str, path: &str, required: bool, max: usize) -> AResult<&'a [Value]> {
    match o.get(k) {
        Some(Value::Array(a)) if a.len() <= max && (!required || !a.is_empty()) => Ok(a),
        None | Some(Value::Null) if !required => Ok(&[]),
        _ => Err(bad(&format!("{path}.{k}"), &format!("must be an array of {}..{max} items", usize::from(required)))),
    }
}

fn strings(o: &Map<String, Value>, k: &str, path: &str, max_items: usize) -> V {
    for (i, x) in arr(o, k, path, false, max_items)?.iter().enumerate() {
        if !x.as_str().is_some_and(|s| s.len() <= 500) {
            return Err(bad(&format!("{path}.{k}[{i}]"), "must be a string of at most 500 characters"));
        }
    }
    Ok(())
}

/// Media reference: `{uri}` where uri is a project/workspace-relative path (served by the host) — no schemes.
pub fn media_ref(v: Option<&Value>, path: &str, required: bool) -> V {
    let Some(v) = v.filter(|v| !v.is_null()) else {
        return if required { Err(bad(path, "is required")) } else { Ok(()) };
    };
    let o = obj(v, path)?;
    str_req(o, "uri", path, 512)?;
    let uri = o["uri"].as_str().unwrap_or_default();
    if uri.contains("..") || uri.contains(':') || uri.starts_with('/') || uri.contains('\\') {
        return Err(bad(&format!("{path}.uri"), "must be a relative project path (no scheme, no '..')"));
    }
    str_opt(o, "alt", path, 300)
}

fn ids_unique(items: &[Value], path: &str) -> V {
    let mut seen = std::collections::HashSet::new();
    for (i, it) in items.iter().enumerate() {
        let o = obj(it, &format!("{path}[{i}]"))?;
        str_req(o, "id", &format!("{path}[{i}]"), 64)?;
        if !seen.insert(o["id"].as_str().unwrap_or_default().to_string()) {
            return Err(bad(&format!("{path}[{i}].id"), "duplicate id"));
        }
    }
    Ok(())
}

pub fn validate(kind: &str, data: &Value) -> V {
    if serde_json::to_vec(data).map(|b| b.len()).unwrap_or(usize::MAX) > 256 * 1024 {
        return Err(bad("", "larger than 256 KiB"));
    }
    let o = obj(data, "")?;
    match kind {
        "brief" => {
            str_req(o, "goal", "", 2000)?;
            str_req(o, "audience", "", 1000)?;
            str_req(o, "message", "", 2000)?;
            str_opt(o, "call_to_action", "", 500)?;
            strings(o, "tone", "", 20)?;
            strings(o, "constraints", "", 50)?;
            if let Some(f) = o.get("format").filter(|v| !v.is_null()) {
                let f = obj(f, ".format")?;
                num_opt(f, "width", ".format", 16.0, 8192.0)?;
                num_opt(f, "height", ".format", 16.0, 8192.0)?;
                num_opt(f, "fps", ".format", 1.0, 120.0)?;
                num_opt(f, "duration_s", ".format", 0.1, 3600.0)?;
            }
            Ok(())
        }
        "creative_direction" => {
            str_req(o, "summary", "", 4000)?;
            str_opt(o, "motion", "", 2000)?;
            for (i, c) in arr(o, "palette", "", false, 16)?.iter().enumerate() {
                let ok = c.as_str().is_some_and(|s| s.len() <= 9 && s.starts_with('#') && s[1..].chars().all(|h| h.is_ascii_hexdigit()));
                if !ok {
                    return Err(bad(&format!(".palette[{i}]"), "must be a hex colour like #1a1a24"));
                }
            }
            if let Some(t) = o.get("typography").filter(|v| !v.is_null()) {
                let t = obj(t, ".typography")?;
                str_opt(t, "display", ".typography", 100)?;
                str_opt(t, "body", ".typography", 100)?;
            }
            Ok(())
        }
        "script" => {
            let beats = arr(o, "beats", "", true, 100)?;
            ids_unique(beats, ".beats")?;
            for (i, b) in beats.iter().enumerate() {
                let p = format!(".beats[{i}]");
                let b = obj(b, &p)?;
                str_req(b, "on_screen", &p, 1000)?;
                str_opt(b, "voiceover", &p, 2000)?;
                num_opt(b, "duration_s", &p, 0.1, 600.0)?;
            }
            Ok(())
        }
        "storyboard" => {
            let frames = arr(o, "frames", "", true, 60)?;
            ids_unique(frames, ".frames")?;
            for (i, f) in frames.iter().enumerate() {
                let p = format!(".frames[{i}]");
                let f = obj(f, &p)?;
                str_req(f, "title", &p, 200)?;
                str_req(f, "description", &p, 2000)?;
                str_opt(f, "on_screen", &p, 500)?;
                str_opt(f, "beat_id", &p, 64)?;
                str_opt(f, "scene_id", &p, 64)?;
                num_opt(f, "duration_s", &p, 0.1, 600.0)?;
                media_ref(f.get("image"), &format!("{p}.image"), false)?;
            }
            Ok(())
        }
        "reference_analysis" => {
            let s = obj(o.get("source").unwrap_or(&Value::Null), ".source")?;
            str_req(s, "label", ".source", 300)?;
            media_ref(s.get("media"), ".source.media", false)?;
            strings(o, "observations", "", 50)?;
            strings(o, "takeaways", "", 50)
        }
        "styleframes" => {
            let frames = arr(o, "frames", "", true, 24)?;
            ids_unique(frames, ".frames")?;
            for (i, f) in frames.iter().enumerate() {
                let p = format!(".frames[{i}]");
                let f = obj(f, &p)?;
                str_req(f, "title", &p, 200)?;
                str_opt(f, "notes", &p, 1000)?;
                media_ref(f.get("image"), &format!("{p}.image"), true)?;
            }
            Ok(())
        }
        "asset_plan" => {
            let assets = arr(o, "assets", "", true, 200)?;
            ids_unique(assets, ".assets")?;
            for (i, a) in assets.iter().enumerate() {
                let p = format!(".assets[{i}]");
                let a = obj(a, &p)?;
                str_req(a, "description", &p, 1000)?;
                let kind_ok =
                    a.get("kind").and_then(Value::as_str).is_some_and(|k| ["image", "video", "audio", "font", "other"].contains(&k));
                let status_ok = a.get("status").and_then(Value::as_str).is_some_and(|k| ["needed", "available", "generated"].contains(&k));
                if !kind_ok || !status_ok {
                    return Err(bad(&p, "kind must be image|video|audio|font|other and status needed|available|generated"));
                }
                str_opt(a, "path", &p, 512)?;
            }
            Ok(())
        }
        "scene_alternatives" => {
            str_req(o, "question", "", 500)?;
            let opts = arr(o, "options", "", true, 8)?;
            ids_unique(opts, ".options")?;
            for (i, x) in opts.iter().enumerate() {
                let p = format!(".options[{i}]");
                let x = obj(x, &p)?;
                str_req(x, "label", &p, 100)?;
                str_opt(x, "description", &p, 1000)?;
                str_opt(x, "proposal_id", &p, 64)?;
                media_ref(x.get("image"), &format!("{p}.image"), false)?;
            }
            Ok(())
        }
        "revision_proposal" => {
            str_req(o, "proposal_id", "", 64)?;
            str_req(o, "summary", "", 2000)
        }
        "render_report" => {
            str_opt(o, "preset", "", 64)?;
            str_opt(o, "output", "", 512)?;
            str_opt(o, "revision", "", 64)?;
            num_opt(o, "frames", "", 0.0, 1e9)?;
            num_opt(o, "wall_ms", "", 0.0, 1e12)?;
            if o.get("findings").is_some_and(|f| !f.is_array() && !f.is_null()) {
                return Err(bad(".findings", "must be an array"));
            }
            Ok(())
        }
        other => {
            Err(AgentError::new(E_INVALID_ARGUMENT, format!("unknown artifact kind {other:?}"))
                .fix(format!("use one of {}", KINDS.join(", "))))
        }
    }
}

/// Option ids an artifact offers for selection.
fn option_ids(kind: &str, data: &Value) -> Vec<String> {
    let key = match kind {
        "scene_alternatives" => "options",
        "styleframes" | "storyboard" => "frames",
        _ => return vec![],
    };
    data.get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|x| x.get("id")?.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------------- storage

fn path(project: &Path, id: &str) -> std::path::PathBuf {
    agent_dir(project).join("artifacts").join(format!("{id}.json"))
}

#[expect(clippy::disallowed_methods, reason = "host-owned artifact store in the state dir; the id is validated before it becomes a path")]
pub fn load(project: &Path, id: &str) -> AResult<Artifact> {
    if !valid_id(id) {
        return Err(AgentError::new(E_NOT_FOUND, "invalid artifact id"));
    }
    let b = std::fs::read(path(project, id)).map_err(|_| AgentError::new(E_NOT_FOUND, format!("no artifact {id}")))?;
    Ok(serde_json::from_slice(&b)?)
}

#[expect(clippy::disallowed_methods, reason = "host-owned artifact store in the state dir")]
fn save(project: &Path, a: &Artifact) -> AResult<()> {
    let p = path(project, &a.id);
    std::fs::create_dir_all(p.parent().expect("parent"))?;
    write_atomic(&p, &serde_json::to_vec_pretty(a)?)?;
    Ok(())
}

#[expect(clippy::disallowed_methods, reason = "lists the host-owned artifact store in the state dir")]
pub fn list(project: &Path, session: Option<&str>) -> Vec<Artifact> {
    let mut v: Vec<Artifact> = std::fs::read_dir(agent_dir(project).join("artifacts"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| serde_json::from_slice::<Artifact>(&std::fs::read(e.path()).ok()?).ok())
        .filter(|a| session.is_none_or(|s| a.session_id == s))
        .collect();
    v.sort_by_key(|a| a.updated_ms);
    v
}

pub fn create(project: &Path, session: &str, kind: &str, title: &str, data: Value, author: &str) -> AResult<Artifact> {
    validate(kind, &data)?;
    if title.trim().is_empty() || title.len() > 200 {
        return Err(AgentError::new(E_INVALID_ARGUMENT, "title must be 1..200 characters"));
    }
    let now = now_ms();
    let a = Artifact {
        id: format!("art_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]),
        kind: kind.into(),
        schema: format!("mosio.artifact.{kind}/1"),
        title: title.trim().into(),
        session_id: session.into(),
        status: Status::Proposed,
        approved_version: None,
        selected: None,
        versions: vec![Version { version: 1, data, author: author.into(), created_ms: now, note: None }],
        updated_ms: now,
    };
    save(project, &a)?;
    Ok(a)
}

/// New version. `base_version` must equal the latest version (optimistic concurrency), so an agent cannot silently
/// overwrite a human edit made in between. Editing an approved artifact reopens it as proposed.
pub fn update(project: &Path, id: &str, base_version: u32, data: Value, author: &str, note: Option<String>) -> AResult<Artifact> {
    let mut a = load(project, id)?;
    validate(&a.kind, &data)?;
    let latest = a.latest().version;
    if base_version != latest {
        return Err(AgentError::new(E_STALE_VERSION, format!("artifact {id} is at version {latest}, edit was based on {base_version}"))
            .fix("re-read the artifact and apply the change to the latest version")
            .details(json!({ "latest_version": latest, "latest_author": a.latest().author })));
    }
    a.versions.push(Version { version: latest + 1, data, author: author.into(), created_ms: now_ms(), note });
    a.status = Status::Proposed;
    a.updated_ms = now_ms();
    if a.selected.as_ref().is_some_and(|s| !option_ids(&a.kind, &a.latest().data).contains(s)) {
        a.selected = None;
    }
    save(project, &a)?;
    Ok(a)
}

pub fn select(project: &Path, id: &str, option: &str) -> AResult<Artifact> {
    let mut a = load(project, id)?;
    if !option_ids(&a.kind, &a.latest().data).iter().any(|o| o == option) {
        return Err(AgentError::new(E_INVALID_ARGUMENT, format!("artifact {id} has no option {option:?}")));
    }
    a.selected = Some(option.into());
    a.updated_ms = now_ms();
    save(project, &a)?;
    Ok(a)
}

/// Approve (pin `version`, default latest) or reject. Approving a version that is no longer latest is refused.
pub fn decide(project: &Path, id: &str, approve: bool, version: Option<u32>) -> AResult<Artifact> {
    let mut a = load(project, id)?;
    let latest = a.latest().version;
    let v = version.unwrap_or(latest);
    if v != latest {
        return Err(AgentError::new(E_STALE_VERSION, format!("version {v} is not the latest ({latest})")));
    }
    let target = if approve { Status::Approved } else { Status::Rejected };
    if a.status == target && (!approve || a.approved_version == Some(v)) {
        return Err(AgentError::new(E_ALREADY_RESOLVED, format!("artifact {id} is already {target:?}").to_lowercase()));
    }
    a.status = target;
    a.approved_version = if approve { Some(v) } else { None };
    a.updated_ms = now_ms();
    save(project, &a)?;
    Ok(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn storyboard() -> Value {
        json!({"frames":[{"id":"f1","title":"Hook","description":"Bold claim","duration_s":2.5,"image":{"uri":".mosio/agent/previews/f1.png"}},
                         {"id":"f2","title":"Offer","description":"Price","duration_s":3}]})
    }

    #[test]
    fn validates_kinds() {
        assert!(validate("storyboard", &storyboard()).is_ok());
        assert!(validate("storyboard", &json!({"frames":[]})).is_err());
        assert!(
            validate("storyboard", &json!({"frames":[{"id":"a","title":"t","description":"d","image":{"uri":"https://evil/x.png"}}]}))
                .is_err()
        );
        assert!(
            validate("storyboard", &json!({"frames":[{"id":"a","title":"t","description":"d","image":{"uri":"../../etc/x"}}]})).is_err()
        );
        assert!(validate("brief", &json!({"goal":"g","audience":"a","message":"m","format":{"width":1080,"height":1920}})).is_ok());
        assert!(validate("creative_direction", &json!({"summary":"s","palette":["#12121a","red"]})).is_err());
        assert!(validate("nope", &json!({})).is_err());
        assert!(
            validate("scene_alternatives", &json!({"question":"Where?","options":[{"id":"a","label":"A"},{"id":"a","label":"B"}]}))
                .is_err()
        );
    }

    #[test]
    fn versions_concurrency_selection_and_approval() {
        let t = tempfile::tempdir().unwrap();
        let a = create(t.path(), "s1", "storyboard", "Board", storyboard(), "agent").unwrap();
        assert_eq!(a.status, Status::Proposed);
        let a = update(t.path(), &a.id, 1, storyboard(), "user", Some("tweak".into())).unwrap();
        assert_eq!(a.latest().version, 2);
        assert_eq!(update(t.path(), &a.id, 1, storyboard(), "agent", None).unwrap_err().code, E_STALE_VERSION);
        assert!(select(t.path(), &a.id, "nope").is_err());
        assert_eq!(select(t.path(), &a.id, "f2").unwrap().selected.as_deref(), Some("f2"));
        assert_eq!(decide(t.path(), &a.id, true, Some(1)).unwrap_err().code, E_STALE_VERSION);
        let a = decide(t.path(), &a.id, true, None).unwrap();
        assert_eq!(a.approved_version, Some(2));
        assert_eq!(decide(t.path(), &a.id, true, None).unwrap_err().code, E_ALREADY_RESOLVED);
        // editing an approved artifact reopens it
        let a = update(t.path(), &a.id, 2, storyboard(), "agent", None).unwrap();
        assert_eq!(a.status, Status::Proposed);
        assert_eq!(list(t.path(), Some("s1")).len(), 1);
        assert_eq!(list(t.path(), Some("other")).len(), 0);
    }

    /// The smallest instance a schema allows: every required field, filled with a valid value.
    fn minimal(schema: &Value) -> Value {
        if let Some(e) = schema.get("enum") {
            return e[0].clone();
        }
        match schema["type"].as_str() {
            Some("string") => json!("a.png"),
            Some("number") => json!(schema["minimum"].as_f64().unwrap_or(0.0).max(1.0)),
            Some("array") => json!((0..schema["minItems"].as_u64().unwrap_or(0)).map(|_| minimal(&schema["items"])).collect::<Vec<_>>()),
            _ => {
                let mut o = Map::new();
                for k in schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                    o.insert(k.into(), minimal(&schema["properties"][k]));
                }
                Value::Object(o)
            }
        }
    }

    #[test]
    fn schemas_agree_with_the_validator() {
        let any = data_schema_any();
        assert_eq!(any["anyOf"].as_array().unwrap().len(), KINDS.len());
        for k in KINDS {
            let sch = data_schema(k).unwrap();
            assert_eq!(sch["title"], *k);
            let m = minimal(&sch);
            assert!(validate(k, &m).is_ok(), "{k}: minimal instance {m} rejected: {:?}", validate(k, &m));
            for r in sch["required"].as_array().unwrap().iter().filter_map(Value::as_str) {
                let mut x = m.clone();
                x.as_object_mut().unwrap().remove(r);
                assert!(validate(k, &x).is_err(), "{k}: schema requires {r} but the validator accepts it missing");
            }
            for (p, ps) in sch["properties"].as_object().unwrap() {
                let mut x = m.clone();
                x[p] = json!({ "wrong": true });
                if ps["type"] != "object" && ps.get("enum").is_none() {
                    assert!(validate(k, &x).is_err(), "{k}.{p}: the validator accepts a value the schema forbids");
                }
            }
        }
        assert!(data_schema("nope").is_none());
    }
}
