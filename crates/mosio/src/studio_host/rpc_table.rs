//! The method table of the protocol (packages/protocol/src/envelope.ts METHODS) and the cheap parameter validation.

use serde_json::{Map, Value};

// ---------------------------------------------------------------------------------------------------------------
// method table (packages/protocol/src/envelope.ts METHODS)
// ---------------------------------------------------------------------------------------------------------------

/// What gates a method in the capability document.
#[derive(Clone, Copy)]
pub enum Feature {
    None,
    Fixed(&'static str),
    /// the feature depends on a string parameter (`preview.media`: role)
    By {
        by: &'static str,
        map: &'static [(&'static str, &'static str)],
    },
}

type Check = fn(&Map<String, Value>) -> Result<(), String>;

pub struct MethodDef {
    pub name: &'static str,
    pub mutating: bool,
    #[expect(dead_code, reason = "kept so the table mirrors the protocol method list; cancel is handled per request")]
    pub cancellable: bool,
    pub feature: Feature,
    /// `name:t` required, `name?:t` optional; t = s string, i integer, u non-negative integer, n number, b bool, o object,
    /// a array, * anything; a leading N makes it nullable. Keys outside the list are refused (strict objects).
    spec: &'static str,
    check: Option<Check>,
}

const fn def(name: &'static str, mutating: bool, cancellable: bool, feature: &'static str, spec: &'static str) -> MethodDef {
    MethodDef {
        name,
        mutating,
        cancellable,
        feature: if feature.is_empty() { Feature::None } else { Feature::Fixed(feature) },
        spec,
        check: None,
    }
}

fn xor_text_runs(m: &Map<String, Value>) -> Result<(), String> {
    if m.contains_key("text") == m.contains_key("runs") { Err("exactly one of text and runs is required".into()) } else { Ok(()) }
}
fn xor_frame_time(m: &Map<String, Value>) -> Result<(), String> {
    if m.contains_key("frame") == m.contains_key("time") { Err("exactly one of frame or time".into()) } else { Ok(()) }
}
fn media_role(m: &Map<String, Value>) -> Result<(), String> {
    match m.get("role").and_then(Value::as_str) {
        Some("proxy" | "export") => Ok(()),
        _ => Err("role: expected one of \"proxy\"|\"export\"".into()),
    }
}

static METHODS: &[MethodDef] = &[
    def("session.hello", false, false, "", "*"),
    def("capabilities.get", false, false, "", ""),
    def("project.list", false, false, "project.snapshot", ""),
    def("project.snapshot", false, false, "project.snapshot", "project_id:s video_id?:s revision_id?:Ns"),
    def("project.check", false, false, "project.check", "project_id:s"),
    def("timeline.get", false, false, "timeline.get", "project_id:s video_id?:s"),
    def("assets.list", false, false, "assets.list", "project_id:s"),
    def("preview.live", false, false, "preview.live", "project_id:s scene_id:s revision_id?:Ns video_id?:s"),
    def("preview.frame", false, true, "preview.frame", "project_id:s revision_id?:Ns scene_id:s frame:u width?:u"),
    def("preview.stills", false, true, "preview.stills", "project_id:s scene_id:s frames:a revision_id?:Ns"),
    def("preview.board", false, true, "preview.board", "project_id:s shots:a revision_id?:Ns request_id?:s"),
    MethodDef {
        name: "preview.media",
        mutating: false,
        cancellable: false,
        feature: Feature::By { by: "role", map: &[("proxy", "preview.media_proxy"), ("export", "preview.final_export")] },
        spec: "project_id:s role:s revision_id?:Ns path?:s video_id?:s",
        check: Some(media_role),
    },
    def("inspection.run", false, true, "inspection.run", "project_id:s scene_id?:s"),
    def("revisions.log", false, false, "revisions.log", "project_id:s take?:s"),
    def("revisions.diff", false, false, "revisions.diff", "project_id:s from:s to:s"),
    def("revisions.commit", true, false, "revisions.commit", "project_id:s message:s"),
    def("revisions.rollback", true, false, "revisions.rollback", "project_id:s revision_id:s"),
    def("revisions.set_status", true, false, "revisions.status", "project_id:s revision_id:s status:s"),
    MethodDef { check: Some(xor_text_runs), ..def("edit.text", true, false, "edit.text", "project_id:s element_id:s text?:s runs?:a") },
    def("edit.text_runs", false, false, "edit.text", "project_id:s element_id:s"),
    def("edit.style", true, false, "edit.style", "project_id:s element_id:s prop:s value:s"),
    def("edit.transform3d", true, false, "edit.transform3d", "project_id:s scene_id:s object_id:s prop:s value:Na"),
    def("files.list", false, false, "files.read", "project_id:s"),
    def("files.read", false, false, "files.read", "project_id:s path:s"),
    def("files.write", true, false, "files.write", "project_id:s path:s content:s message?:s"),
    def("render.plan", false, true, "render.plan", "project_id:s preset?:s video_id?:s"),
    def("render.start", true, false, "render.start", "project_id:s preset?:s message?:s video_id?:s"),
    def("render.get", false, false, "render.start", "job_id:s"),
    def("render.cancel", false, false, "render.cancel", "job_id:s"),
    def("media.capabilities", false, false, "media.probe", ""),
    def("media.manifest", false, false, "media.probe", "project_id:s"),
    def("media.assets", false, false, "media.probe", "project_id:s"),
    def("media.probe", false, true, "media.probe", "project_id:s path:s"),
    def("media.filmstrip", false, true, "media.filmstrip", "project_id:s path:s count?:u height?:u"),
    def("media.waveform", false, true, "media.waveform", "project_id:s path:s samples_per_pixel?:u"),
    MethodDef {
        check: Some(xor_frame_time),
        ..def("media.still", false, true, "media.still", "project_id:s path:s frame?:u time?:s width?:u")
    },
    def("media.cues", false, false, "media.cues", "project_id:s path:s"),
    def("media.clips", false, false, "media.clips", "project_id:s"),
    def("media.edit", true, false, "media.edit", "project_id:s edit:o"),
    def("media.import", true, false, "media.import", "project_id:s source:s as?:s"),
    def("media.frame", false, true, "media.frame", "project_id:s frame:u"),
    def(
        "media.cutout",
        true,
        false,
        "media.cutout",
        "project_id:s path:s as?:s model?:s feather?:u erode?:u clamp?:a smooth?:u keep?:a drop?:a keep_all?:b decontaminate?:b skip_empty?:u",
    ),
    def("media.cutout_get", false, false, "media.cutout", "job_id:s"),
    def("media.cutout_cancel", false, false, "media.cutout", "job_id:s"),
    def("media.plan", false, true, "render.plan", "project_id:s"),
    def("notes.list", false, false, "notes.read", "project_id:s status?:s"),
    def("notes.get", false, false, "notes.read", "project_id:s id:s"),
    def(
        "notes.add",
        true,
        true,
        "notes.write",
        "project_id:s frame:u end_frame?:u shape?:o text:s label?:s kind?:s drawings?:a element?:o capture?:s wait_capture?:b",
    ),
    def("notes.reply", true, false, "notes.write", "project_id:s id:s text:s"),
    def("notes.resolve", true, false, "notes.write", "project_id:s id:s revision_id:s status?:s text?:s"),
    def("notes.reopen", true, false, "notes.write", "project_id:s id:s"),
    def("notes.delete", true, false, "notes.write", "project_id:s id:s"),
    def("notes.restore", true, false, "notes.write", "project_id:s note:o"),
    def("videos.list", false, false, "videos", "project_id:s"),
    def("videos.duplicate", true, false, "videos", "project_id:s video_id:s new_id:s name?:s ratio?:s size?:o"),
    def("videos.set_active", false, false, "videos", "project_id:s video_id:s expect?:s"),
    def("times.list", false, true, "times.read", "project_id:s scene_id?:s"),
    def("times.set", true, false, "times.write", "project_id:s scene_id:s label:s seconds:Nn"),
];

pub fn method(name: &str) -> Option<&'static MethodDef> {
    METHODS.iter().find(|m| m.name == name)
}

