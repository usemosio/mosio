//! External renderer artifacts, `mosio.render-artifact/2`.
//!
//! An external renderer (a Blender or Three.js worker) writes a directory with `artifact.json` and its frames.
//! Mosio only **reads** that directory and never trusts it:
//! - the cache identity is `content_key`, computed by Mosio from the frame bytes, geometry, format, alpha and
//!   colour. The producer's `input_key` only says whether a render is stale;
//! - every path is relative, stays inside the directory, and must be a regular file (`lstat`, `O_NOFOLLOW`; no
//!   symlinks); sizes are bounded and the PNG header must match before decoding;
//! - every frame is hashed again **when it is read** for compositing, so a file changed after the plan is
//!   `E_ARTIFACT_HASH`, never a silently mixed window;
//! - only `complete`, `final`-quality, display-referred 8-bit image sequences are composited. Everything else
//!   is a typed refusal.
//!
//! Both v1 layouts load permanently (NM `artifact.json` and the 3D renderer's `manifest.json`) through the
//! migration table, with warning `W_ARTIFACT_V1`. Writers (`seal`, `upgrade`) emit v2 only.

use crate::media::Rational;
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Read;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};

pub const SCHEMA: &str = "mosio.render-artifact/2";
pub const SCHEMA_V1: &str = "mosio.render-artifact/1";

