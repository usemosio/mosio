//! `mosio.json` (format v0, docs/PROJECT-FORMAT.md): parsing and static validation.
//! Static checks of structure, references and file existence (dependency extraction is in compile.rs).

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

mod assets;
mod check;
mod check_outputs;
pub(crate) use check_outputs::linked_part;
mod load;
#[cfg(test)]
mod tests;
mod types;

pub use self::assets::*;
pub use self::types::*;

/// Largest frame side, and most pixels per frame, a project may ask for (bounds the encoder and capture buffers).
pub const MAX_SIDE: u32 = 16384;
pub const MAX_PIXELS: u64 = 1 << 27;
/// Most frames a project may run in total (about 5.5 hours at 120 fps).
pub const MAX_TOTAL_FRAMES: u64 = 2_400_000;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub mosio: u32,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub width: u32,
    pub height: u32,
    pub fps: Fps,
    /// time model (format 1): only constant frame rate with a 48 kHz audio clock is supported
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<TimeSpec>,
    #[serde(default)]
    pub seed: u64,
    #[serde(default = "default_bg")]
    pub background: String,
    #[serde(default)]
    pub libraries: Vec<String>,
    #[serde(default)]
    pub shared: Vec<String>,
    #[serde(default)]
    pub assets: Assets,
    pub scenes: Vec<Scene>,
    #[serde(default)]
    pub transitions: Vec<Transition>,
    #[serde(default)]
    pub audio: Vec<AudioTrack>,
    #[serde(default)]
    pub output: BTreeMap<String, serde_json::Value>,
    /// Native media tracks (NM extension, additive): decoded footage, stills, external-renderer sequences and
    /// audio composited with the HTML scene program. See docs/media/PROJECT-FORMAT-MEDIA.md.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<Track>,
    /// Native captions (SRT/VTT/ASS through libass), including word-by-word captions (`word-highlight` preset).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub captions: Vec<CaptionTrack>,
    /// Where the HTML scene program sits in the layer stack (default z 0, above z < 0 media).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html_layer: Option<HtmlLayer>,
    /// Chromium renderer profile (docs/3d/RENDERERS.md); absent = the M1 baseline (SwiftShader WebGL, no WebGPU)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renderer: Option<RendererProfile>,
    /// capabilities the project needs ("webgl2", "webgpu", "blender", "blender-eevee", "blender-cycles", "gpu");
    /// rendering fails with E_CAPABILITY_UNAVAILABLE instead of silently degrading
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<String>,
    /// external renderer sources (Blender), shown by scenes through `data-mosio-render="<id>"`
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub renders: Vec<RenderSource>,
    /// default replay mode of every scene (format 1); only "canonical" is supported
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay: Option<String>,
    /// typed project inputs (format 1), given to pages as `__mosio.params`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<Params>,
    /// vendor data (`"vendor.name": {...}`, format 1): ignored by the engine and never part of a cache key, so it can
    /// never change pixels
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: BTreeMap<String, serde_json::Value>,
    /// more videos that share this project's scenes, assets and brand (format 1, additive, gated by
    /// `requires: ["videos>=1"]`); absent = the single video described by the top-level fields. See docs/PROJECT-FORMAT.md.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub videos: Option<VideosBlock>,
    /// top-level keys of a format-1 manifest this engine does not know (a newer minor version): reported as
    /// W_UNKNOWN_FIELD and written back unchanged by [`Project::to_manifest`]
    #[serde(skip)]
    pub unknown_fields: BTreeMap<String, serde_json::Value>,
    /// hand-tuned named time points from `timing.json` (docs/design/TIME-EVENTS.md); not part of `mosio.json`,
    /// filled by [`Project::load`]. A render input: given to pages as `__MOSIO_CFG.timing` and keyed per scene.
    #[serde(skip)]
    pub timing: crate::timing::Overrides,
}

/// Frames per second as a reduced rational. `30`, `"30000/1001"` and `{"num": 30000, "den": 1001}` all read; a
/// decimal such as `29.97` is ambiguous and refused (E_FPS_AMBIGUOUS). It is written back as an integer when it is
/// one, so existing manifests stay byte-stable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fps {
    pub num: u32,
    pub den: u32,
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

