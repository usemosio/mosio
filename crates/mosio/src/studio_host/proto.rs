//! Port of the non-schema logic of `packages/protocol/src` (derive.ts, errors.ts, files.ts, videos.ts, envelope.ts
//! `featureOf`/`negotiate`) and of the Studio's `state/merge.ts` and `state/host-api.ts` constants, working on
//! `serde_json::Value`. Output is JSON equal to the TypeScript output (tests/golden: `testdata/proto/*.json`, made by
//! `scripts/gen-proto-goldens.mjs`). Not ported: the zod request/response schemas, and the notes, media, scene-edit,
//! times and videos helpers (the engine runs `mosio notes|media|edit|times|videos` and returns the Core's JSON).
//!
//! Numbers: an integral result is an integer `Value` (like JS `30`), never `30.0` (see `jnum`).
//!
//! API (one line each):
//! - errors: `mosio_error` (MosioError.toJSON), `error_from_value` / `error_from_message` (MosioError.from),
//!   `rpc_error_json`, `is_retryable`, `RETRYABLE_CODES`, `PROTOCOL_VERSION`, `negotiate`, `feature_of`, `METHODS`
//! - manifest: `normalize_manifest`, `asset_path`, `asset_kind`, `scene_meta`, `video_rate`
//! - derive: `snapshot_from_manifest`, `derive_timeline`, `revisions_from_core_log`, `change_set_from_core_diff`,
//!   `finding_from_core`, `box_from_core`, `layout_timeline`
//! - `host` submodule (files, merge, host-api): `path_problem`, `ignored_by_core`, `file_role`, `FILE_MAX_BYTES`, `PARAMS_FILE`
//!   merge: `check_resolution`, `resolve_arg`, `is_merge_target`, `MAX_RESOLUTIONS`
//!   host-api: `is_project_name`, `is_preset`, `valid_agent_host_url`, `default_settings`, `RATIOS`, `blank_size`,
//!   `BLANK_FPS`, `BLANK_DURATION_*`
//! - focus/agent (`focus` submodule): `validate_focus_update`, `focus_doc`, `evaluate_agents`

#![allow(dead_code, reason = "the engine, rpc and api modules call this API once they land")]

pub mod focus;
pub mod host;
pub mod methods;
pub use methods::{FeatureRule, METHODS};

use serde_json::{Map, Number, Value, json};
use std::fmt;
use std::sync::OnceLock;

use regex::Regex;

/// A failed conversion: a stable code and a message (`code: message` is what the TypeScript threw).
#[derive(Debug, Clone, PartialEq)]
pub struct ProtoError {
    pub code: String,
    pub message: String,
}

impl ProtoError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        ProtoError { code: code.into(), message: message.into() }
    }
}

impl fmt::Display for ProtoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl From<ProtoError> for super::iface::RpcError {
    fn from(e: ProtoError) -> Self {
        super::iface::RpcError::new(&e.code, e.message)
    }
}

type R<T> = Result<T, ProtoError>;

// ---------------------------------------------------------------- small JS-like helpers

/// An f64 as a JSON number the way JS prints it: integral values become integers, NaN/inf become null.
#[expect(
    clippy::cast_possible_truncation,
    reason = "JS number semantics of the Node host: floats saturate and are range-checked; timings and ids fit"
)]
pub fn jnum(f: f64) -> Value {
    if !f.is_finite() {
        Value::Null
    } else if f.fract() == 0.0 && f.abs() < 9.0e15 {
        Value::from(f as i64)
    } else {
        Number::from_f64(f).map_or(Value::Null, Value::Number)
    }
}

/// `v ?? undefined`: a present, non-null value.
fn nn(v: Option<&Value>) -> Option<&Value> {
    v.filter(|x| !x.is_null())
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "JS number semantics of the Node host: floats saturate and are range-checked; timings and ids fit"
)]
fn js_num_str(f: f64) -> String {
    if f.is_nan() {
        "NaN".into()
    } else if f.is_infinite() {
        if f > 0.0 { "Infinity".into() } else { "-Infinity".into() }
    } else if f.fract() == 0.0 && f.abs() < 1e21 {
        format!("{}", f as i128)
    } else {
        format!("{f}")
    }
}

