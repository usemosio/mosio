//! `mosio.focus/1` (focus.ts) and `mosio.agent/1` (agent.ts): validation of the Studio's focus update, the document
//! written to `.mosio/focus.json`, and the agent presence answer. Validation follows the zod schemas: strict at the top
//! level of the update and the selection, tolerant (unknown keys dropped, defaults applied) below.

use serde_json::{Map, Value, json};

pub const FOCUS_SCHEMA: &str = "mosio.focus/1";
/// Largest request body the host accepts for a focus update.
pub const FOCUS_MAX_BYTES: usize = 256 * 1024;
pub const FOCUS_STALE_AFTER_S: u64 = 1800;
pub const FOCUS_DEBOUNCE_MS: u64 = 250;
pub const AGENT_SCHEMA: &str = "mosio.agent/1";
pub const AGENT_STALE_AFTER_S: i64 = 30;
pub const AGENT_POLL_MS: u64 = 5000;

struct Issue {
    path: String,
    msg: String,
}
type R<T> = Result<T, Issue>;

fn issue<T>(path: &str, msg: &str) -> R<T> {
    Err(Issue { path: path.into(), msg: msg.into() })
}
fn at(path: &str, k: &str) -> String {
    if path.is_empty() { k.to_string() } else { format!("{path}.{k}") }
}
fn u16len(s: &str) -> usize {
    s.encode_utf16().count()
}

fn object<'a>(v: &'a Value, path: &str) -> R<&'a Map<String, Value>> {
    v.as_object().map_or_else(|| issue(path, "Invalid input: expected object"), Ok)
}
fn strict(m: &Map<String, Value>, path: &str, known: &[&str]) -> R<()> {
    if m.keys().any(|k| !known.contains(&k.as_str())) {
        return issue(path, "Unrecognized key");
    }
    Ok(())
}
/// the field `k` of `m`, required
fn req<'a>(m: &'a Map<String, Value>, path: &str, k: &str) -> R<&'a Value> {
    m.get(k).map_or_else(|| issue(&at(path, k), "Invalid input: expected value, received undefined"), Ok)
}
fn string(v: &Value, path: &str, min: usize, max: usize) -> R<Value> {
    let Some(s) = v.as_str() else { return issue(path, "Invalid input: expected string") };
    let n = u16len(s);
    if n < min {
        return issue(path, "Too small");
    }
    if n > max {
        return issue(path, "Too big");
    }
    Ok(v.clone())
}
fn num(v: &Value, path: &str) -> R<f64> {
    v.as_f64().filter(|_| v.is_number()).map_or_else(|| issue(path, "Invalid input: expected number"), Ok)
}
/// a safe integer >= min
#[expect(
    clippy::cast_possible_truncation,
    reason = "JS number semantics of the Node host: floats saturate and are range-checked; timings and ids fit"
)]
fn int(v: &Value, path: &str, min: i64) -> R<Value> {
    let f = num(v, path)?;
    if f.fract() != 0.0 || f.abs() > 9_007_199_254_740_991.0 {
        return issue(path, "Invalid input: expected int");
    }
    if (f as i64) < min {
        return issue(path, "Too small");
    }
    Ok(super::jnum(f))
}
fn nullable(v: &Value, f: impl FnOnce(&Value) -> R<Value>) -> R<Value> {
    if v.is_null() { Ok(Value::Null) } else { f(v) }
}
fn one_of(v: &Value, path: &str, opts: &[&str]) -> R<Value> {
    match v.as_str() {
        Some(s) if opts.contains(&s) => Ok(v.clone()),
        _ => issue(path, "Invalid option"),
    }
}
fn number(v: &Value, path: &str, ok: impl Fn(f64) -> bool) -> R<Value> {
    let f = num(v, path)?;
    if !ok(f) {
        return issue(path, "Too small");
    }
    Ok(v.clone())
}

fn frame(v: &Value, p: &str) -> R<Value> {
    int(v, p, 0)
}
fn pos_int(v: &Value, p: &str) -> R<Value> {
    int(v, p, 1)
}

