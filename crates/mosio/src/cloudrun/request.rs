//! Validation of the service's JSON requests. Pure functions: a refused request is HTTP 400 with the message.

use serde_json::{Map, Value};

/// The flags a caller may pass through `args`.
const ALLOWED_FLAGS: [&str; 5] = ["--no-cache", "--no-canary", "--workers", "--preset", "--quality"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Plan,
    Part,
    Assemble,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Plan => "plan",
            Kind::Part => "part",
            Kind::Assemble => "assemble",
        }
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct RenderReq {
    pub project_url: String,
    pub output_url: String,
    pub subdir: Option<String>,
    pub video: Option<String>,
    pub extra: Vec<String>,
    /// Set for `source: hyperframes`: the archive is a composition site, imported at this frame rate.
    pub fps: Option<u32>,
    /// The project's shared segment cache (gs:// or https:// prefix): units it holds are not rendered again, the ones this
    /// render makes are stored there. Ignored for `source: hyperframes` (an import renders without a cache).
    pub cache_url: Option<String>,
}

#[derive(Debug, Default, PartialEq)]
pub struct SplitReq {
    pub project_url: String,
    pub prefix: String,
    pub output_url: Option<String>,
    pub cache_url: Option<String>,
    pub index: Option<usize>,
    pub subdir: Option<String>,
    pub video: Option<String>,
    pub extra: Vec<String>,
    pub fps: Option<u32>,
    pub parts: Option<u64>,
    pub max_frames: Option<u64>,
    /// `MOSIO_CHUNK_FRAMES` for this request: a frame count or `auto`.
    pub chunk_frames: Option<String>,
}

type Checked<T> = Result<T, String>;

fn object(body: &[u8]) -> Checked<Map<String, Value>> {
    match serde_json::from_slice::<Value>(body) {
        Err(_) => Err("invalid JSON".into()),
        Ok(Value::Object(m)) => Ok(m),
        Ok(_) => Err("project_url and output_url are required".into()),
    }
}

fn present(m: &Map<String, Value>, k: &str) -> bool {
    !matches!(m.get(k), None | Some(Value::Null) | Some(Value::Bool(false))) && m.get(k) != Some(&Value::String(String::new()))
}

fn url_ok(m: &Map<String, Value>, k: &str) -> bool {
    m.get(k).and_then(Value::as_str).is_some_and(|s| s.starts_with("gs://") || s.starts_with("https://"))
}

fn opt_str(m: &Map<String, Value>, k: &str) -> Checked<Option<String>> {
    match m.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("{k} must be a string")),
    }
}

fn opt_count(m: &Map<String, Value>, k: &str) -> Checked<Option<u64>> {
    match m.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_u64().map(Some).ok_or_else(|| format!("{k} must be a number")),
    }
}

fn req_str(m: &Map<String, Value>, k: &str) -> String {
    m.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

/// `args`: a list of strings that names only the allowed flags.
pub fn check_args(m: &Map<String, Value>) -> Checked<Vec<String>> {
    let bad = |_: ()| "args must be a list of strings".to_string();
    let extra: Vec<String> = match m.get("args") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(a)) => a.iter().map(|v| v.as_str().map(String::from).ok_or(())).collect::<Result<_, _>>().map_err(bad)?,
        Some(_) => return Err("args must be a list of strings".into()),
    };
    if extra.iter().any(|a| a.starts_with('-') && !ALLOWED_FLAGS.contains(&a.split('=').next().unwrap_or(""))) {
        return Err("unsupported render argument".into());
    }
    Ok(extra)
}