/// `String(v)` for the values that matter here.
fn js_string(v: Option<&Value>) -> String {
    match v {
        None => "undefined".into(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => js_num_str(n.as_f64().unwrap_or(f64::NAN)),
        Some(Value::Null) => "null".into(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Array(_)) => String::new(),
        Some(Value::Object(_)) => "[object Object]".into(),
    }
}

/// JS `Number(s)` for a string.
fn js_number_str(s: &str) -> f64 {
    let t = s.trim();
    if t.is_empty() {
        return 0.0;
    }
    match t.parse::<f64>() {
        Ok(f) if f.is_finite() && !t.to_ascii_lowercase().contains("inf") && !t.to_ascii_lowercase().contains("nan") => f,
        _ => f64::NAN,
    }
}

/// JS `Number(v)`.
fn js_number(v: Option<&Value>) -> f64 {
    match v {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(s)) => js_number_str(s),
        Some(Value::Null) => 0.0,
        Some(Value::Bool(b)) => f64::from(u8::from(*b)),
        _ => f64::NAN,
    }
}

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

fn re(cell: &'static OnceLock<Regex>, pat: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pat).expect("static regex"))
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "JS number semantics of the Node host: floats saturate and are range-checked; timings and ids fit"
)]
fn as_i64(v: Option<&Value>) -> i64 {
    v.and_then(serde_json::Value::as_f64).map_or(0, |f| f as i64)
}

// ---------------------------------------------------------------- errors

/// Codes a client may retry automatically.
pub const RETRYABLE_CODES: &[&str] = &["E_TIMEOUT", "E_TRANSPORT", "E_RENDERER_CRASHED", "E_TARGET_CLOSED", "E_BROWSER_CRASHED", "E_BUSY"];
pub const PROTOCOL_VERSION: u32 = 2;
pub const PROTOCOL_MIN_VERSION: u32 = 2;

/// Whether `code` is in `RETRYABLE_CODES`.
pub fn is_retryable(code: &str) -> bool {
    RETRYABLE_CODES.contains(&code)
}

/// `new MosioError(code, message, { fix, retryable, details }).toJSON()`: the wire `error` object.
pub fn mosio_error(code: &str, message: &str, fix: Option<&str>, retryable: bool, details: Option<Value>) -> Value {
    static CODE_PREFIX: OnceLock<Regex> = OnceLock::new();
    let full = format!("{code}: {message}");
    let msg = re(&CODE_PREFIX, r"^[EW]_[A-Z0-9_]+: ").replace(&full, "").into_owned();
    let mut m = Map::new();
    m.insert("code".into(), json!(code));
    m.insert("message".into(), json!(msg));
    if let Some(f) = fix {
        m.insert("fix".into(), json!(f));
    }
    m.insert("retryable".into(), json!(retryable));
    if let Some(d) = details {
        m.insert("details".into(), d);
    }
    Value::Object(m)
}

/// The `error` object of a response for an `RpcError`.
pub fn rpc_error_json(e: &super::iface::RpcError) -> Value {
    mosio_error(&e.code, &e.message, e.fix.as_deref(), e.retryable, e.details.clone())
}

/// `MosioError.from(<object with code and message>).toJSON()`; any other value becomes `E_INTERNAL`.
pub fn error_from_value(v: &Value) -> Value {
    if let Some(o) = v.as_object()
        && let Some(code) = o.get("code").and_then(Value::as_str)
        && o.contains_key("message")
    {
        let retryable = o.get("retryable").and_then(Value::as_bool).unwrap_or(false) || is_retryable(code);
        let message = js_string(o.get("message"));
        let fix = o.get("fix").and_then(Value::as_str);
        let details = nn(o.get("details")).cloned();
        return mosio_error(code, &message, fix, retryable, details);
    }
    error_from_message(&js_string(Some(v)))
}