impl Fps {
    pub fn new(num: u32, den: u32) -> Result<Fps, String> {
        if den == 0 {
            return Err("E_FPS: the fps denominator must be > 0".into());
        }
        let g = gcd(num, den).max(1);
        Ok(Fps { num: num / g, den: den / g })
    }
    pub fn int(n: u32) -> Fps {
        Fps { num: n, den: 1 }
    }
    pub fn is_integer(&self) -> bool {
        self.den == 1
    }
    pub fn as_f64(&self) -> f64 {
        self.num as f64 / self.den.max(1) as f64
    }
}

impl std::fmt::Display for Fps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.den == 1 { write!(f, "{}", self.num) } else { write!(f, "{}/{}", self.num, self.den) }
    }
}

impl Serialize for Fps {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if self.den == 1 {
            s.serialize_u32(self.num)
        } else {
            use serde::ser::SerializeStruct;
            let mut st = s.serialize_struct("Fps", 2)?;
            st.serialize_field("num", &self.num)?;
            st.serialize_field("den", &self.den)?;
            st.end()
        }
    }
}

impl<'de> Deserialize<'de> for Fps {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Fps, D::Error> {
        use serde::de::Error;
        let v = serde_json::Value::deserialize(d)?;
        let u32_of = |v: &serde_json::Value| v.as_u64().and_then(|n| u32::try_from(n).ok());
        let ambiguous = |shown: &str| {
            D::Error::custom(format!(
                "E_FPS_AMBIGUOUS: fps {shown} is a decimal; write an integer, \"30000/1001\" or {{\"num\": 30000, \"den\": 1001}}"
            ))
        };
        match &v {
            serde_json::Value::Number(n) => match u32_of(&v) {
                Some(x) => Ok(Fps::int(x)),
                None => Err(ambiguous(&n.to_string())),
            },
            serde_json::Value::String(t) => {
                let (a, b) = t.split_once('/').unwrap_or((t.as_str(), "1"));
                match (a.trim().parse::<u32>(), b.trim().parse::<u32>()) {
                    (Ok(a), Ok(b)) => Fps::new(a, b).map_err(D::Error::custom),
                    _ if t.contains('.') => Err(ambiguous(t)),
                    _ => Err(D::Error::custom(format!("E_FPS: fps \"{t}\" is not N or N/D"))),
                }
            }
            serde_json::Value::Object(o) if o.len() == 2 => match (o.get("num").and_then(u32_of), o.get("den").and_then(u32_of)) {
                (Some(a), Some(b)) => Fps::new(a, b).map_err(D::Error::custom),
                _ => Err(D::Error::custom("E_FPS: fps must be {\"num\": N, \"den\": D} with integers")),
            },
            _ => Err(D::Error::custom("E_FPS: fps must be an integer, \"N/D\" or {\"num\": N, \"den\": D}")),
        }
    }
}

/// `time` (format 1). Reserved: constant frame rate and a 48 kHz audio clock, which is what the engine does.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TimeSpec {
    #[serde(default = "default_time_mode")]
    pub mode: String,
    #[serde(default = "default_audio_rate")]
    pub audio_rate: u32,
}

fn default_time_mode() -> String {
    "cfr".into()
}
fn default_audio_rate() -> u32 {
    48000
}