/// `source`: `mosio` (the archive is a project) or `hyperframes` (a composition site; `fps` and `quality` as the render
/// task's). Returns the frame rate to import at, and adds the flags that a `hyperframes` render implies.
fn source_opts(m: &Map<String, Value>, extra: &mut Vec<String>, no_cache: bool) -> Checked<Option<u32>> {
    match m.get("source") {
        None => return Ok(None),
        Some(Value::String(s)) if s == "mosio" => return Ok(None),
        Some(Value::String(s)) if s == "hyperframes" => {}
        Some(_) => return Err("source is mosio or hyperframes".into()),
    }
    let fps = match m.get("fps") {
        None => 30,
        Some(v) => v.as_f64().filter(|f| [24.0, 30.0, 60.0].contains(f)).map(|f| f as u32).ok_or("fps is 24, 30 or 60")?,
    };
    let quality = match m.get("quality") {
        None => "looks",
        Some(v) => v.as_str().filter(|q| ["looks", "final", "draft"].contains(q)).ok_or("quality is looks, final or draft")?,
    };
    if quality == "draft" && !extra.iter().any(|a| a == "--preset") {
        extra.extend(["--preset".into(), "draft".into()]);
    }
    if no_cache && !extra.iter().any(|a| a == "--no-cache") {
        extra.push("--no-cache".into());
    }
    Ok(Some(fps))
}

/// `POST /render`.
pub fn parse_render(body: &[u8]) -> Checked<RenderReq> {
    let m = object(body)?;
    if !present(&m, "project_url") || !present(&m, "output_url") {
        return Err("project_url and output_url are required".into());
    }
    if !url_ok(&m, "project_url") || !url_ok(&m, "output_url") {
        return Err("project_url and output_url must be gs:// or https://".into());
    }
    let mut extra = check_args(&m)?;
    if present(&m, "cache_url") && !url_ok(&m, "cache_url") || matches!(m.get("cache_url"), Some(v) if !v.is_null() && !v.is_string()) {
        return Err("cache_url must be gs:// or https://".into());
    }
    // source "hyperframes": nothing is committed (--no-cache)
    let fps = source_opts(&m, &mut extra, true)?;
    Ok(RenderReq {
        project_url: req_str(&m, "project_url"),
        output_url: req_str(&m, "output_url"),
        subdir: opt_str(&m, "subdir")?,
        video: opt_str(&m, "video")?,
        cache_url: m.get("cache_url").and_then(Value::as_str).filter(|_| fps.is_none()).filter(|u| !u.is_empty()).map(String::from),
        extra,
        fps,
    })
}