/// `MosioError.from(new Error(msg)).toJSON()`: "`E_X`: text" keeps its code, anything else is `E_INTERNAL`.
pub fn error_from_message(msg: &str) -> Value {
    static RE: OnceLock<Regex> = OnceLock::new();
    match re(&RE, r"(?s)^([EW]_[A-Z0-9_]+):\s*(.*)$").captures(msg) {
        Some(c) => mosio_error(&c[1], &c[2], None, false, None),
        None => mosio_error("E_INTERNAL", msg, None, false, None),
    }
}

/// Protocol version both sides speak, or None when they share none.
pub fn negotiate(client_min: u32, client_max: u32, server_min: u32, server_max: u32) -> Option<u32> {
    let v = client_max.min(server_max);
    (v >= client_min && v >= server_min).then_some(v)
}

/// The capability gating a call (`featureOf`); None for an ungated or unknown method.
pub fn feature_of(method: &str, params: &Value) -> Option<&'static str> {
    let m = METHODS.iter().find(|m| m.name == method)?;
    match m.feature {
        FeatureRule::None => None,
        FeatureRule::Fixed(f) => Some(f),
        FeatureRule::By(by, map) => {
            let v = params.get(by)?.as_str()?;
            map.iter().find(|(k, _)| *k == v).map(|(_, f)| *f)
        }
    }
}

// ---------------------------------------------------------------- manifest

fn safe_pos(f: f64) -> bool {
    f.is_finite() && f.fract() == 0.0 && f > 0.0 && f <= 9_007_199_254_740_991.0
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// `rational(num, den)`: a reduced positive rational, `E_RATE` otherwise.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "JS number semantics of the Node host: floats saturate and are range-checked; timings and ids fit"
)]
fn rational(num: f64, den: f64) -> R<(u64, u64)> {
    if !safe_pos(num) || !safe_pos(den) {
        return Err(ProtoError::new("E_RATE", format!("{}/{} must be positive integers", js_num_str(num), js_num_str(den))));
    }
    let (n, d) = (num as u64, den as u64);
    let g = gcd(n, d);
    Ok((n / g, d / g))
}

fn rate_value(r: (u64, u64)) -> Value {
    json!({"num": r.0, "den": r.1})
}

/// The reduced frame rate of an `fps` as written: an integer, "N/D" or {num, den}.
fn manifest_rate(fps: Option<&Value>) -> R<(u64, u64)> {
    match fps {
        Some(Value::Number(n)) => rational(n.as_f64().unwrap_or(f64::NAN), 1.0),
        Some(Value::String(s)) => {
            let mut it = s.split('/');
            let n = it.next().unwrap_or("");
            let d = it.next().unwrap_or("1");
            rational(js_number_str(n), js_number_str(d))
        }
        Some(Value::Object(o)) => rational(js_number(o.get("num")), js_number(o.get("den"))),
        _ => Err(ProtoError::new("E_RATE", "fps is missing or not a number, \"N/D\" or {num, den}")),
    }
}

/// The path of an `assets` entry (a string, or an object with `path`).
pub fn asset_path(a: &Value) -> Option<String> {
    match a {
        Value::String(s) => Some(s.clone()),
        Value::Object(o) => o.get("path").and_then(Value::as_str).map(str::to_string),
        _ => None,
    }
}

/// The runtime's view of a manifest of either format: `fps` a number, `rate` the exact rational, `assets` as paths.
#[expect(
    clippy::cast_precision_loss,
    reason = "JS number semantics of the Node host: floats saturate and are range-checked; timings and ids fit"
)]
pub fn normalize_manifest(m: &Value) -> R<Value> {
    let r = manifest_rate(m.get("fps"))?;
    let mut o = m.as_object().cloned().unwrap_or_default();
    o.insert("fps".into(), jnum(r.0 as f64 / r.1 as f64));
    o.insert("rate".into(), rate_value(r));
    match m.get("assets").and_then(Value::as_array) {
        Some(a) => {
            o.insert("assets".into(), Value::Array(a.iter().map(|x| asset_path(x).map_or(Value::Null, Value::from)).collect()));
        }
        None => {
            o.remove("assets");
        }
    }
    Ok(Value::Object(o))
}