/// The text of a format-0 manifest migrated to format 1: only the version number changes, in place, so formatting
/// and key order stay as the author wrote them. `None` when it already is format 1. The result is checked to be the
/// same document apart from `"mosio"`.
pub fn migrate_text(text: &str) -> Result<Option<String>> {
    let before: serde_json::Value = serde_json::from_str(text).context("E_MANIFEST: parsing mosio.json")?;
    match before.get("mosio").and_then(serde_json::Value::as_u64) {
        Some(1) => return Ok(None),
        Some(0) => {}
        other => anyhow::bail!("E_FORMAT_VERSION: cannot migrate from format {other:?}"),
    }
    let re = regex::Regex::new(r#""mosio"(\s*):(\s*)0\b"#).expect("static regex");
    let after = re.replacen(text, 1, "\"mosio\"$1:${2}1").into_owned();
    let mut expect = before;
    expect["mosio"] = serde_json::json!(1);
    let parsed: serde_json::Value = serde_json::from_str(&after).context("E_MIGRATE: the migrated manifest does not parse")?;
    anyhow::ensure!(parsed == expect, "E_MIGRATE: could not change only the version; edit \"mosio\": 0 to 1 by hand");
    Ok(Some(after))
}

/// Format major versions this engine reads. The reader of the previous major stays for one major.
pub const FORMAT_VERSIONS: &[u32] = &[0, 1];
/// The engine major and the cache key schema, for `requires` constraints (`"engine>=1"`, `"key_schema>=1"`).
pub const ENGINE_MAJOR: u32 = 1;
pub const KEY_SCHEMA_VERSION: u32 = 1;
/// A release version (`1.0.1`, `v1.2`, `1.0.0-next.1`) as (major, minor, patch); a pre-release counts as its release.
pub fn release_version(s: &str) -> Option<(u64, u64, u64)> {
    let s = s.trim().trim_start_matches('v');
    let core = s.split(['-', '+']).next()?;
    let mut n = core.split('.').map(|p| p.parse::<u64>().ok());
    let v = (n.next()??, n.next().unwrap_or(Some(0))?, n.next().unwrap_or(Some(0))?);
    n.next().is_none().then_some(v)
}

/// `requires: ["mosio>=1.0.1"]` names the oldest mosio CLI that reads the project. It is checked as the manifest is
/// read, before any field, so an older CLI says E_MOSIO_TOO_OLD instead of "unknown field" on a field it predates.
/// A malformed constraint is left to `check` (E_REQUIRES_UNKNOWN).
pub fn require_mosio(manifest: &serde_json::Value, have: &str) -> anyhow::Result<()> {
    let Some(reqs) = manifest.get("requires").and_then(|r| r.as_array()) else { return Ok(()) };
    for r in reqs.iter().filter_map(|r| r.as_str()) {
        let Some((name, want)) = r.split_once(">=") else { continue };
        if name.trim() != "mosio" {
            continue;
        }
        if let (Some(w), Some(h)) = (release_version(want), release_version(have))
            && h < w
        {
            anyhow::bail!(
                "E_MOSIO_TOO_OLD: this project needs mosio >= {}; this is mosio {} (upgrade: npm i -g @usemosio/cli, or use a newer image)",
                want.trim(),
                crate::cli::version_long()
            );
        }
    }
    Ok(())
}

/// The `videos` feature level, for `requires: ["videos>=1"]`.
pub const VIDEOS_VERSION: u32 = 1;
/// The id of the video of a project that declares no `videos` block (and the default id of the primary video).
pub const MAIN_VIDEO: &str = "main";

/// Every top-level key of `mosio.json`. A format-1 manifest with another key still opens (with a warning), so a file
/// written by a newer minor version works in an older engine.
pub const TOP_LEVEL_FIELDS: &[&str] = &[
    "mosio",
    "name",
    "description",
    "width",
    "height",
    "fps",
    "time",
    "seed",
    "background",
    "libraries",
    "shared",
    "assets",
    "scenes",
    "transitions",
    "audio",
    "output",
    "tracks",
    "captions",
    "html_layer",
    "renderer",
    "requires",
    "renders",
    "replay",
    "params",
    "extensions",
    "videos",
];

/// Find every directory below `root` that holds a `mosio.json`. Inside a project, its `reference/` folder (where
/// `mosio registry add` copies a recipe's example to read, never to render) is not searched.
pub fn find_projects(root: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        let is_project = d.join("mosio.json").is_file();
        if is_project {
            out.push(d.clone());
        }
        for e in std::fs::read_dir(&d).with_context(|| format!("reading {}", d.display()))? {
            let e = e?;
            let name = e.file_name();
            if e.file_type()?.is_dir() && name != "assets" && !(is_project && name == "reference") {
                stack.push(e.path());
            }
        }
    }
    out.sort();
    Ok(out)
}
