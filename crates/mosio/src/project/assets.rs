//! Param specs, transitions, the asset list and the check report.

use super::*;

pub const PARAM_TYPES: &[&str] = &["string", "number", "color", "boolean", "enum", "font", "image", "asset"];

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ParamSpec {
    #[serde(rename = "type")]
    pub kind: String,
    pub default: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    /// `enum` only
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
}

impl ParamSpec {
    /// Why `v` is not a valid value of this param, if it is not.
    pub(super) fn invalid(&self, v: &serde_json::Value, declared: &HashSet<&str>) -> Option<String> {
        let color = |t: &str| { t.len() == 7 || t.len() == 9 } && t.starts_with('#') && t[1..].bytes().all(|b| b.is_ascii_hexdigit());
        match self.kind.as_str() {
            "string" => (!v.is_string()).then(|| "must be a string".into()),
            "boolean" => (!v.is_boolean()).then(|| "must be true or false".into()),
            "color" => (!v.as_str().is_some_and(color)).then(|| "must be #RRGGBB or #RRGGBBAA".into()),
            "number" => match v.as_f64() {
                None => Some("must be a number".into()),
                Some(x) if self.min.is_some_and(|m| x < m) || self.max.is_some_and(|m| x > m) => {
                    Some(format!("{x} is outside {}..{}", self.min.unwrap_or(f64::NEG_INFINITY), self.max.unwrap_or(f64::INFINITY)))
                }
                _ => None,
            },
            "enum" => {
                (!v.as_str().is_some_and(|t| self.options.iter().any(|o| o == t))).then(|| format!("must be one of {:?}", self.options))
            }
            "font" | "image" | "asset" => match v.as_str() {
                Some(path) if declared.contains(path) => None,
                Some(path) => Some(format!("'{path}' is not declared in assets or shared")),
                None => Some("must be a declared project file path".into()),
            },
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Transition {
    pub from: String,
    pub to: String,
    /// a built-in name (`crossfade`, `wipe-left`, `push-left`, also as `mosio.crossfade`, ...) or a namespaced
    /// `vendor.name` (format 1)
    pub kind: String,
    pub frames: u32,
    /// parameters of the transition kind (format 1); the built-in kinds take none
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, serde_json::Value>,
    /// easing of the transition progress (format 1); the built-in kinds are linear
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub easing: Option<String>,
}

impl Transition {
    /// The built-in effect this transition renders with (`mosio.crossfade` is `crossfade`).
    pub fn effect(&self) -> &str {
        self.kind.strip_prefix("mosio.").unwrap_or(&self.kind)
    }
}

/// One entry of `assets`: a project-relative path, optionally with metadata (format 1, object form).
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AssetMeta {
    /// lowercase hex SHA-256 of the file; `check` verifies it when present (relink: a new path, the same content)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// free-form role, e.g. "footage", "logo"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// a lighter stand-in for previews; never exported
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<AssetProxy>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AssetProxy {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

/// `assets`: reads as the list of declared paths (the engine's view); entries written as objects keep their
/// metadata and are written back as objects, plain strings stay strings.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Assets {
    paths: Vec<String>,
    meta: BTreeMap<String, AssetMeta>,
}

impl Assets {
    pub fn meta(&self, path: &str) -> Option<&AssetMeta> {
        self.meta.get(path)
    }
    pub fn has_objects(&self) -> bool {
        !self.meta.is_empty()
    }
}

impl std::ops::Deref for Assets {
    type Target = Vec<String>;
    fn deref(&self) -> &Vec<String> {
        &self.paths
    }
}

impl std::ops::DerefMut for Assets {
    fn deref_mut(&mut self) -> &mut Vec<String> {
        &mut self.paths
    }
}

impl From<Vec<String>> for Assets {
    fn from(paths: Vec<String>) -> Assets {
        Assets { paths, meta: BTreeMap::new() }
    }
}

/// The object form of an asset entry (strict: an unknown key is an error).
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AssetObject {
    path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    proxy: Option<AssetProxy>,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum AssetEntry {
    Path(String),
    Object(AssetObject),
}

impl Serialize for Assets {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeSeq;
        let mut seq = s.serialize_seq(Some(self.paths.len()))?;
        for p in &self.paths {
            match self.meta.get(p) {
                Some(m) => seq.serialize_element(&AssetObject {
                    path: p.clone(),
                    sha256: m.sha256.clone(),
                    role: m.role.clone(),
                    proxy: m.proxy.clone(),
                })?,
                None => seq.serialize_element(p)?,
            }
        }
        seq.end()
    }
}

impl<'de> Deserialize<'de> for Assets {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Assets, D::Error> {
        let mut a = Assets::default();
        for e in Vec::<AssetEntry>::deserialize(d)? {
            match e {
                AssetEntry::Path(p) => a.paths.push(p),
                AssetEntry::Object(o) => {
                    a.meta.insert(o.path.clone(), AssetMeta { sha256: o.sha256, role: o.role, proxy: o.proxy });
                    a.paths.push(o.path);
                }
            }
        }
        Ok(a)
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AudioTrack {
    pub id: String,
    pub src: String,
    #[serde(default)]
    pub start_frame: u32,
    #[serde(default)]
    pub gain_db: f64,
}

pub const TRANSITION_KINDS: &[&str] = &["crossfade", "wipe-left", "push-left"];

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Issue {
    pub code: &'static str,
    pub message: String,
    pub fix: String,
}

#[derive(Debug, Serialize)]
pub struct CheckReport {
    pub project: String,
    pub dir: PathBuf,
    pub total_frames: u64,
    pub duration_s: f64,
    pub scenes: usize,
    pub errors: Vec<Issue>,
    pub warnings: Vec<Issue>,
}

pub(super) fn r_summary(p: &Project, dir: &Path) -> CheckReport {
    CheckReport {
        project: p.name.clone(),
        dir: dir.to_path_buf(),
        total_frames: p.total_frames(),
        duration_s: p.total_frames() as f64 / p.fps.as_f64().max(1.0),
        scenes: p.scenes.len(),
        errors: vec![],
        warnings: vec![],
    }
}