/// The kind of an asset from its file extension.
pub fn asset_kind(path: &str) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "avif" => "image",
        "mp4" | "webm" | "mov" => "video",
        "wav" | "mp3" | "ogg" | "m4a" | "flac" => "audio",
        "otf" | "ttf" | "woff" | "woff2" => "font",
        "json" | "txt" | "csv" => "data",
        "css" => "style",
        "js" | "mjs" => "script",
        _ => "other",
    }
}

/// A video's frame rate as {num, den} (`videoRate`).
pub fn video_rate(v: &Value) -> Value {
    match v.get("fps") {
        Some(Value::Number(n)) => json!({"num": n, "den": 1}),
        f => {
            let g = |k: &str| js_number(f.and_then(|x| x.get(k)));
            json!({"num": jnum(g("num")), "den": jnum(g("den"))})
        }
    }
}

/// `title` / `role` of a scene from `extensions["mosio.scenes"]`, re-validated like the Core; keys only when valid.
pub fn scene_meta(m: &Value, id: &str) -> Map<String, Value> {
    static ROLE: OnceLock<Regex> = OnceLock::new();
    let mut out = Map::new();
    let e = m.pointer("/extensions").and_then(|x| x.get("mosio.scenes")).and_then(|x| x.get("scenes")).and_then(|x| x.get(id));
    if let Some(t) = e.and_then(|x| x.get("title")).and_then(Value::as_str)
        && t == t.trim()
        && !t.is_empty()
        && t.chars().count() <= 80
        && !t.chars().any(|c| matches!(c as u32, 0..=0x1f | 0x7f..=0x9f))
    {
        out.insert("title".into(), json!(t));
    }
    if let Some(r) = e.and_then(|x| x.get("role")).and_then(Value::as_str)
        && re(&ROLE, r"^[a-z][a-z0-9_-]{0,31}$").is_match(r)
    {
        out.insert("role".into(), json!(r));
    }
    out
}

// ---------------------------------------------------------------- layout, snapshot, timeline

#[derive(Debug, Clone)]
pub struct SceneSpan {
    pub id: String,
    pub frames: i64,
    pub start: i64,
    pub end: i64,
}
#[derive(Debug, Clone)]
pub struct TransitionSpan {
    pub from: String,
    pub to: String,
    pub kind: String,
    pub frames: i64,
    pub start: i64,
    pub end: i64,
}
#[derive(Debug, Clone)]
pub struct Layout {
    pub total_frames: i64,
    pub scenes: Vec<SceneSpan>,
    pub transitions: Vec<TransitionSpan>,
}