fn point(v: &Value, path: &str) -> R<Value> {
    let m = object(v, path)?;
    Ok(json!({"x": number(req(m, path, "x")?, &at(path, "x"), |_| true)?, "y": number(req(m, path, "y")?, &at(path, "y"), |_| true)?}))
}
fn bbox(v: &Value, path: &str) -> R<Value> {
    let m = object(v, path)?;
    let mut o = Map::new();
    for (k, nonneg) in [("x", false), ("y", false), ("width", true), ("height", true)] {
        o.insert(k.into(), number(req(m, path, k)?, &at(path, k), |f| !nonneg || f >= 0.0)?);
    }
    Ok(Value::Object(o))
}
fn time_range(v: &Value, path: &str) -> R<Value> {
    let m = object(v, path)?;
    let s = frame(req(m, path, "start")?, &at(path, "start"))?;
    let e = frame(req(m, path, "end")?, &at(path, "end"))?;
    if e.as_i64() < s.as_i64() {
        return issue(path, "end must be >= start");
    }
    Ok(json!({"start": s, "end": e}))
}
fn viewport(v: &Value, path: &str) -> R<Value> {
    let m = object(v, path)?;
    let mut o = Map::new();
    for k in ["composition_width", "composition_height"] {
        o.insert(k.into(), pos_int(req(m, path, k)?, &at(path, k))?);
    }
    for k in ["stage_width", "stage_height"] {
        o.insert(k.into(), number(req(m, path, k)?, &at(path, k), |f| f >= 0.0)?);
    }
    o.insert("scale".into(), number(req(m, path, "scale")?, &at(path, "scale"), |f| f > 0.0)?);
    for k in ["offset_x", "offset_y"] {
        o.insert(k.into(), number(req(m, path, k)?, &at(path, k), |_| true)?);
    }
    o.insert("device_pixel_ratio".into(), number(req(m, path, "device_pixel_ratio")?, &at(path, "device_pixel_ratio"), |f| f > 0.0)?);
    o.insert("fit".into(), one_of(req(m, path, "fit")?, &at(path, "fit"), &["fit", "fill", "actual", "custom"])?);
    Ok(Value::Object(o))
}
fn source_ref(v: &Value, path: &str) -> R<Value> {
    let m = object(v, path)?;
    let mut o = Map::new();
    o.insert("file".into(), string(req(m, path, "file")?, &at(path, "file"), 0, usize::MAX)?);
    for k in ["line", "column"] {
        if let Some(x) = m.get(k) {
            o.insert(k.into(), pos_int(x, &at(path, k))?);
        }
    }
    if let Some(x) = m.get("selector") {
        o.insert("selector".into(), string(x, &at(path, "selector"), 0, usize::MAX)?);
    }
    if let Some(x) = m.get("element_id") {
        o.insert("element_id".into(), string(x, &at(path, "element_id"), 1, 256)?);
    }
    let c = req(m, path, "confidence")?;
    let Some(cs) = c.as_str() else { return issue(&at(path, "confidence"), "Invalid input: expected string") };
    o.insert("confidence".into(), json!(if ["exact", "attribute", "heuristic"].contains(&cs) { cs } else { "unknown" }));
    Ok(Value::Object(o))
}
fn annotation(v: &Value, path: &str) -> R<Value> {
    let m = object(v, path)?;
    let mut o = Map::new();
    o.insert("id".into(), string(req(m, path, "id")?, &at(path, "id"), 0, usize::MAX)?);
    let sp = at(path, "shape");
    let sh = object(req(m, path, "shape")?, &sp)?;
    let shape = match sh.get("kind").and_then(Value::as_str) {
        Some("point") => json!({"kind": "point", "at": point(req(sh, &sp, "at")?, &at(&sp, "at"))?}),
        Some("rect") => json!({"kind": "rect", "rect": bbox(req(sh, &sp, "rect")?, &at(&sp, "rect"))?}),
        Some("freehand") => {
            let pp = at(&sp, "points");
            let Some(a) = req(sh, &sp, "points")?.as_array() else { return issue(&pp, "Invalid input: expected array") };
            if a.len() < 2 || a.len() > 4096 {
                return issue(&pp, "Invalid array length");
            }
            let pts: R<Vec<Value>> = a.iter().enumerate().map(|(i, p)| point(p, &at(&pp, &i.to_string()))).collect();
            json!({"kind": "freehand", "points": pts?})
        }
        _ => return issue(&at(&sp, "kind"), "Invalid input"),
    };
    o.insert("shape".into(), shape);
    o.insert("frame".into(), frame(req(m, path, "frame")?, &at(path, "frame"))?);
    o.insert("revision_id".into(), nullable(req(m, path, "revision_id")?, |x| string(x, &at(path, "revision_id"), 1, 128))?);
    o.insert(
        "note".into(),
        match m.get("note") {
            None => json!(""),
            Some(x) => string(x, &at(path, "note"), 0, 4000)?,
        },
    );
    let ap = at(path, "author");
    let a = object(req(m, path, "author")?, &ap)?;
    let mut au = Map::new();
    au.insert("kind".into(), one_of(req(a, &ap, "kind")?, &at(&ap, "kind"), &["user", "agent"])?);
    if let Some(n) = a.get("name") {
        au.insert("name".into(), string(n, &at(&ap, "name"), 0, usize::MAX)?);
    }
    o.insert("author".into(), Value::Object(au));
    o.insert("created_at".into(), string(req(m, path, "created_at")?, &at(path, "created_at"), 0, usize::MAX)?);
    Ok(Value::Object(o))
}