/// Normative limits: pixels per frame, frames, bytes per file, bytes in total.
pub const MAX_PIXELS: u64 = 1 << 26;
pub const MAX_FRAMES: u64 = 1_000_000;
/// Manifest size limit.
pub const MAX_MANIFEST_BYTES: u64 = 16 << 20;
/// |pts| bound: pts differences stay below 2^31, and with timebase parts <= 2^31 (`Rational::try_new`) every
/// pts·timebase product stays inside i64. 2^30 ticks are 3.3 h at 1/90000 and 12 h at 1001/24000.
pub const MAX_PTS: i64 = 1 << 30;
pub const MAX_FILE_BYTES: u64 = 256 << 20;
pub const MAX_TOTAL_BYTES: u64 = 64 << 30;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Producer {
    /// renderer family: blender | threejs | mosio-fixture | …
    pub kind: String,
    pub version: String,
    /// negotiation id, e.g. render.3d.eevee
    pub capability: String,
    /// settings and provenance (engine, samples, device, gpu_backend, driver_blake3, sandbox, host, job_key, …);
    /// feeds `input_key`, never `content_key`
    #[serde(default)]
    pub config: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FrameRange {
    pub start: u64,
    pub count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ColorDesc {
    pub primaries: String,
    /// srgb | bt709 | linear
    pub transfer: String,
    /// rgb
    pub matrix: String,
    /// full | limited
    pub range: String,
    /// display | scene_linear
    pub encoding: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_transform: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Sidecar {
    pub path: String,
    pub blake3: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FrameFile {
    pub index: u64,
    /// presentation time in `timebase` units
    pub pts: i64,
    pub path: String,
    pub blake3: String,
    pub bytes: u64,
    /// optional per-frame metadata sidecar (camera, object boxes, timing): hash-verified, not in content_key
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Sidecar>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MediaOutput {
    pub path: String,
    pub blake3: String,
    pub bytes: u64,
    pub container: String,
    pub codec: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Output {
    /// image_sequence | media
    pub kind: String,
    #[serde(default)]
    pub files: Vec<FrameFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<MediaOutput>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub path: String,
    pub blake3: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Progress {
    pub frames_done: u64,
    pub frames_total: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RenderError {
    pub code: String,
    pub message: String,
    #[serde(default)]
    pub frame: Option<u64>,
    #[serde(default)]
    pub retryable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Status {
    /// complete | partial | failed | cancelled
    pub state: String,
    pub progress: Progress,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<RenderError>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    pub schema: String,
    pub artifact_id: String,
    #[serde(default)]
    pub revision_id: Option<String>,
    pub producer: Producer,
    /// final | proxy (proxies are never exported)
    pub quality: String,
    /// unit of `files[].pts`
    pub timebase: Rational,
    /// nominal frame rate (may be NTSC)
    pub rate: Rational,
    pub frames: FrameRange,
    pub width: u32,
    pub height: u32,
    /// rgba8 | rgb8 | rgba16 | rgba_f16
    pub pixel_format: String,
    /// opaque | straight | premultiplied
    pub alpha: String,
    pub color: ColorDesc,
    pub output: Output,
    #[serde(default)]
    pub inputs: Vec<Input>,
    /// producer-computed: "are the inputs unchanged?" (staleness), never a cache identity
    pub input_key: String,
    /// Mosio-computed (seal/validate): the only cache identity
    pub content_key: String,
    pub status: Status,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<Value>,
    /// ignored, never keyed
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Value>,
    /// ignored, never keyed
    #[serde(default)]
    pub diagnostics: BTreeMap<String, Value>,
}

fn h(v: &Value) -> String {
    blake3::hash(serde_json::to_string(v).unwrap().as_bytes()).to_hex().to_string()
}

impl Artifact {
    /// The cache identity: ordered frame `(index, pts, blake3)`, timebase, geometry, pixel format, alpha, colour.
    /// Nothing about who rendered it, when, or from what (identical pixels are the same layer).
    pub fn compute_content_key(&self) -> String {
        let frames: Vec<Value> = self.output.files.iter().map(|f| json!([f.index, f.pts, f.blake3])).collect();
        let media = self.output.media.as_ref().map(|m| m.blake3.clone());
        h(&json!({
            "schema": SCHEMA, "frames": frames, "media": media, "timebase": self.timebase, "width": self.width, "height": self.height,
            "pixel_format": self.pixel_format, "alpha": self.alpha,
            "color": [self.color.primaries, self.color.transfer, self.color.matrix, self.color.range, self.color.encoding, self.color.view_transform],
        }))
    }

    /// Fallback `input_key` for producers that do not compute one: producer, inputs, geometry, format, colour.
    pub fn compute_input_key(&self) -> String {
        h(&json!({ "producer": self.producer, "inputs": self.inputs, "frames": self.frames, "rate": self.rate, "timebase": self.timebase,
            "width": self.width, "height": self.height, "pixel_format": self.pixel_format, "alpha": self.alpha, "color": self.color }))
    }

    /// Media time of file `i`.
    pub fn time_of(&self, i: usize) -> Rational {
        let p0 = self.output.files.first().map_or(0, |f| f.pts);
        Rational::int(self.output.files[i].pts - p0).mul(self.timebase)
    }

    /// The file shown at media time `t` (relative to the first frame): the last one whose pts·timebase <= t.
    pub fn frame_at(&self, t: Rational) -> u64 {
        let n = self.output.files.len();
        if n == 0 {
            return 0;
        }
        let (mut lo, mut hi) = (0usize, n - 1);
        if !t.cmp_ge(self.time_of(0)) {
            return 0;
        }
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if t.cmp_ge(self.time_of(mid)) {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        lo as u64
    }
}

// ---------------------------------------------------------------- v1 migration

fn v1_nm(v: &Value) -> Result<Artifact> {
    let r = &v["renderer"];
    let rate = Rational::from_json(&v["rate"]).context("E_ARTIFACT_SCHEMA: v1 rate")?;
    ensure!(rate.num > 0, "E_ARTIFACT_RATE: v1 rate {rate}");
    let start = v["frames"]["start"].as_u64().unwrap_or(0);
    let space = v["color"]["space"].as_str().unwrap_or("srgb");
    let files = v["output"]["files"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|f| {
                    let index = f["index"].as_u64().unwrap_or(0);
                    FrameFile {
                        index,
                        pts: (index - start.min(index)) as i64,
                        path: f["path"].as_str().unwrap_or("").into(),
                        blake3: f["blake3"].as_str().unwrap_or("").into(),
                        bytes: 0,
                        meta: None,
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let media = v["output"]["path"].as_str().map(|p| MediaOutput {
        path: p.into(),
        blake3: v["output"]["blake3"].as_str().unwrap_or("").into(),
        bytes: 0,
        container: String::new(),
        codec: String::new(),
    });
    let mut a = Artifact {
        schema: SCHEMA.into(),
        artifact_id: v["scene_id"].as_str().unwrap_or("").into(),
        revision_id: v["revision_id"].as_str().map(String::from),
        producer: Producer {
            kind: r["id"].as_str().unwrap_or("").into(),
            version: r["version"].as_str().unwrap_or("").into(),
            capability: r["capability"].as_str().unwrap_or("").into(),
            config: r["config"].as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default(),
        },
        quality: "final".into(),
        timebase: Rational::new(rate.den as i128, rate.num as i128),
        rate,
        frames: FrameRange { start, count: v["frames"]["count"].as_u64().unwrap_or(0) },
        width: v["width"].as_u64().unwrap_or(0) as u32,
        height: v["height"].as_u64().unwrap_or(0) as u32,
        pixel_format: v["pixel_format"].as_str().unwrap_or("").into(),
        alpha: v["alpha_mode"].as_str().unwrap_or("").into(),
        color: ColorDesc {
            primaries: v["color"]["primaries"].as_str().unwrap_or("bt709").into(),
            transfer: v["color"]["transfer"].as_str().unwrap_or("srgb").into(),
            matrix: "rgb".into(),
            range: v["color"]["range"].as_str().unwrap_or("full").into(),
            encoding: if matches!(space, "srgb" | "bt709") { "display".into() } else { "scene_linear".into() },
            view_transform: None,
            display: None,
        },
        output: Output { kind: v["output"]["kind"].as_str().unwrap_or("").into(), files, media },
        inputs: v["dependencies"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|d| Input {
                        path: d["path"].as_str().unwrap_or("").into(),
                        blake3: d["blake3"].as_str().unwrap_or("").into(),
                        role: None,
                    })
                    .collect()
            })
            .unwrap_or_default(),
        input_key: v["cache_key"].as_str().unwrap_or("").into(),
        content_key: String::new(),
        status: serde_json::from_value(v["status"].clone()).context("E_ARTIFACT_SCHEMA: v1 status")?,
        provenance: None,
        extensions: None,
        diagnostics: v["diagnostics"].as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default(),
    };
    a.content_key = a.compute_content_key();
    Ok(a)
}

fn v1_3d(v: &Value) -> Result<Artifact> {
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let r = &v["renderer"];
    let timebase = match v["timebase"].as_array() {
        Some(tb) if tb.len() == 2 => Rational::try_new(
            tb[0].as_i64().context("E_ARTIFACT_RATE: timebase[0] must be an integer")? as i128,
            tb[1].as_i64().context("E_ARTIFACT_RATE: timebase[1] must be an integer")? as i128,
        )
        .context("E_ARTIFACT_RATE: producer manifest timebase")?,
        _ => Rational::try_new(1, v["fps"].as_u64().unwrap_or(0).clamp(1, crate::media::MAX_PART as u64) as i128)?,
    };
    ensure!(timebase.num > 0, "E_ARTIFACT_RATE: producer manifest has no timebase/fps");
    let count = v["frame_count"].as_u64().unwrap_or(0);
    let files: Vec<FrameFile> = v["frames"]
        .as_array()
        .context("E_ARTIFACT_SCHEMA: producer manifest has no frames[]")?
        .iter()
        .map(|f| FrameFile {
            index: f["index"].as_u64().unwrap_or(0),
            pts: f["pts"].as_array().and_then(|p| p.first()).and_then(Value::as_i64).unwrap_or_else(|| f["index"].as_i64().unwrap_or(0)),
            path: f["file"].as_str().unwrap_or("").into(),
            blake3: f["blake3"].as_str().unwrap_or("").into(),
            bytes: f["bytes"].as_u64().unwrap_or(0),
            meta: None,
        })
        .collect();
    let mut config = BTreeMap::new();
    for k in ["engine", "device", "gpu_backend", "samples", "driver_blake3", "sandbox"] {
        if !r[k].is_null() {
            config.insert(k.to_string(), r[k].clone());
        }
    }
    let transfer = v["color"]["transfer"].as_str().unwrap_or("srgb").to_string();
    let complete = v["complete"].as_bool().unwrap_or(false) && files.len() as u64 == count;
    let mut a = Artifact {
        schema: SCHEMA.into(),
        artifact_id: s("id"),
        revision_id: v["revision"].as_str().map(String::from),
        producer: Producer {
            kind: r["kind"].as_str().unwrap_or("blender").into(),
            version: r["version"].as_str().unwrap_or("").into(),
            capability: format!("render.3d.{}", r["engine"].as_str().unwrap_or("unknown").to_lowercase()),
            config,
        },
        quality: if s("quality").is_empty() { "final".into() } else { s("quality") },
        timebase,
        rate: Rational::new(timebase.den as i128, timebase.num as i128),
        frames: FrameRange { start: 0, count },
        width: v["width"].as_u64().unwrap_or(0) as u32,
        height: v["height"].as_u64().unwrap_or(0) as u32,
        pixel_format: s("pixel_format").replace("rgba-half-float", "rgba_f16"),
        alpha: s("alpha"),
        color: ColorDesc {
            primaries: v["color"]["primaries"].as_str().unwrap_or("bt709").into(),
            matrix: "rgb".into(),
            range: "full".into(),
            encoding: if transfer == "linear" { "scene_linear".into() } else { "display".into() },
            view_transform: v["color"]["view_transform"].as_str().map(String::from),
            display: v["color"]["display"].as_str().map(String::from),
            transfer,
        },
        output: Output { kind: "image_sequence".into(), files, media: None },
        inputs: v["inputs"]
            .as_object()
            .map(|m| m.iter().map(|(p, h)| Input { path: p.clone(), blake3: h.as_str().unwrap_or("").into(), role: None }).collect())
            .unwrap_or_default(),
        input_key: s("key"),
        content_key: String::new(),
        status: Status {
            state: if complete { "complete".into() } else { "partial".into() },
            progress: Progress { frames_done: v["frames"].as_array().map_or(0, |a| a.len() as u64), frames_total: count },
            error: None,
        },
        provenance: Some(json!({ "settings": v["settings"], "files": v["files"] })),
        extensions: None,
        diagnostics: BTreeMap::new(),
    };
    a.content_key = a.compute_content_key();
    Ok(a)
}

/// Which layout a manifest is: `v2`, `v1-nm` or `v1-3d`.
pub fn layout(v: &Value) -> Result<&'static str> {
    match v["schema"].as_str() {
        Some(SCHEMA) => Ok("v2"),
        Some(SCHEMA_V1) if v.get("output").is_some() => Ok("v1-nm"),
        Some(SCHEMA_V1) if v.get("key").is_some() && v.get("complete").is_some() => Ok("v1-3d"),
        Some(s) => bail!("E_ARTIFACT_SCHEMA: unknown artifact schema '{s}'"),
        None => bail!("E_ARTIFACT_SCHEMA: manifest has no schema"),
    }
}

/// Load any supported layout as v2. The second value lists migration warnings (`W_ARTIFACT_V1`).
pub fn load(path: &Path) -> Result<(Artifact, Vec<Value>)> {
    let bytes = read_nofollow(path, MAX_MANIFEST_BYTES).with_context(|| format!("E_ARTIFACT_MISSING: {}", path.display()))?;
    let v: Value = serde_json::from_slice(&bytes).with_context(|| format!("E_ARTIFACT_SCHEMA: {}", path.display()))?;
    let lay = layout(&v)?;
    let warn = |l: &str| {
        vec![
            json!({ "code": "W_ARTIFACT_V1", "message": format!("{l} layout of mosio.render-artifact/1; upgrade with `mosio media artifact --upgrade`") }),
        ]
    };
    Ok(match lay {
        "v2" => (serde_json::from_value(v).with_context(|| format!("E_ARTIFACT_SCHEMA: {}", path.display()))?, vec![]),
        "v1-nm" => (v1_nm(&v)?, warn("NM artifact.json")),
        _ => (v1_3d(&v)?, warn("3D manifest.json")),
    })
}

// ---------------------------------------------------------------- safe reads

/// Read an opened file after checking what it is: the *opened* descriptor must be a regular file with one
/// link (a FIFO swapped in after a path check cannot block us: the open used `O_NONBLOCK`; a hard link to a file
/// elsewhere is refused), at most `max` bytes.
fn read_checked(f: std::fs::File, what: &str, max: u64) -> Result<Vec<u8>> {
    let m = f.metadata()?;
    ensure!(m.file_type().is_file(), "E_ARTIFACT_PATH: {what} is not a regular file");
    #[cfg(unix)]
    let links = std::os::unix::fs::MetadataExt::nlink(&m);
    #[cfg(windows)]
    let links = crate::safefs::link_count(&f)? as u64;
    ensure!(links == 1, "E_ARTIFACT_PATH: {what} has {links} hard links (refused)");
    ensure!(m.len() <= max, "E_ARTIFACT_LIMIT: {what} is {} bytes (limit {max})", m.len());
    let mut b = Vec::with_capacity(m.len() as usize);
    let mut f = f;
    std::io::Read::by_ref(&mut f).take(max + 1).read_to_end(&mut b)?;
    ensure!(b.len() as u64 <= max, "E_ARTIFACT_LIMIT: {what} grew past {max} bytes while reading");
    Ok(b)
}

#[cfg(unix)]
const RD: i32 = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;

/// Read a regular file without following a symlink (O_NOFOLLOW, O_NONBLOCK, fstat after open).
pub fn read_nofollow(path: &Path, max: u64) -> Result<Vec<u8>> {
    #[cfg(windows)]
    let f = crate::platform::windows::open_nofollow_read(path)
        .map_err(|e| anyhow!("E_ARTIFACT_PATH: {}: {e} (symlinks are refused)", path.display()))?;
    #[cfg(unix)]
    let f = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|e| anyhow!("E_ARTIFACT_PATH: {}: {e} (symlinks are refused)", path.display()))?;
    read_checked(f, &path.display().to_string(), max)
}

/// Read `rel` beneath the artifact directory with no symlink anywhere: the directory is opened
/// `O_DIRECTORY|O_NOFOLLOW`, then every component is opened relative to its parent's descriptor with `O_NOFOLLOW`
/// (directories) and `O_NOFOLLOW|O_NONBLOCK` (the file). Equivalent to `openat2(RESOLVE_BENEATH|RESOLVE_NO_SYMLINKS)`
/// for the normal components `safe_join` allows, with no check-then-use window.
#[cfg(windows)]
pub fn read_beneath(dir: &Path, rel: &str, max: u64) -> Result<Vec<u8>> {
    let p = Path::new(rel);
    ensure!(
        !rel.is_empty() && !p.is_absolute() && p.components().all(|c| matches!(c, Component::Normal(_))),
        "E_PATH: '{rel}' must be a relative path inside the artifact directory"
    );
    let f =
        crate::safefs::Root::open_nofollow(dir)?.open_file(p).map_err(|e| anyhow!("E_ARTIFACT_PATH: {}/{rel}: {e:#}", dir.display()))?;
    read_checked(f, &format!("{}/{rel}", dir.display()), max)
}

#[cfg(unix)]
pub fn read_beneath(dir: &Path, rel: &str, max: u64) -> Result<Vec<u8>> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    let p = Path::new(rel);
    ensure!(
        !rel.is_empty() && !p.is_absolute() && p.components().all(|c| matches!(c, Component::Normal(_))),
        "E_PATH: '{rel}' must be a relative path inside the artifact directory"
    );
    let open_at = |at: Option<i32>, name: &[u8], flags: i32| -> Result<OwnedFd> {
        let c = std::ffi::CString::new(name).map_err(|_| anyhow!("E_PATH: NUL in '{rel}'"))?;
        // SAFETY: NUL-terminated name and (when given) a valid directory descriptor; the result is checked.
        let fd = unsafe {
            match at {
                Some(d) => libc::openat(d, c.as_ptr(), flags),
                None => libc::open(c.as_ptr(), flags),
            }
        };
        ensure!(fd >= 0, "E_ARTIFACT_PATH: {}/{rel}: {} (symlinks are refused)", dir.display(), std::io::Error::last_os_error());
        // SAFETY: `fd` is a fresh descriptor nothing else owns.
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    };
    let dflags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    let mut cur = open_at(None, dir.as_os_str().as_bytes(), dflags)?;
    let parts: Vec<_> = p.components().collect();
    for (i, c) in parts.iter().enumerate() {
        let name = c.as_os_str().as_bytes();
        let last = i + 1 == parts.len();
        let next = open_at(Some(cur.as_raw_fd()), name, if last { RD } else { dflags })?;
        if last {
            return read_checked(std::fs::File::from(next), &format!("{}/{rel}", dir.display()), max);
        }
        cur = next;
    }
    bail!("E_PATH: '{rel}' is empty")
}

/// Resolve a manifest-relative path: relative, normal components only, inside the directory.
pub fn safe_join(dir: &Path, rel: &str) -> Result<PathBuf> {
    let p = Path::new(rel);
    ensure!(
        !rel.is_empty() && !p.is_absolute() && p.components().all(|c| matches!(c, Component::Normal(_))),
        "E_PATH: '{rel}' must be a relative path inside the artifact directory"
    );
    let full = dir.join(p);
    // intermediate symlinked directories would escape: the canonical parent must stay under the canonical dir
    if let (Ok(cd), Some(parent)) = (dir.canonicalize(), full.parent()) {
        let cp = parent.canonicalize().with_context(|| format!("E_ARTIFACT_MISSING: {rel}"))?;
        ensure!(cp.starts_with(&cd), "E_PATH: '{rel}' resolves outside the artifact directory");
    }
    Ok(full)
}

fn png_size(b: &[u8]) -> Result<(u32, u32)> {
    ensure!(b.len() >= 24 && &b[..8] == b"\x89PNG\r\n\x1a\n" && &b[12..16] == b"IHDR", "E_ARTIFACT_FORMAT: not a PNG");
    Ok((u32::from_be_bytes(b[16..20].try_into()?), u32::from_be_bytes(b[20..24].try_into()?)))
}

/// Read frame `i` for compositing: bytes hashed on read and compared with the manifest, header checked before
/// decoding, RGB expanded to opaque RGBA.
pub fn read_frame(dir: &Path, a: &Artifact, i: u64) -> Result<Vec<u8>> {
    let f = a.output.files.get(i as usize).context("E_ARTIFACT_FRAMES: index out of range")?;
    let bytes = read_beneath(dir, &f.path, MAX_FILE_BYTES)?;
    let digest = blake3::hash(&bytes).to_hex().to_string();
    ensure!(digest == f.blake3, "E_ARTIFACT_HASH: {} changed since the artifact was validated", f.path);
    ensure!(png_size(&bytes)? == (a.width, a.height), "E_ARTIFACT_SIZE: {} does not match {}x{}", f.path, a.width, a.height);
    let (rgba, w, h) = crate::render::decode_image(&bytes)?;
    ensure!((w, h) == (a.width, a.height), "E_ARTIFACT_SIZE: {} is {w}x{h}", f.path);
    Ok(rgba)
}

// ---------------------------------------------------------------- validation

#[derive(Debug, Serialize)]
pub struct Validation {
    pub ok: bool,
    pub schema: String,
    pub layout: String,
    pub artifact: PathBuf,
    pub frames: u64,
    pub content_key: String,
    pub input_key: String,
    /// composite-ready: complete, final, display-referred 8-bit image sequence
    pub composable: bool,
    pub warnings: Vec<Value>,
    pub errors: Vec<Value>,
}

/// Integrity (`errors`, any of which makes the artifact unusable) and compositing refusals (also errors with their
/// own codes). `deep` hashes every file and checks every PNG header.
pub fn validate(path: &Path, deep: bool) -> Result<(Artifact, Validation)> {
    let raw: Value = serde_json::from_slice(
        &read_nofollow(path, MAX_MANIFEST_BYTES).with_context(|| format!("E_ARTIFACT_MISSING: {}", path.display()))?,
    )
    .with_context(|| format!("E_ARTIFACT_SCHEMA: {}", path.display()))?;
    let lay = layout(&raw)?;
    let (a, warnings) = load(path)?;
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut errors = Vec::new();
    let mut e = |code: &str, msg: String| errors.push(json!({ "code": code, "message": msg }));
    // enums
    for (what, val, allowed) in [
        ("quality", a.quality.as_str(), &["final", "proxy"][..]),
        ("pixel_format", a.pixel_format.as_str(), &["rgba8", "rgb8", "rgba16", "rgba_f16"][..]),
        ("alpha", a.alpha.as_str(), &["opaque", "straight", "premultiplied"][..]),
        ("color.encoding", a.color.encoding.as_str(), &["display", "scene_linear"][..]),
        ("color.transfer", a.color.transfer.as_str(), &["srgb", "bt709", "iec61966-2-1", "linear"][..]),
        ("color.range", a.color.range.as_str(), &["full", "limited"][..]),
        ("status.state", a.status.state.as_str(), &["complete", "partial", "failed", "cancelled"][..]),
        ("output.kind", a.output.kind.as_str(), &["image_sequence", "media"][..]),
    ] {
        if !allowed.contains(&val) {
            e("E_ARTIFACT_SCHEMA", format!("{what} '{val}' is not one of {allowed:?}"));
        }
    }
    if a.timebase.num <= 0 || a.rate.num <= 0 {
        e("E_ARTIFACT_RATE", format!("timebase {} / rate {} must be positive", a.timebase, a.rate));
    }
    // limits
    if a.width == 0 || a.height == 0 || a.width as u64 * a.height as u64 > MAX_PIXELS {
        e("E_ARTIFACT_LIMIT", format!("{}x{} pixels (limit {MAX_PIXELS} per frame)", a.width, a.height));
    }
    if a.frames.count > MAX_FRAMES {
        e("E_ARTIFACT_LIMIT", format!("{} frames (limit {MAX_FRAMES})", a.frames.count));
    }
    // status (partial is a valid on-disk state, never exported)
    match a.status.state.as_str() {
        "complete" => {}
        "partial" | "cancelled" => e(
            "E_ARTIFACT_INCOMPLETE",
            format!(
                "renderer reported '{}' at {}/{} frames",
                a.status.state, a.status.progress.frames_done, a.status.progress.frames_total
            ),
        ),
        _ => e(
            "E_ARTIFACT_FAILED",
            a.status.error.as_ref().map(|x| format!("{}: {}", x.code, x.message)).unwrap_or_else(|| "renderer failed".into()),
        ),
    }
    // files: contiguous from frames.start; every listed file present, regular, hashed
    let files = &a.output.files;
    let expected = if a.status.state == "complete" { a.frames.count } else { a.status.progress.frames_done.min(a.frames.count) };
    if a.output.kind == "image_sequence" && files.len() as u64 != expected {
        e("E_ARTIFACT_FRAMES", format!("{} files listed, {expected} expected for state '{}'", files.len(), a.status.state));
    }
    let mut total = 0u64;
    for (k, f) in files.iter().enumerate() {
        if f.index != a.frames.start + k as u64 {
            e("E_ARTIFACT_FRAMES", format!("frame {} listed at position {k} (gap or reorder)", f.index));
            break;
        }
        if f.pts.abs() > MAX_PTS {
            e("E_ARTIFACT_LIMIT", format!("frame {} pts {} is outside ±{MAX_PTS}", f.index, f.pts));
            break;
        }
        if k > 0 && f.pts <= files[k - 1].pts {
            e("E_ARTIFACT_FRAMES", format!("frame {} pts {} does not increase", f.index, f.pts));
            break;
        }
        let p = match safe_join(dir, &f.path) {
            Ok(p) => p,
            Err(err) => {
                e("E_PATH", format!("{err}"));
                continue;
            }
        };
        match std::fs::symlink_metadata(&p) {
            Err(_) => e("E_ARTIFACT_MISSING", format!("frame file {} missing", f.path)),
            Ok(m) if !m.file_type().is_file() => e("E_ARTIFACT_PATH", format!("{} is not a regular file (symlinks are refused)", f.path)),
            Ok(m) if m.len() > MAX_FILE_BYTES => e("E_ARTIFACT_LIMIT", format!("{} is {} bytes (limit {MAX_FILE_BYTES})", f.path, m.len())),
            Ok(m) => {
                total += m.len();
                if deep {
                    match read_beneath(dir, &f.path, MAX_FILE_BYTES) {
                        Ok(b) => {
                            if blake3::hash(&b).to_hex().as_str() != f.blake3 {
                                e("E_ARTIFACT_HASH", format!("frame file {} does not match its hash", f.path));
                            } else if f.bytes != 0 && f.bytes != b.len() as u64 {
                                e("E_ARTIFACT_HASH", format!("frame file {} is {} bytes, manifest says {}", f.path, b.len(), f.bytes));
                            } else {
                                match png_size(&b) {
                                    Ok(wh) if wh != (a.width, a.height) => e(
                                        "E_ARTIFACT_SIZE",
                                        format!("{} is {}x{}, manifest says {}x{}", f.path, wh.0, wh.1, a.width, a.height),
                                    ),
                                    Err(err) => e("E_ARTIFACT_FORMAT", format!("{}: {err}", f.path)),
                                    _ => {}
                                }
                            }
                        }
                        Err(err) => e("E_ARTIFACT_PATH", format!("{err}")),
                    }
                }
            }
        }
        if let Some(m) = &f.meta {
            match read_beneath(dir, &m.path, 16 << 20) {
                Ok(b) if deep && blake3::hash(&b).to_hex().as_str() != m.blake3 => {
                    e("E_ARTIFACT_HASH", format!("metadata {} does not match its hash", m.path))
                }
                Err(err) => e("E_ARTIFACT_MISSING", format!("metadata {}: {err}", m.path)),
                _ => {}
            }
        }
    }
    if total > MAX_TOTAL_BYTES {
        e("E_ARTIFACT_LIMIT", format!("{total} bytes in total (limit {MAX_TOTAL_BYTES})"));
    }
    // keys: content_key is always recomputed; a v2 manifest that states a different one is inconsistent
    let ck = a.compute_content_key();
    if lay == "v2" && a.content_key != ck {
        e("E_ARTIFACT_CONTENT_KEY", format!("content_key {} does not match the frames ({ck}); run --seal", a.content_key));
    }
    // compositing refusals
    if a.quality == "proxy" {
        e("E_ARTIFACT_PROXY", "proxy-quality renders are never exported".into());
    }
    if a.output.kind == "media" {
        e("E_ARTIFACT_MEDIA_UNSUPPORTED", "media outputs are validated but cannot be composited yet; deliver an image sequence".into());
    }
    if a.color.encoding == "scene_linear"
        || a.color.transfer == "linear"
        || matches!(a.pixel_format.as_str(), "rgba16" | "rgba_f16")
        || a.color.primaries != "bt709"
    {
        e(
            "E_COLOR_UNSUPPORTED",
            format!(
                "{} {} {} {}: the compositor takes display-referred 8-bit sRGB/BT.709 only",
                a.pixel_format, a.color.encoding, a.color.transfer, a.color.primaries
            ),
        );
    }
    if a.pixel_format == "rgb8" && a.alpha != "opaque" {
        e("E_ARTIFACT_ALPHA", "rgb8 frames must declare alpha 'opaque'".into());
    }
    let composable = errors.is_empty();
    let v = Validation {
        ok: errors.is_empty(),
        schema: SCHEMA.into(),
        layout: lay.into(),
        artifact: path.to_path_buf(),
        frames: a.frames.count,
        content_key: ck,
        input_key: a.input_key.clone(),
        composable,
        warnings,
        errors,
    };
    Ok((a, v))
}

/// Publish `a` as `dir/artifact.json` atomically (see `write_in_dir`).
fn publish(dir: &Path, a: &Artifact) -> Result<PathBuf> {
    write_in_dir(dir, "artifact.json", (serde_json::to_string_pretty(a)? + "\n").as_bytes())?;
    Ok(dir.join("artifact.json"))
}

#[cfg(unix)]
fn cstr(s: &str) -> Result<std::ffi::CString> {
    std::ffi::CString::new(s).map_err(|_| anyhow!("E_PATH: NUL in a file name"))
}

/// Write `name` inside `dir` without ever following a symlink. The artifact directory
/// may be writable by an untrusted renderer, which can plant links:
/// - the directory is opened with `O_DIRECTORY|O_NOFOLLOW` and every step is relative to that descriptor;
/// - an existing `name` that is not a regular file (symlink, FIFO, directory, device) is refused;
/// - the temp file gets a random name (`<name>.tmp-<hex>`) and is created with `O_CREAT|O_EXCL|O_NOFOLLOW`, so a
///   pre-planted name fails instead of being followed;
/// - `renameat` replaces the directory entry itself (a link swapped in after the check is replaced, not followed);
///   file and directory are fsynced.
#[cfg(windows)]
pub fn write_in_dir(dir: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    ensure!(!name.contains(['/', '\\']) && !name.is_empty() && name != "." && name != "..", "E_PATH: bad file name '{name}'");
    crate::safefs::Root::open_nofollow(dir)?
        .write_atomic(Path::new(name), bytes, false)
        .map_err(|e| anyhow!("E_ARTIFACT_PATH: publishing {}/{name}: {e:#}", dir.display()))
}

#[cfg(unix)]
pub fn write_in_dir(dir: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    ensure!(!name.contains('/') && !name.is_empty() && name != "." && name != "..", "E_PATH: bad file name '{name}'");
    let d = std::ffi::CString::new(dir.as_os_str().as_bytes()).map_err(|_| anyhow!("E_PATH: NUL in {}", dir.display()))?;
    // SAFETY: NUL-terminated path; the result is checked.
    let dfd = unsafe { libc::open(d.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
    ensure!(dfd >= 0, "E_ARTIFACT_PATH: {} is not a directory (symlinks are refused): {}", dir.display(), std::io::Error::last_os_error());
    // SAFETY: `dfd` is a fresh, valid descriptor that nothing else owns.
    let dfd = unsafe { OwnedFd::from_raw_fd(dfd) };
    let target = cstr(name)?;
    // SAFETY: `stat` is plain old data; all-zero is a valid value.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: valid descriptor, NUL-terminated name, a writable `stat`.
    if unsafe { libc::fstatat(dfd.as_raw_fd(), target.as_ptr(), &mut st, libc::AT_SYMLINK_NOFOLLOW) } == 0 {
        ensure!(
            st.st_mode & libc::S_IFMT == libc::S_IFREG,
            "E_ARTIFACT_PATH: {}/{name} exists and is not a regular file (symlinks are refused)",
            dir.display()
        );
    }
    let mut rnd = [0u8; 8];
    crate::platform::fill_random(&mut rnd).context("E_INTERNAL: no random bytes")?;
    let tmp_name = format!("{name}.tmp-{}", rnd.iter().map(|b| format!("{b:02x}")).collect::<String>());
    let tmp = cstr(&tmp_name)?;
    // SAFETY: valid descriptor and NUL-terminated name; the result is checked.
    let fd = unsafe {
        libc::openat(
            dfd.as_raw_fd(),
            tmp.as_ptr(),
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            0o644,
        )
    };
    ensure!(fd >= 0, "E_ARTIFACT_PATH: cannot create {}/{tmp_name}: {}", dir.display(), std::io::Error::last_os_error());
    // SAFETY: `fd` is a fresh, valid descriptor that nothing else owns.
    let mut f = unsafe { std::fs::File::from_raw_fd(fd) };
    let res = (|| -> Result<()> {
        f.write_all(bytes)?;
        f.sync_all()?;
        ensure!(
            // SAFETY: valid descriptors and NUL-terminated names.
            unsafe { libc::renameat(dfd.as_raw_fd(), tmp.as_ptr(), dfd.as_raw_fd(), target.as_ptr()) } == 0,
            "E_ARTIFACT_PATH: publishing {}/{name}: {}",
            dir.display(),
            std::io::Error::last_os_error()
        );
        // SAFETY: valid descriptor.
        ensure!(unsafe { libc::fsync(dfd.as_raw_fd()) } == 0, "fsync {}: {}", dir.display(), std::io::Error::last_os_error());
        Ok(())
    })();
    if res.is_err() {
        // SAFETY: valid descriptor and NUL-terminated name; failure is ignored (best-effort cleanup).
        unsafe { libc::unlinkat(dfd.as_raw_fd(), tmp.as_ptr(), 0) };
    }
    res
}

/// Producer's last step: hash every frame (O_NOFOLLOW), fill sizes, metadata hashes, `content_key` (and
/// `input_key` when the producer left it empty), write v2 `artifact.json` atomically, then validate.
/// Accepts v1 layouts too (it upgrades while sealing).
pub fn seal(path: &Path) -> Result<Validation> {
    let (mut a, _) = load(path)?;
    let dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
    for f in &mut a.output.files {
        let b = read_beneath(&dir, &f.path, MAX_FILE_BYTES)?;
        f.blake3 = blake3::hash(&b).to_hex().to_string();
        f.bytes = b.len() as u64;
        if let Some(m) = &mut f.meta {
            m.blake3 = blake3::hash(&read_beneath(&dir, &m.path, 16 << 20)?).to_hex().to_string();
        }
    }
    if let Some(m) = &mut a.output.media {
        let b = read_beneath(&dir, &m.path, MAX_TOTAL_BYTES)?;
        m.blake3 = blake3::hash(&b).to_hex().to_string();
        m.bytes = b.len() as u64;
    }
    if a.input_key.is_empty() {
        a.input_key = a.compute_input_key();
    }
    a.content_key = a.compute_content_key();
    let dst = publish(&dir, &a)?;
    Ok(validate(&dst, true)?.1)
}

/// Rewrite a v1 manifest as v2 `artifact.json` next to it (atomically). A v1 NM `artifact.json` is kept as
/// `artifact.v1.json`; a 3D `manifest.json` stays untouched. File hashes are taken from the v1 manifest and
/// verified by the validation that follows.
pub fn upgrade(path: &Path) -> Result<Validation> {
    let (a, w) = load(path)?;
    ensure!(!w.is_empty(), "E_ARTIFACT_SCHEMA: {} is already v2", path.display());
    let dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
    if path.file_name().is_some_and(|n| n == "artifact.json") {
        // keep the v1 bytes, read and written without following links
        let v1 = read_nofollow(path, MAX_MANIFEST_BYTES)?;
        write_in_dir(&dir, "artifact.v1.json", &v1)?;
    }
    let dst = publish(&dir, &a)?;
    Ok(validate(&dst, true)?.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Artifact {
        let mut a = Artifact {
            schema: SCHEMA.into(),
            artifact_id: "logo".into(),
            revision_id: None,
            producer: Producer {
                kind: "mosio-fixture".into(),
                version: "1".into(),
                capability: "render.procedural".into(),
                config: BTreeMap::new(),
            },
            quality: "final".into(),
            timebase: Rational { num: 1, den: 24 },
            rate: Rational { num: 24, den: 1 },
            frames: FrameRange { start: 0, count: 3 },
            width: 8,
            height: 8,
            pixel_format: "rgba8".into(),
            alpha: "straight".into(),
            color: ColorDesc {
                primaries: "bt709".into(),
                transfer: "srgb".into(),
                matrix: "rgb".into(),
                range: "full".into(),
                encoding: "display".into(),
                view_transform: None,
                display: None,
            },
            output: Output {
                kind: "image_sequence".into(),
                files: (0..3)
                    .map(|i| FrameFile {
                        index: i,
                        pts: i as i64,
                        path: format!("frames/{i:05}.png"),
                        blake3: format!("{i}"),
                        bytes: 1,
                        meta: None,
                    })
                    .collect(),
                media: None,
            },
            inputs: vec![],
            input_key: "in".into(),
            content_key: String::new(),
            status: Status { state: "complete".into(), progress: Progress { frames_done: 3, frames_total: 3 }, error: None },
            provenance: None,
            extensions: None,
            diagnostics: BTreeMap::new(),
        };
        a.content_key = a.compute_content_key();
        a
    }

    #[test]
    fn content_key_follows_pixels_not_producer_or_status() {
        let mut a = sample();
        let k = a.compute_content_key();
        a.status.state = "partial".into();
        a.diagnostics.insert("host".into(), json!("x"));
        a.producer.config.insert("samples".into(), json!(64));
        a.input_key = "other".into();
        a.revision_id = Some("r".into());
        assert_eq!(a.compute_content_key(), k, "identity ignores who rendered it and why");
        a.output.files[1].blake3 = "changed".into();
        assert_ne!(a.compute_content_key(), k, "different pixels, different layer");
    }

    #[test]
    fn placement_uses_pts_and_timebase() {
        let mut a = sample();
        a.timebase = Rational::new(1001, 24000); // 23.976
        for (i, f) in a.output.files.iter_mut().enumerate() {
            f.pts = i as i64;
        }
        assert_eq!(a.frame_at(Rational::ZERO), 0);
        assert_eq!(a.frame_at(Rational::new(1001, 24000)), 1);
        assert_eq!(a.frame_at(Rational::new(2001, 24000)), 1);
        assert_eq!(a.frame_at(Rational::int(10)), 2, "holds the last frame");
    }

    #[test]
    fn both_v1_layouts_migrate() {
        let nm = json!({ "schema": SCHEMA_V1, "renderer": { "id": "mosio-fixture", "capability": "render.procedural", "version": "1", "config": {} },
            "scene_id": "s", "revision_id": null, "rate": { "num": 24, "den": 1 }, "frames": { "start": 0, "count": 1 }, "width": 8, "height": 8,
            "pixel_format": "rgba8", "alpha_mode": "straight", "color": { "space": "srgb", "primaries": "bt709", "transfer": "srgb", "range": "full" },
            "output": { "kind": "image_sequence", "files": [ { "index": 0, "path": "frames/00000.png", "blake3": "x" } ] },
            "dependencies": [], "cache_key": "ck", "status": { "state": "complete", "progress": { "frames_done": 1, "frames_total": 1 } }, "diagnostics": {} });
        assert_eq!(layout(&nm).unwrap(), "v1-nm");
        let a = v1_nm(&nm).unwrap();
        assert_eq!((a.input_key.as_str(), a.alpha.as_str(), a.timebase), ("ck", "straight", Rational::new(1, 24)));
        let d3 = json!({ "schema": SCHEMA_V1, "id": "speaker", "key": "k", "complete": true, "quality": "final",
            "renderer": { "kind": "blender", "version": "4.2.3", "engine": "BLENDER_EEVEE_NEXT", "device": "CPU" },
            "timebase": [1001, 24000], "fps": 24, "frame_count": 2, "width": 8, "height": 8, "pixel_format": "rgba8", "alpha": "straight",
            "color": { "primaries": "bt709", "transfer": "srgb", "view_transform": "Standard" },
            "frames": [ { "index": 0, "pts": [0, 24], "file": "000000.png", "blake3": "a" }, { "index": 1, "pts": [1, 24], "file": "000001.png", "blake3": "b" } ],
            "inputs": { "m.glb": "z" }, "settings": {} });
        assert_eq!(layout(&d3).unwrap(), "v1-3d");
        let b = v1_3d(&d3).unwrap();
        assert_eq!(b.timebase, Rational::new(1001, 24000), "23.976 comes through the timebase");
        assert_eq!((b.status.state.as_str(), b.output.files[1].path.as_str(), b.input_key.as_str()), ("complete", "000001.png", "k"));
        assert_eq!(b.color.view_transform.as_deref(), Some("Standard"));
        let mut p = d3;
        p["frames"].as_array_mut().unwrap().pop();
        assert_eq!(v1_3d(&p).unwrap().status.state, "partial", "missing frames are partial");
    }

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mosio-art-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[cfg(unix)] // plants a symlink or FIFO
    #[test]
    fn publishing_never_writes_through_planted_links() {
        // a renderer-writable directory with links planted at the names the host writes
        let d = tmpdir("plant");
        let victim = d.join("victim");
        std::fs::write(&victim, "SAFE").unwrap();
        let art = d.join("art");
        std::fs::create_dir(&art).unwrap();
        // the old fixed temp name, a link at the target, and at the v1 backup name
        std::os::unix::fs::symlink(&victim, art.join("artifact.json.tmp")).unwrap();
        write_in_dir(&art, "artifact.json", b"{}").unwrap();
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "SAFE", "temp is never the planted name");
        assert_eq!(std::fs::read_to_string(art.join("artifact.json")).unwrap(), "{}");
        std::os::unix::fs::symlink(&victim, art.join("artifact.v1.json")).unwrap();
        let e = write_in_dir(&art, "artifact.v1.json", b"v1").unwrap_err();
        assert!(format!("{e:#}").contains("E_ARTIFACT_PATH"), "{e:#}");
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "SAFE", "a link at the target is refused");
        // a symlinked artifact directory is refused
        std::os::unix::fs::symlink(&art, d.join("artlink")).unwrap();
        assert!(format!("{:#}", write_in_dir(&d.join("artlink"), "artifact.json", b"x").unwrap_err()).contains("E_ARTIFACT_PATH"));
        // no temp files are left behind
        let left: Vec<_> = std::fs::read_dir(&art).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert!(left.iter().all(|n| !n.starts_with("artifact.json.tmp-")), "{left:?}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn bad_rationals_in_manifests_are_typed_errors() {
        // den 0 in v2 timebase/rate, v1 rate, v1-3D timebase, huge pts: errors, never panics
        let mut v = serde_json::to_value(sample()).unwrap();
        v["timebase"] = json!({ "num": 1, "den": 0 });
        assert!(serde_json::from_value::<Artifact>(v.clone()).is_err());
        v["timebase"] = json!({ "num": 1, "den": 24 });
        v["rate"] = json!({ "num": 24, "den": 0 });
        assert!(serde_json::from_value::<Artifact>(v).is_err());
        let nm = json!({ "rate": { "num": 24, "den": 0 } });
        assert!(format!("{:#}", v1_nm(&nm).unwrap_err()).contains("E_RATIONAL"));
        let d3 = json!({ "timebase": [1, 0], "frames": [] });
        assert!(format!("{:#}", v1_3d(&d3).unwrap_err()).contains("E_ARTIFACT_RATE"));
        let d = tmpdir("pts");
        let mut a = sample();
        a.output.files[2].pts = MAX_PTS + 1;
        a.content_key = a.compute_content_key();
        std::fs::write(d.join("artifact.json"), serde_json::to_vec(&a).unwrap()).unwrap();
        let (_, val) = validate(&d.join("artifact.json"), false).unwrap();
        assert!(val.errors.iter().any(|e| e["code"] == "E_ARTIFACT_LIMIT"), "{:?}", val.errors);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)] // used by the link and FIFO tests only
    fn png8(w: u32, h: u32, v: u8) -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&vec![v; (w * h * 4) as usize]).unwrap();
        out
    }

    /// A complete, sealed 3-frame artifact on disk (frames/0000i.png, 8x8).
    #[cfg(unix)] // used by the link and FIFO tests only
    fn on_disk(tag: &str) -> (PathBuf, Artifact) {
        let d = tmpdir(tag);
        std::fs::create_dir(d.join("frames")).unwrap();
        let mut a = sample();
        for (i, f) in a.output.files.iter_mut().enumerate() {
            let b = png8(8, 8, 40 * i as u8);
            std::fs::write(d.join(&f.path), &b).unwrap();
            f.blake3 = blake3::hash(&b).to_hex().to_string();
            f.bytes = b.len() as u64;
        }
        a.content_key = a.compute_content_key();
        std::fs::write(d.join("artifact.json"), serde_json::to_vec(&a).unwrap()).unwrap();
        (d, a)
    }

    #[cfg(unix)] // used by the link and FIFO tests only
    fn codes(d: &Path) -> Vec<String> {
        let (_, v) = validate(&d.join("artifact.json"), true).unwrap();
        v.errors.iter().map(|e| e["code"].as_str().unwrap_or("").to_string()).collect()
    }

    #[cfg(unix)] // plants a symlink or FIFO
    #[test]
    fn hostile_artifact_directories_are_refused() {
        // table of what an untrusted renderer can leave behind
        let (d, a) = on_disk("ok");
        assert!(codes(&d).is_empty(), "{:?}", codes(&d));
        // a frame changed after validation is caught by the read used for compositing (hash on read)
        std::fs::write(d.join("frames/00001.png"), png8(8, 8, 7)).unwrap();
        assert!(format!("{:#}", read_frame(&d, &a, 1).unwrap_err()).contains("E_ARTIFACT_HASH"));

        // a symlinked frames/ directory (pointing at a valid copy elsewhere)
        let (d2, _) = on_disk("dirlink");
        let (other, _) = on_disk("dirlink-target");
        std::fs::rename(d2.join("frames"), d2.join("frames.real")).unwrap();
        std::os::unix::fs::symlink(other.join("frames"), d2.join("frames")).unwrap();
        assert!(read_beneath(&d2, "frames/00000.png", MAX_FILE_BYTES).is_err());
        assert!(codes(&d2).iter().any(|c| c == "E_ARTIFACT_PATH" || c == "E_PATH"), "{:?}", codes(&d2));

        // a FIFO at a frame path: refused without blocking
        let (d3, _) = on_disk("fifo");
        std::fs::remove_file(d3.join("frames/00002.png")).unwrap();
        let c = std::ffi::CString::new(d3.join("frames/00002.png").to_str().unwrap()).unwrap();
        // SAFETY: NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o644) }, 0);
        let t = std::time::Instant::now();
        assert!(format!("{:#}", read_beneath(&d3, "frames/00002.png", MAX_FILE_BYTES).unwrap_err()).contains("E_ARTIFACT_PATH"));
        assert!(t.elapsed() < std::time::Duration::from_secs(2), "the FIFO open must not block");

        // a hard link to a file outside the directory
        let (d4, _) = on_disk("hardlink");
        let outside = tmpdir("hardlink-outside").join("x.png");
        std::fs::rename(d4.join("frames/00000.png"), &outside).unwrap();
        std::fs::hard_link(&outside, d4.join("frames/00000.png")).unwrap();
        assert!(format!("{:#}", read_beneath(&d4, "frames/00000.png", MAX_FILE_BYTES).unwrap_err()).contains("hard links"));

        // an IHDR bomb: a header claiming 100000x100000 is refused before any decode
        let (d5, mut a5) = on_disk("ihdr");
        let mut bomb = png8(8, 8, 1);
        bomb[16..20].copy_from_slice(&100_000u32.to_be_bytes());
        bomb[20..24].copy_from_slice(&100_000u32.to_be_bytes());
        std::fs::write(d5.join("frames/00000.png"), &bomb).unwrap();
        a5.output.files[0].blake3 = blake3::hash(&bomb).to_hex().to_string();
        a5.output.files[0].bytes = bomb.len() as u64;
        a5.content_key = a5.compute_content_key();
        std::fs::write(d5.join("artifact.json"), serde_json::to_vec(&a5).unwrap()).unwrap();
        assert!(codes(&d5).iter().any(|c| c == "E_ARTIFACT_SIZE"), "{:?}", codes(&d5));
        assert!(format!("{:#}", read_frame(&d5, &a5, 0).unwrap_err()).contains("E_ARTIFACT_SIZE"));

        // oversize geometry and rgb8 without opaque alpha
        let (d6, mut a6) = on_disk("limits");
        a6.width = 1 << 14;
        a6.height = 1 << 13;
        a6.pixel_format = "rgb8".into();
        a6.content_key = a6.compute_content_key();
        std::fs::write(d6.join("artifact.json"), serde_json::to_vec(&a6).unwrap()).unwrap();
        let c6 = codes(&d6);
        assert!(c6.iter().any(|c| c == "E_ARTIFACT_LIMIT") && c6.iter().any(|c| c == "E_ARTIFACT_ALPHA"), "{c6:?}");
        for d in [d, d2, other, d3, d4, d5, d6] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn paths_must_stay_inside() {
        let d = std::env::temp_dir();
        for bad in ["../x.png", "/etc/passwd", "a/../../x", ""] {
            assert!(safe_join(&d, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn struct_matches_the_json_schema() {
        // the JSON Schema file is the source: every schema property exists in the Rust struct and
        // every required one is always serialized; enums agree
        let schema: Value = serde_json::from_str(include_str!("../../../schemas/mosio.render-artifact-2.schema.json")).unwrap();
        let v = serde_json::to_value(sample()).unwrap();
        let props = schema["properties"].as_object().unwrap();
        for k in schema["required"].as_array().unwrap() {
            assert!(v.get(k.as_str().unwrap()).is_some(), "required {k} not serialized");
        }
        for k in v.as_object().unwrap().keys() {
            assert!(props.contains_key(k), "struct field {k} missing in the schema");
        }
        for k in props.keys() {
            let s = serde_json::to_string(&sample()).unwrap();
            assert!(
                s.contains(&format!("\"{k}\"")) || matches!(k.as_str(), "provenance" | "extensions"),
                "schema property {k} missing in the struct"
            );
        }
        assert_eq!(schema["properties"]["alpha"]["enum"], json!(["opaque", "straight", "premultiplied"]));
        assert_eq!(schema["properties"]["pixel_format"]["enum"], json!(["rgba8", "rgb8", "rgba16", "rgba_f16"]));
        assert_eq!(schema["properties"]["quality"]["enum"], json!(["final", "proxy"]));
        // the schema states the same bounds Rust enforces
        assert_eq!(schema["$defs"]["rational"]["properties"]["den"]["maximum"], json!(crate::media::MAX_PART));
        assert_eq!(schema["$defs"]["rational"]["properties"]["num"]["maximum"], json!(crate::media::MAX_PART));
        assert_eq!(schema["$defs"]["rational"]["properties"]["num"]["minimum"], json!(-crate::media::MAX_PART));
        let pts = &schema["properties"]["output"]["properties"]["files"]["items"]["properties"]["pts"];
        assert_eq!((pts["minimum"].clone(), pts["maximum"].clone()), (json!(-MAX_PTS), json!(MAX_PTS)));
    }
}