fn s_of(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

/// End of the media tracks: max(clip.start + clip.frames), 0 without tracks.
pub fn tracks_end(tracks: Option<&Value>) -> i64 {
    let mut end = 0;
    for t in tracks.and_then(Value::as_array).into_iter().flatten() {
        for c in t.get("clips").and_then(Value::as_array).into_iter().flatten() {
            end = end.max(as_i64(c.get("start")) + as_i64(c.get("frames")));
        }
    }
    end
}

/// Global layout of the scene program (`layoutTimeline`): scenes in order, transitions overlap, total = max(program, extent).
pub fn layout_timeline(scenes: &[Value], transitions: &[Value], extent: i64) -> Layout {
    let mut spans = Vec::new();
    let mut tspans = Vec::new();
    let mut cursor = 0i64;
    for (i, s) in scenes.iter().enumerate() {
        let frames = as_i64(s.get("frames"));
        let start = cursor;
        let id = s_of(s, "id");
        spans.push(SceneSpan { id: id.clone(), frames, start, end: start + frames });
        let t = scenes.get(i + 1).and_then(|n| {
            let nid = s_of(n, "id");
            transitions.iter().find(|t| s_of(t, "from") == id && s_of(t, "to") == nid)
        });
        let overlap = t.map_or(0, |t| as_i64(t.get("frames")));
        if let Some(t) = t {
            tspans.push(TransitionSpan {
                from: s_of(t, "from"),
                to: s_of(t, "to"),
                kind: s_of(t, "kind"),
                frames: overlap,
                start: start + frames - overlap,
                end: start + frames,
            });
        }
        cursor = start + frames - overlap;
    }
    let sum: i64 =
        scenes.iter().map(|s| as_i64(s.get("frames"))).sum::<i64>() - transitions.iter().map(|t| as_i64(t.get("frames"))).sum::<i64>();
    Layout { total_frames: 0.max(sum).max(extent), scenes: spans, transitions: tspans }
}

/// `assetUrl`: the URL for a declared asset path, when the runtime serves it.
pub type AssetUrlFn = dyn Fn(&str) -> Option<String>;

/// What `snapshot_from_manifest` needs besides the manifest.
pub struct SnapshotOptions<'a> {
    pub project_id: &'a str,
    pub revision_id: Option<&'a str>,
    pub dirty: Option<bool>,
    pub seq: u64,
    /// URL a client may fetch a declared asset from (`assetUrl`), if the runtime serves it
    pub asset_url: Option<&'a AssetUrlFn>,
}

fn copy_if_present(dst: &mut Map<String, Value>, src: &Value, key: &str) {
    if let Some(v) = src.get(key) {
        dst.insert(key.into(), v.clone());
    }
}

/// `snapshotFromManifest`: the protocol `ProjectSnapshot` of a normalized manifest (see `normalize_manifest`).
pub fn snapshot_from_manifest(m: &Value, o: &SnapshotOptions) -> R<Value> {
    let empty = Vec::new();
    let arr = |k: &str| m.get(k).and_then(Value::as_array).unwrap_or(&empty);
    let scenes = arr("scenes");
    let layout = layout_timeline(scenes, arr("transitions"), tracks_end(m.get("tracks")));
    let asset = |path: &str, declared: &str| {
        let mut a = Map::new();
        a.insert("path".into(), json!(path));
        a.insert("kind".into(), json!(asset_kind(path)));
        a.insert("declared_as".into(), json!(declared));
        if let Some(u) = o.asset_url.and_then(|f| f(path)).filter(|u| !u.is_empty()) {
            a.insert("url".into(), json!(u));
        }
        Value::Object(a)
    };
    let rate = match nn(m.get("rate")) {
        Some(r) => r.clone(),
        None => rate_value(rational(js_number(m.get("fps")), 1.0)?),
    };
    let mut comp = Map::new();
    comp.insert("width".into(), m.get("width").cloned().unwrap_or(Value::Null));
    comp.insert("height".into(), m.get("height").cloned().unwrap_or(Value::Null));
    comp.insert("rate".into(), rate);
    comp.insert("total_frames".into(), json!(layout.total_frames));
    comp.insert("background".into(), nn(m.get("background")).cloned().unwrap_or(json!("#000000")));
    comp.insert("seed".into(), nn(m.get("seed")).cloned().unwrap_or(json!(0)));
    comp.insert("libraries".into(), nn(m.get("libraries")).cloned().unwrap_or(json!([])));
    let scene_out: Vec<Value> = scenes
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let mut e = Map::new();
            for k in ["id", "src", "frames"] {
                copy_if_present(&mut e, s, k);
            }
            e.insert("start_frame".into(), json!(layout.scenes[i].start));
            e.extend(scene_meta(m, &s_of(s, "id")));
            Value::Object(e)
        })
        .collect();
    let trans_out: Vec<Value> = layout
        .transitions
        .iter()
        .map(|t| json!({"from": t.from, "to": t.to, "kind": t.kind, "frames": t.frames, "start_frame": t.start}))
        .collect();
    let audio_out: Vec<Value> = arr("audio")
        .iter()
        .map(|a| {
            let mut e = Map::new();
            copy_if_present(&mut e, a, "id");
            copy_if_present(&mut e, a, "src");
            e.insert("start_frame".into(), nn(a.get("start_frame")).cloned().unwrap_or(json!(0)));
            e.insert("gain_db".into(), nn(a.get("gain_db")).cloned().unwrap_or(json!(0)));
            Value::Object(e)
        })
        .collect();
    let mut assets: Vec<Value> = arr("shared").iter().filter_map(Value::as_str).map(|p| asset(p, "shared")).collect();
    assets.extend(arr("assets").iter().filter_map(Value::as_str).map(|p| asset(p, "asset")));
    Ok(json!({
        "project_id": o.project_id,
        "name": m.get("name").cloned().unwrap_or(Value::Null),
        "description": nn(m.get("description")).cloned().unwrap_or(json!("")),
        "format_version": m.get("mosio").cloned().unwrap_or(Value::Null),
        "revision_id": o.revision_id,
        "dirty": o.dirty,
        "composition": comp,
        "scenes": scene_out,
        "transitions": trans_out,
        "audio": audio_out,
        "assets": assets,
        "seq": o.seq,
    }))
}