/// The capability a call needs (`featureOf`): None when the method is not gated, or the parameter that selects it is missing.
pub fn feature_of(def: &MethodDef, params: &Value) -> Option<&'static str> {
    match def.feature {
        Feature::None => None,
        Feature::Fixed(f) => Some(f),
        Feature::By { by, map } => {
            let v = params.get(by)?.as_str()?;
            map.iter().find(|(k, _)| *k == v).map(|(_, f)| *f)
        }
    }
}

pub(super) fn kind_of(v: Option<&Value>) -> &'static str {
    match v {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    }
}

pub(super) fn is_int(v: &Value) -> bool {
    v.as_i64().is_some() || v.as_u64().is_some() || v.as_f64().is_some_and(|f| f.is_finite() && f.fract() == 0.0)
}

fn type_ok(t: char, v: &Value) -> bool {
    match t {
        's' => v.is_string(),
        'i' => is_int(v),
        'u' => is_int(v) && v.as_f64().is_some_and(|f| f >= 0.0),
        'n' => v.as_f64().is_some_and(f64::is_finite),
        'b' => v.is_boolean(),
        'o' => v.is_object(),
        'a' => v.is_array(),
        _ => true,
    }
}

fn type_name(t: char) -> &'static str {
    match t {
        's' => "string",
        'i' => "integer",
        'u' => "non-negative integer",
        'n' => "number",
        'b' => "boolean",
        'o' => "object",
        'a' => "array",
        _ => "value",
    }
}