/// `POST /plan`, `/part`, `/assemble`. `default_quality`: the cloud default for a split render that names none.
pub fn parse_split(kind: Kind, body: &[u8], default_quality: &str) -> Checked<SplitReq> {
    let m = match serde_json::from_slice::<Value>(body) {
        Ok(Value::Object(m)) if present(&m, "project_url") && present(&m, "prefix") => m,
        Ok(_) => return Err("project_url and prefix are required".into()),
        Err(_) => return Err("invalid JSON".into()),
    };
    let mut keys = vec!["project_url", "prefix"];
    if kind == Kind::Assemble {
        keys.push("output_url");
    }
    for k in keys {
        if !url_ok(&m, k) {
            return Err(format!("{k} must be gs:// or https://"));
        }
    }
    if present(&m, "cache_url") && !url_ok(&m, "cache_url") || matches!(m.get("cache_url"), Some(v) if !v.is_null() && !v.is_string()) {
        return Err("cache_url must be gs:// or https://".into());
    }
    let index = match m.get("index") {
        Some(v) if kind == Kind::Part => Some(v.as_u64().map(|n| n as usize).ok_or("index (the part number) is required")?),
        None if kind == Kind::Part => return Err("index (the part number) is required".into()),
        _ => None,
    };
    let mut extra = check_args(&m)?;
    // chunk_frames (a number or "auto"): the plan, every part and the assemble must get the same value; the caller sends it
    let chunk_frames = match m.get("chunk_frames") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s == "auto" => Some("auto".to_string()),
        Some(v) => match v.as_u64().filter(|n| *n <= 100_000) {
            Some(n) => Some(n.to_string()),
            None => return Err("chunk_frames is a number of frames or \"auto\"".into()),
        },
    };
    // a split render does not read MOSIO_QUALITY, so the cloud default (high: JPEG q95 screenshots) is named here
    if !extra.iter().any(|a| a == "--quality") {
        extra.extend(["--quality".into(), default_quality.to_string()]);
    }
    let fps = source_opts(&m, &mut extra, false)?;
    Ok(SplitReq {
        project_url: req_str(&m, "project_url"),
        prefix: req_str(&m, "prefix"),
        output_url: m.get("output_url").and_then(Value::as_str).map(String::from),
        cache_url: m.get("cache_url").and_then(Value::as_str).map(String::from),
        index,
        subdir: opt_str(&m, "subdir")?,
        video: opt_str(&m, "video")?,
        extra,
        fps,
        parts: opt_count(&m, "parts")?,
        max_frames: opt_count(&m, "max_frames")?,
        chunk_frames,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(body: &str) -> Checked<RenderReq> {
        parse_render(body.as_bytes())
    }

    const BASE: &str = r#""project_url":"gs://b/p.tar.gz","output_url":"https://h/o.mp4""#;

    #[test]
    fn a_minimal_render_request_is_accepted() {
        let r = render(&format!("{{{BASE}}}")).unwrap();
        assert_eq!((r.project_url.as_str(), r.fps, r.extra.len()), ("gs://b/p.tar.gz", None, 0));
    }

    #[test]
    fn bad_bodies_are_refused_with_the_old_messages() {
        assert_eq!(render("nope").unwrap_err(), "invalid JSON");
        assert_eq!(render("[]").unwrap_err(), "project_url and output_url are required");
        assert_eq!(render(r#"{"project_url":"gs://b/p"}"#).unwrap_err(), "project_url and output_url are required");
        assert_eq!(
            render(r#"{"project_url":"/etc/passwd","output_url":"gs://b/o"}"#).unwrap_err(),
            "project_url and output_url must be gs:// or https://"
        );
        assert_eq!(
            render(r#"{"project_url":"http://h/p","output_url":"gs://b/o"}"#).unwrap_err(),
            "project_url and output_url must be gs:// or https://"
        );
    }

    #[test]
    fn only_allow_listed_flags_pass() {
        let ok = render(&format!(r#"{{{BASE},"args":["--workers","3","--preset=draft","--no-cache","--no-canary","--quality","high"]}}"#));
        assert!(ok.is_ok());
        assert_eq!(render(&format!(r#"{{{BASE},"args":["--output","/etc/x"]}}"#)).unwrap_err(), "unsupported render argument");
        assert_eq!(render(&format!(r#"{{{BASE},"args":[1]}}"#)).unwrap_err(), "args must be a list of strings");
        assert_eq!(render(&format!(r#"{{{BASE},"args":"--workers"}}"#)).unwrap_err(), "args must be a list of strings");
    }

    #[test]
    fn a_hyperframes_source_gets_fps_draft_preset_and_no_cache() {
        let r = render(&format!(r#"{{{BASE},"source":"hyperframes","quality":"draft"}}"#)).unwrap();
        assert_eq!(r.fps, Some(30));
        assert_eq!(r.extra, ["--preset", "draft", "--no-cache"]);
        let r = render(&format!(r#"{{{BASE},"source":"hyperframes","fps":60,"args":["--preset","final"]}}"#)).unwrap();
        assert_eq!((r.fps, r.extra.as_slice()), (Some(60), ["--preset".to_string(), "final".into(), "--no-cache".into()].as_slice()));
        assert_eq!(render(&format!(r#"{{{BASE},"source":"hyperframes","fps":25}}"#)).unwrap_err(), "fps is 24, 30 or 60");
        assert_eq!(render(&format!(r#"{{{BASE},"source":"hyperframes","quality":"x"}}"#)).unwrap_err(), "quality is looks, final or draft");
        assert_eq!(render(&format!(r#"{{{BASE},"source":"pdf"}}"#)).unwrap_err(), "source is mosio or hyperframes");
    }

    #[test]
    fn the_worker_request_shape_is_accepted() {
        // what the Mosio Cloud render service sends
        let r = render(r#"{"project_url":"gs://b/sites/x/project.tar.gz","output_url":"gs://b/renders/x/output.mp4","source":"hyperframes","fps":30,"quality":"looks","args":["--workers","4"]}"#).unwrap();
        assert_eq!(r.extra, ["--workers", "4", "--no-cache"]);
    }

    #[test]
    fn a_mosio_render_takes_a_cache_url_and_an_import_ignores_it() {
        let r = render(&format!(r#"{{{BASE},"source":"mosio","cache_url":"https://api.example/render-cache/tok/"}}"#)).unwrap();
        assert_eq!(r.cache_url.as_deref(), Some("https://api.example/render-cache/tok/"));
        let r = render(&format!(r#"{{{BASE},"source":"hyperframes","cache_url":"gs://b/cache/p"}}"#)).unwrap();
        assert_eq!(r.cache_url, None, "an imported site renders with --no-cache");
        assert_eq!(render(&format!(r#"{{{BASE},"cache_url":"/tmp/c"}}"#)).unwrap_err(), "cache_url must be gs:// or https://");
        assert_eq!(render(&format!(r#"{{{BASE},"cache_url":3}}"#)).unwrap_err(), "cache_url must be gs:// or https://");
        assert_eq!(render(&format!(r#"{{{BASE},"cache_url":null}}"#)).unwrap().cache_url, None);
    }

    fn split(kind: Kind, body: &str) -> Checked<SplitReq> {
        parse_split(kind, body.as_bytes(), "high")
    }

    #[test]
    fn split_requests_need_their_fields() {
        assert_eq!(split(Kind::Plan, "{}").unwrap_err(), "project_url and prefix are required");
        let p = r#""project_url":"gs://b/p","prefix":"gs://b/run/""#;
        let r = split(Kind::Plan, &format!("{{{p},\"parts\":3}}")).unwrap();
        assert_eq!((r.parts, r.extra.as_slice()), (Some(3), ["--quality".to_string(), "high".into()].as_slice()));
        assert_eq!(split(Kind::Part, &format!("{{{p}}}")).unwrap_err(), "index (the part number) is required");
        assert_eq!(split(Kind::Part, &format!("{{{p},\"index\":2}}")).unwrap().index, Some(2));
        assert_eq!(split(Kind::Assemble, &format!("{{{p}}}")).unwrap_err(), "output_url must be gs:// or https://");
        assert_eq!(split(Kind::Plan, &format!("{{{p},\"cache_url\":\"/tmp\"}}")).unwrap_err(), "cache_url must be gs:// or https://");
    }

    #[test]
    fn chunk_frames_is_a_number_or_auto() {
        let p = r#""project_url":"gs://b/p","prefix":"gs://b/run/""#;
        assert_eq!(split(Kind::Plan, &format!("{{{p},\"chunk_frames\":\"auto\"}}")).unwrap().chunk_frames.as_deref(), Some("auto"));
        assert_eq!(split(Kind::Plan, &format!("{{{p},\"chunk_frames\":240}}")).unwrap().chunk_frames.as_deref(), Some("240"));
        assert!(split(Kind::Plan, &format!("{{{p},\"chunk_frames\":-1}}")).is_err());
        assert!(split(Kind::Plan, &format!("{{{p},\"chunk_frames\":true}}")).is_err());
    }

    #[test]
    fn a_named_quality_is_kept() {
        let p = r#""project_url":"gs://b/p","prefix":"gs://b/run/""#;
        let r = split(Kind::Plan, &format!("{{{p},\"args\":[\"--quality\",\"draft\"]}}")).unwrap();
        assert_eq!(r.extra, ["--quality", "draft"]);
    }
}