/// `deriveTimeline`: the read-only timeline projection of a snapshot (scene track, transition track, one track per audio entry).
pub fn derive_timeline(s: &Value) -> Value {
    let empty = Vec::new();
    let arr = |k: &str| s.get(k).and_then(Value::as_array).unwrap_or(&empty);
    let total = s.pointer("/composition/total_frames").cloned().unwrap_or(Value::Null);
    let total_i = as_i64(Some(&total));
    let last = |p: &str| p.rsplit('/').next().unwrap_or("").to_string();
    let scene_clips: Vec<Value> = arr("scenes")
        .iter()
        .map(|sc| {
            let id = s_of(sc, "id");
            let (st, fr) = (as_i64(sc.get("start_frame")), as_i64(sc.get("frames")));
            json!({"id": format!("scene:{id}"), "track_id": "scenes", "label": last(&s_of(sc, "src")), "range": {"start": st, "end": st + fr}, "source": {"kind": "scene", "scene_id": id, "in_frame": 0}})
        })
        .collect();
    let trans_clips: Vec<Value> = arr("transitions")
        .iter()
        .map(|t| {
            let (from, to, kind) = (s_of(t, "from"), s_of(t, "to"), s_of(t, "kind"));
            let (st, fr) = (as_i64(t.get("start_frame")), as_i64(t.get("frames")));
            json!({"id": format!("transition:{from}>{to}"), "track_id": "transitions", "label": kind, "range": {"start": st, "end": st + fr}, "source": {"kind": "transition", "from": from, "to": to, "effect": kind}})
        })
        .collect();
    let mut tracks = vec![
        json!({"id": "scenes", "kind": "scene", "label": "Motion", "clips": scene_clips}),
        json!({"id": "transitions", "kind": "transition", "label": "Transitions", "clips": trans_clips}),
    ];
    for a in arr("audio") {
        let id = s_of(a, "id");
        let src = s_of(a, "src");
        let start = as_i64(a.get("start_frame")).min(total_i);
        tracks.push(json!({"id": format!("audio:{id}"), "kind": "audio", "label": id, "clips": [{
            "id": format!("audio:{id}:0"), "track_id": format!("audio:{id}"), "label": last(&src),
            "range": {"start": start, "end": total},
            "source": {"kind": "audio", "track_id": id, "asset": src, "gain_db": a.get("gain_db").cloned().unwrap_or(Value::Null)},
        }]}));
    }
    json!({
        "revision_id": s.get("revision_id").cloned().unwrap_or(Value::Null),
        "rate": s.pointer("/composition/rate").cloned().unwrap_or(Value::Null),
        "total_frames": total,
        "derived": true,
        "tracks": tracks,
    })
}

// ---------------------------------------------------------------- revisions, diff