/// Cheap parameter validation from the method table: params is an object, no unknown keys, required fields present with
/// the right JSON type. Handlers apply defaults and the finer rules.
pub fn check_params(def: &MethodDef, params: &Value) -> Result<(), String> {
    let Some(obj) = params.as_object() else {
        return Err(format!("expected object, received {}", kind_of(Some(params))));
    };
    let mut known: Vec<&str> = Vec::new();
    for tok in def.spec.split_whitespace() {
        let Some((name, ty)) = tok.split_once(':') else { continue };
        let (name, optional) = match name.strip_suffix('?') {
            Some(n) => (n, true),
            None => (name, false),
        };
        known.push(name);
        let (nullable, t) = match ty.strip_prefix('N') {
            Some(r) => (true, r.chars().next().unwrap_or('*')),
            None => (false, ty.chars().next().unwrap_or('*')),
        };
        match obj.get(name) {
            None if optional => {}
            None => return Err(format!("{name}: expected {}, received undefined", type_name(t))),
            Some(Value::Null) if nullable => {}
            Some(v) if type_ok(t, v) => {}
            Some(v) => return Err(format!("{name}: expected {}, received {}", type_name(t), kind_of(Some(v)))),
        }
    }
    if def.spec != "*"
        && let Some(k) = obj.keys().find(|k| !known.contains(&k.as_str()))
    {
        return Err(format!("Unrecognized key: \"{k}\""));
    }
    if let Some(c) = def.check {
        c(obj)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn table_is_complete_and_params_checked() {
        assert_eq!(METHODS.len(), 58);
        let d = method("preview.media").unwrap();
        assert_eq!(feature_of(d, &json!({"role": "proxy"})), Some("preview.media_proxy"));
        assert_eq!(feature_of(d, &json!({"role": "export"})), Some("preview.final_export"));
        assert_eq!(feature_of(d, &json!({"role": "x"})), None);
        let s = method("project.snapshot").unwrap();
        assert!(check_params(s, &json!({"project_id": "p", "revision_id": null})).is_ok());
        assert!(check_params(s, &json!({})).unwrap_err().starts_with("project_id"));
        assert!(check_params(s, &json!({"project_id": "p", "zzz": 1})).unwrap_err().contains("Unrecognized"));
        assert!(check_params(s, &Value::Null).is_err());
        assert!(check_params(method("edit.text").unwrap(), &json!({"project_id":"p","element_id":"e","text":"a","runs":[]})).is_err());
        assert!(check_params(method("times.set").unwrap(), &json!({"project_id":"p","scene_id":"s","label":"l","seconds":null})).is_ok());
    }
}