fn selection(v: &Value, path: &str) -> R<Value> {
    const KEYS: &[&str] = &[
        "schema",
        "project_id",
        "revision_id",
        "composition_id",
        "element_id",
        "frame",
        "scene_frame",
        "time_range",
        "bounding_box",
        "viewport_transform",
        "source_reference",
        "annotation",
        "user_instruction",
        "preview",
        "mapping",
    ];
    let m = object(v, path)?;
    let p = |k: &str| at(path, k);
    let mut o = Map::new();
    if req(m, path, "schema")?.as_str() != Some("mosio.selection/1") {
        return issue(&p("schema"), "Invalid input: expected \"mosio.selection/1\"");
    }
    o.insert("schema".into(), json!("mosio.selection/1"));
    o.insert("project_id".into(), string(req(m, path, "project_id")?, &p("project_id"), 1, 512)?);
    o.insert("revision_id".into(), nullable(req(m, path, "revision_id")?, |x| string(x, &p("revision_id"), 1, 128))?);
    o.insert("composition_id".into(), string(req(m, path, "composition_id")?, &p("composition_id"), 0, usize::MAX)?);
    o.insert("element_id".into(), nullable(req(m, path, "element_id")?, |x| string(x, &p("element_id"), 1, 256))?);
    o.insert("frame".into(), frame(req(m, path, "frame")?, &p("frame"))?);
    o.insert("scene_frame".into(), nullable(req(m, path, "scene_frame")?, |x| frame(x, &p("scene_frame")))?);
    o.insert("time_range".into(), nullable(req(m, path, "time_range")?, |x| time_range(x, &p("time_range")))?);
    o.insert("bounding_box".into(), nullable(req(m, path, "bounding_box")?, |x| bbox(x, &p("bounding_box")))?);
    o.insert("viewport_transform".into(), nullable(req(m, path, "viewport_transform")?, |x| viewport(x, &p("viewport_transform")))?);
    o.insert("source_reference".into(), nullable(req(m, path, "source_reference")?, |x| source_ref(x, &p("source_reference")))?);
    o.insert("annotation".into(), nullable(req(m, path, "annotation")?, |x| annotation(x, &p("annotation")))?);
    o.insert(
        "user_instruction".into(),
        match m.get("user_instruction") {
            None => json!(""),
            Some(x) => string(x, &p("user_instruction"), 0, 8000)?,
        },
    );
    let pp = p("preview");
    let pv = object(req(m, path, "preview")?, &pp)?;
    o.insert("preview".into(), json!({
        "provider": one_of(req(pv, &pp, "provider")?, &at(&pp, "provider"), &["live-html", "media-proxy", "exact-frame", "final-export"])?,
        "exact": match req(pv, &pp, "exact")? { b @ Value::Bool(_) => b.clone(), _ => return issue(&at(&pp, "exact"), "Invalid input: expected boolean") },
    }));
    o.insert("mapping".into(), one_of(req(m, path, "mapping")?, &p("mapping"), &["element", "coordinates"])?);
    strict(m, path, KEYS)?;
    if o["mapping"] == "element" && o["element_id"].is_null() {
        return issue(path, "mapping 'element' requires element_id");
    }
    Ok(Value::Object(o))
}

fn playhead(v: &Value, path: &str) -> R<Value> {
    let m = object(v, path)?;
    let f = frame(req(m, path, "frame")?, &at(path, "frame"))?;
    let t = number(req(m, path, "time_s")?, &at(path, "time_s"), |x| x >= 0.0)?;
    strict(m, path, &["frame", "time_s"])?;
    Ok(json!({"frame": f, "time_s": t}))
}

fn note_id(v: &Value, path: &str) -> R<Value> {
    match v.as_str() {
        Some(s) if s.len() >= 2 && s.len() <= 10 && s.starts_with('n') && s[1..].bytes().all(|b| b.is_ascii_digit()) => Ok(v.clone()),
        Some(_) => issue(path, "note id must look like n3"),
        None => issue(path, "Invalid input: expected string"),
    }
}