/// `revisionsFromCoreLog`: the `mosio log` entries (oldest first) as protocol `RevisionInfo`, newest first, one per id.
pub fn revisions_from_core_log(entries: &Value, head: Option<&str>) -> Value {
    let mut firsts: Vec<&Value> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for e in entries.as_array().into_iter().flatten() {
        if seen.insert(js_string(e.get("id"))) {
            firsts.push(e);
        }
    }
    firsts.reverse();
    Value::Array(
        firsts
            .into_iter()
            .map(|e| {
                let id = js_string(e.get("id"));
                let mut o = Map::new();
                o.insert("id".into(), json!(id));
                o.insert("parent".into(), nn(e.get("parent")).cloned().unwrap_or(Value::Null));
                if let Some(v) = e.get("message") {
                    o.insert("message".into(), v.clone());
                }
                if let Some(v) = e.get("created_unix") {
                    o.insert("created_unix".into(), v.clone());
                }
                if let Some(p) = e.get("prompt").filter(|p| p.as_array().is_some_and(|a| !a.is_empty())) {
                    o.insert("prompt".into(), p.clone());
                }
                for k in ["model", "take"] {
                    if let Some(v) = e.get(k).filter(|v| v.as_str().is_some_and(|s| !s.is_empty())) {
                        o.insert(k.into(), v.clone());
                    }
                }
                let is_head = head == Some(id.as_str());
                o.insert("status".into(), json!(if is_head { "working" } else { "historical" }));
                o.insert("status_source".into(), json!("runtime"));
                let author = match nn(e.get("author")) {
                    Some(a) => {
                        let kind = match a.get("kind").and_then(Value::as_str) {
                            Some("human") => "user",
                            Some("agent") => "agent",
                            Some("system") => "system",
                            _ => "unknown",
                        };
                        let mut m = Map::new();
                        m.insert("kind".into(), json!(kind));
                        if let Some(n) = a.get("id") {
                            m.insert("name".into(), n.clone());
                        }
                        Value::Object(m)
                    }
                    None => json!({"kind": "unknown"}),
                };
                o.insert("author".into(), author);
                o.insert("head".into(), json!(is_head));
                Value::Object(o)
            })
            .collect(),
    )
}

/// `changeSetFromCoreDiff`: a `mosio diff` document + the `to` snapshot as a `ChangeSet` with affected scenes and ranges.
/// `scene_reads`: per scene (in order) the files it reads, when known.
pub fn change_set_from_core_diff(diff: &Value, to: &Value, scene_reads: Option<&[(String, Vec<String>)]>) -> Value {
    let empty = Vec::new();
    let scenes = to.get("scenes").and_then(Value::as_array).unwrap_or(&empty);
    let mut affected: Vec<String> = Vec::new();
    let add = |affected: &mut Vec<String>, id: &str| {
        if !affected.iter().any(|a| a == id) {
            affected.push(id.to_string());
        }
    };
    let mut whole = false;
    let changes = diff.get("changes").and_then(Value::as_array).unwrap_or(&empty);
    for c in changes {
        let file = s_of(c, "file");
        if file.starts_with("review/") {
            continue;
        }
        if let Some(s) = scenes.iter().find(|s| s_of(s, "src") == file) {
            add(&mut affected, &s_of(s, "id"));
            continue;
        }
        if let Some(reads) = scene_reads {
            let readers: Vec<&String> =
                reads.iter().filter(|(_, r)| r.iter().any(|x| x.strip_prefix('/').unwrap_or(x) == file)).map(|(id, _)| id).collect();
            if !readers.is_empty() {
                for id in readers {
                    add(&mut affected, id);
                }
                continue;
            }
        }
        whole = true;
    }
    if whole {
        for s in scenes {
            add(&mut affected, &s_of(s, "id"));
        }
    }
    let trans = to.get("transitions").and_then(Value::as_array).unwrap_or(&empty);
    let layout = layout_timeline(scenes, trans, as_i64(to.pointer("/composition/total_frames")));
    let mut ranges: Vec<(i64, i64)> = layout.scenes.iter().filter(|s| affected.contains(&s.id)).map(|s| (s.start, s.end)).collect();
    ranges.sort_by_key(|r| r.0);
    let mut merged: Vec<(i64, i64)> = Vec::new();
    for r in ranges {
        match merged.last_mut() {
            Some(l) if r.0 <= l.1 => l.1 = l.1.max(r.1),
            _ => merged.push(r),
        }
    }
    json!({
        "from": diff.get("from").cloned().unwrap_or(Value::Null),
        "to": diff.get("to").cloned().unwrap_or(Value::Null),
        "changes": changes,
        "affected_scenes": affected,
        "changed_ranges": merged.iter().map(|r| json!({"start": r.0, "end": r.1})).collect::<Vec<_>>(),
        "whole_project": whole,
    })
}