fn update(raw: &Value) -> R<Value> {
    let m = object(raw, "")?;
    let mut o = Map::new();
    o.insert("projectId".into(), string(req(m, "", "projectId")?, "projectId", 1, 4096)?);
    o.insert("selection".into(), nullable(req(m, "", "selection")?, |x| selection(x, "selection"))?);
    o.insert("playhead".into(), nullable(req(m, "", "playhead")?, |x| playhead(x, "playhead"))?);
    o.insert("scene_id".into(), nullable(req(m, "", "scene_id")?, |x| string(x, "scene_id", 1, 64))?);
    if let Some(n) = m.get("note_id") {
        o.insert("note_id".into(), nullable(n, |x| note_id(x, "note_id"))?);
    }
    strict(m, "", &["projectId", "selection", "playhead", "scene_id", "note_id"])?;
    Ok(Value::Object(o))
}

/// `FocusUpdate.safeParse`: the parsed update (defaults applied, unknown nested keys dropped), or `"<path>: <message>"`
/// of the first issue (path "body" at the top), as the host reports it in `E_BAD_FOCUS`.
pub fn validate_focus_update(raw: &Value) -> Result<Value, String> {
    update(raw).map_err(|i| format!("{}: {}", if i.path.is_empty() { "body" } else { &i.path }, i.msg))
}

/// The `.mosio/focus.json` document (`StudioFocus`) for a validated update, stamped with the host clock and pid.
pub fn focus_doc(update: &Value, now_ms: u64, pid: u32) -> Value {
    json!({
        "schema": FOCUS_SCHEMA,
        "updated_at": iso8601_ms(now_ms),
        "updated_unix_ms": now_ms,
        "host_pid": pid,
        "selection": update.get("selection").cloned().unwrap_or(Value::Null),
        "playhead": update.get("playhead").cloned().unwrap_or(Value::Null),
        "scene_id": update.get("scene_id").cloned().unwrap_or(Value::Null),
        "note_id": update.get("note_id").cloned().unwrap_or(Value::Null),
    })
}

/// `Date.toISOString()` of a unix time in milliseconds.
pub fn iso8601_ms(ms: u64) -> String {
    let (secs, milli) = (ms / 1000, ms % 1000);
    let (days, rem) = (secs / 86400, secs % 86400);
    // civil-from-days (Howard Hinnant)
    let z = days.cast_signed() + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{milli:03}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

fn heartbeat(d: &Value) -> Option<Map<String, Value>> {
    let m = d.as_object()?;
    if m.get("schema")?.as_str()? != AGENT_SCHEMA {
        return None;
    }
    let s = |k: &str, max: usize| string(m.get(k)?, k, 0, max).ok();
    let i = |k: &str, min: i64| int(m.get(k)?, k, min).ok();
    let mut o = Map::new();
    o.insert("client".into(), s("client", 64)?);
    if m.contains_key("client_version") {
        o.insert("client_version".into(), s("client_version", 64)?);
    }
    o.insert("pid".into(), i("pid", 1)?);
    o.insert("started".into(), i("started", 0)?);
    o.insert("last_seen".into(), i("last_seen", 0)?);
    if m.contains_key("last_tool") {
        o.insert("last_tool".into(), s("last_tool", 64)?);
    }
    Some(o)
}

/// `evaluateAgents`: the presence answer over the parsed `.mosio/agents/*.json` documents, a clock (unix seconds) and
/// the stale limit (`AGENT_STALE_AFTER_S` by default); anything that is not a heartbeat is ignored.
pub fn evaluate_agents(docs: &[Value], now_s: i64, stale_after_s: i64) -> Value {
    let mut agents: Vec<Map<String, Value>> = Vec::new();
    for d in docs {
        if let Some(mut h) = heartbeat(d) {
            let age = (now_s - h["last_seen"].as_i64().unwrap_or(0)).max(0);
            h.insert("age_s".into(), json!(age));
            h.insert("connected".into(), json!(age <= stale_after_s));
            agents.push(h);
        }
    }
    let key = |a: &Map<String, Value>| (a["last_seen"].as_i64().unwrap_or(0), a["pid"].as_i64().unwrap_or(0));
    agents.sort_by(|a, b| key(b).0.cmp(&key(a).0).then(key(a).1.cmp(&key(b).1)));
    let live: Vec<&Map<String, Value>> = agents.iter().filter(|a| a["connected"] == true).collect();
    let top = live.first();
    let pick = |k: &str| top.and_then(|t| t.get(k)).cloned().unwrap_or(Value::Null);
    json!({
        "ok": true,
        "schema": AGENT_SCHEMA,
        "connected": !live.is_empty(),
        "count": live.len(),
        "stale_after_s": stale_after_s,
        "client": pick("client"),
        "last_seen": pick("last_seen"),
        "last_tool": pick("last_tool"),
        "agents": agents,
    })
}