// ---------------------------------------------------------------- findings, boxes

/// `findingFromCore`: a Core inspection/preview finding as a protocol Finding.
pub fn finding_from_core(f: &Value) -> Value {
    let st = |k: &str| f.get(k).and_then(Value::as_str);
    let mut o = Map::new();
    o.insert("code".into(), json!(st("code").unwrap_or("E_INTERNAL")));
    let sev = st("severity").filter(|s| ["error", "warning", "info"].contains(s)).unwrap_or("warning");
    o.insert("severity".into(), json!(sev));
    o.insert("detail".into(), json!(st("detail").or(st("message")).unwrap_or("")));
    for (src, dst) in [("fix", "fix"), ("scene", "scene_id"), ("id", "element_id")] {
        if let Some(s) = st(src).filter(|s| !s.is_empty()) {
            o.insert(dst.into(), json!(s));
        }
    }
    if let Some(n) = f.get("frame").filter(|v| v.is_number()) {
        o.insert("frame".into(), n.clone());
    }
    for k in ["evidence_image", "source"] {
        if let Some(s) = st(k).filter(|s| !s.is_empty()) {
            o.insert(k.into(), json!(s));
        }
    }
    Value::Object(o)
}

/// `boxFromCore`: a Core still box `{id, rect, visible, text?, text_overflow?}` as a protocol `ElementBox`.
/// `rect` is `[x, y, w, h]` (object forms accepted); anything else is `E_BAD_RESPONSE`.
pub fn box_from_core(b: &Value) -> R<Value> {
    let id = js_string(b.get("id"));
    let raw = b.get("rect");
    let bad = |what: &str| ProtoError::new("E_BAD_RESPONSE", format!("element box {id} {what}"));
    let nums = |v: &Value| v.is_number();
    let rect: [Value; 4] = match raw {
        Some(Value::Array(a)) if a.len() == 4 && a.iter().all(nums) => [a[0].clone(), a[1].clone(), a[2].clone(), a[3].clone()],
        Some(r @ (Value::Array(_) | Value::Object(_))) => {
            let pick = |a: &str, b2: &str| nn(r.get(a)).or(nn(r.get(b2))).cloned();
            let got: Vec<Value> =
                [pick("x", "left"), pick("y", "top"), pick("width", "w"), pick("height", "h")].into_iter().flatten().filter(nums).collect();
            <[Value; 4]>::try_from(got).map_err(|_| bad("rect is not numeric"))?
        }
        _ => return Err(bad("has no usable rect")),
    };
    let [x, y, width, height] = rect;
    let mut o = Map::new();
    o.insert("id".into(), json!(id));
    o.insert("rect".into(), json!({"x": x, "y": y, "width": width, "height": height}));
    o.insert("visible".into(), json!(b.get("visible") != Some(&Value::Bool(false))));
    if let Some(t) = b.get("text").filter(|v| v.is_string()) {
        o.insert("text".into(), t.clone());
    }
    if let Some(t) = b.get("text_overflow").filter(|v| v.is_boolean()) {
        o.insert("text_overflow".into(), t.clone());
    }
    Ok(Value::Object(o))
}

#[cfg(test)]
mod tests;
