//! The manifest's parts: layers, tracks, clips, captions, renderers, scenes, videos and params.

use super::*;

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HtmlLayer {
    #[serde(default)]
    pub z: i32,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub id: String,
    /// "video" (pictures, plus the clip's own audio unless "audio": false) or "audio"
    pub kind: String,
    #[serde(default)]
    pub z: i32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub gain_db: f64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mute: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub solo: bool,
    /// audio tracks: go down while another track sounds (a music bed under the voice)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duck: Option<Duck>,
    pub clips: Vec<Clip>,
}

/// `track.duck`: this audio track goes down by `db` while the audio track `under` sounds (see `audio_duck`).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Duck {
    /// id of the audio track that pushes this one down (the voice)
    pub under: String,
    /// reduction while it sounds, dB (-40 to -1)
    #[serde(default = "duck_db")]
    pub db: f64,
    /// how long before the voice the reduction starts ramping in, ms
    #[serde(default = "duck_attack")]
    pub attack_ms: u32,
    /// how long after the voice it ramps back, ms
    #[serde(default = "duck_release")]
    pub release_ms: u32,
    /// level of `under` (RMS dBFS in 10 ms blocks) above which it counts as sounding
    #[serde(default = "duck_threshold")]
    pub threshold_db: f64,
}

fn duck_db() -> f64 {
    -10.0
}
fn duck_attack() -> u32 {
    150
}
fn duck_release() -> u32 {
    400
}
fn duck_threshold() -> f64 {
    -45.0
}

pub(super) fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Transform {
    /// offset of the layer centre from the canvas centre, output pixels
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    /// multiplies the fit scale
    #[serde(default = "one")]
    pub scale: f64,
    /// clockwise degrees about the layer centre
    #[serde(default)]
    pub rotation: f64,
}

pub(super) fn one() -> f64 {
    1.0
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Crop {
    #[serde(default)]
    pub left: u32,
    #[serde(default)]
    pub top: u32,
    #[serde(default)]
    pub right: u32,
    #[serde(default)]
    pub bottom: u32,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ClipTransition {
    /// crossfade | wipe-left (entry transition over the clip's first `frames` frames)
    pub kind: String,
    pub frames: u32,
}

/// Longest clip `label`, in characters.
pub const MAX_CLIP_LABEL_CHARS: usize = 80;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    pub id: String,
    /// display name for timelines and lists (plain text, at most [`MAX_CLIP_LABEL_CHARS`] characters); `id` stays the key
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// project-relative media file, still image, or external-renderer artifact (`*.artifact.json`)
    pub src: String,
    /// first timeline frame
    pub start: u32,
    /// timeline length in frames (speed does not change it; it changes how much source is consumed)
    pub frames: u32,
    /// source in-point, seconds from the media's time zero: number, "a/b" or decimal string (exact)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_in: Option<serde_json::Value>,
    /// playback rate (exact rational); 0 = freeze on `source_in`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<serde_json::Value>,
    /// contain (default) | cover | fill | none
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<Transform>,
    /// animated transform: keyframes in clip-local frames (a push-in, a pan, a reframe that follows the subject).
    /// A field a key leaves out keeps the previous key's value (the first key: `transform`, else the identity).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transform_keys: Vec<TransformKey>,
    /// how source frames map to project frames: `nearest` (default: the last source frame at or before the output
    /// frame) or `blend` (mix the two source frames around it by distance: smooth 24/25 fps footage in a 30 fps
    /// project and slow motion, at the cost of soft ghosting on fast movement)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retime: Option<String>,
    /// source pixels removed from each edge (display orientation)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<Crop>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f64>,
    /// fades in frames: picture opacity on video tracks, gain on audio
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub fade_in: u32,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub fade_out: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition: Option<ClipTransition>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub gain_db: f64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mute: bool,
    /// video clips: also play the file's audio (default true when it has an audio stream)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<bool>,
    /// auto (from the source) | straight | premultiplied | ignore (treat as opaque)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alpha: Option<String>,
    /// colour correction of this clip's picture (exposure, contrast, saturation, temperature)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grade: Option<Grade>,
}

/// One keyframe of a clip's animated transform. `ease` shapes the move from this key to the next: `in-out`
/// (default, smooth start and stop), `linear`, or `hold` (stay until the next key, then jump).
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TransformKey {
    /// clip-local frame (0 = the clip's first frame)
    pub frame: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ease: Option<String>,
}

/// A clip's colour correction, applied to its decoded picture before compositing. Every field is optional and the
/// defaults change nothing.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Grade {
    /// stops of light, -4..=4 (applied in linear light, like opening the aperture)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exposure: Option<f64>,
    /// 0..=3, 1 = unchanged; pivots on mid grey
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contrast: Option<f64>,
    /// 0..=3, 1 = unchanged, 0 = black and white
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saturation: Option<f64>,
    /// -1..=1: negative cooler (bluer), positive warmer (more amber)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
}

pub(super) fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CaptionStyle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_px: Option<u32>,
    /// #RRGGBB
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline_px: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub margin_v_px: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
    /// "word-highlight": short-form word-by-word captions driven by word timings (docs/media/WORD-CAPTIONS.md).
    /// The fields below apply only with a preset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    /// #RRGGBB of the word being spoken
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight_color: Option<String>,
    /// `trim` (default): commas, full stops, colons, semicolons, quotes and brackets at a word's edges are not shown
    /// (`?` and `!` stay, and so do inner marks: "it's", "3.5", "U.S."); a token of punctuation only is not shown at
    /// all. `keep` shows the words exactly as timed. Sentence ends still break pages either way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub punctuation: Option<String>,
    /// scale the active word in (a short pop) when it starts
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pop: Option<bool>,
    /// 1..=8 (default 3)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_words_per_line: Option<u32>,
    /// lines per page, 1..=3 (default 2)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_lines: Option<u32>,
    /// "bottom" (default) | "center" | "top"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<String>,
    /// keep clear of the platform UI on vertical video (default true)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub safe_area: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CaptionTrack {
    pub id: String,
    /// .srt, .vtt or .ass, declared in "assets"
    pub src: String,
    #[serde(default = "caption_z")]
    pub z: i32,
    /// shifts every cue by this many frames
    #[serde(default)]
    pub offset_frames: i32,
    #[serde(default)]
    pub style: CaptionStyle,
    /// fonts libass may use (declared font files); system fonts are never used
    #[serde(default)]
    pub fonts: Vec<String>,
}

pub(super) fn caption_z() -> i32 {
    100
}

#[derive(Debug, Clone, Deserialize, Serialize, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RendererProfile {
    /// "off" (default) | "swiftshader" (Dawn on SwiftShader Vulkan, CPU, trusted content only) | "gpu"
    #[serde(default = "off")]
    pub webgpu: String,
    /// "swiftshader" (default, CPU, deterministic baseline) | "gpu" (hardware ANGLE; needs a GPU host)
    #[serde(default = "swiftshader")]
    pub webgl: String,
    /// determinism canary comparison: "auto" (default: exact; on a GPU profile noise below the delta, or any difference when fresh pages disagree, passes within the tolerance) | "exact" (bit-exact, never relaxed) | "tolerance" (strict
    /// per-channel tolerance for a GPU whose driver is not bit-exact; reported as within tolerance, docs/REPRODUCIBILITY.md)
    #[serde(default = "auto", skip_serializing_if = "is_auto")]
    pub canary: String,
    /// which GPU a WebGL GPU profile uses on a machine with several: "auto" (default: the most dedicated video memory,
    /// a discrete GPU before an integrated one) | "integrated" | an adapter index (`mosio caps`) | a vendor ("nvidia",
    /// "amd", "intel", "qualcomm"). The MOSIO_GPU environment variable overrides it.
    #[serde(default = "auto", skip_serializing_if = "is_auto")]
    pub adapter: String,
    /// who rasterises the page (every frame, 2D pages included): "auto" (default: the GPU when this machine has a real
    /// one, probed once; else the CPU) | "gpu" (always the GPU flags) | "cpu" (always software). MOSIO_RASTER=cpu|gpu
    /// overrides it. The mode is part of the renderer fingerprint, so a CPU cache is never reused for GPU output.
    #[serde(default = "auto", skip_serializing_if = "is_auto")]
    pub raster: String,
}

pub(super) fn is_auto(s: &str) -> bool {
    s == "auto" || s.is_empty()
}
pub(super) fn auto() -> String {
    "auto".into()
}
pub(super) fn off() -> String {
    "off".into()
}
pub(super) fn swiftshader() -> String {
    "swiftshader".into()
}

/// An external renderer job whose frames become a Mosio render artifact (docs/3d/BLENDER.md).
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RenderSource {
    pub id: String,
    /// "blender" (only kind in v0)
    pub kind: String,
    /// project-relative .blend file or Python scene script (.py, defines build(ctx)); must be declared in "assets"
    pub scene: String,
    pub frames: u32,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    /// "eevee" | "cycles"
    #[serde(default = "eevee")]
    pub engine: String,
    #[serde(default)]
    pub samples: Option<u32>,
    #[serde(default)]
    pub camera: Option<String>,
    #[serde(default)]
    pub transparent: bool,
    /// "cpu" (default, deterministic baseline) | "gpu" (CUDA/OptiX/HIP/oneAPI when present; fails otherwise)
    #[serde(default = "cpu")]
    pub device: String,
    /// "png8" | "png16" | "exr" (EXR is an artifact for external compositors; scenes need PNG)
    #[serde(default = "png8")]
    pub output: String,
    /// colour view transform: "standard" (default, sRGB display, matches HTML) | "agx" | "filmic"
    #[serde(default = "standard")]
    pub view: String,
    /// a .py scene script or a .blend is executable code. "sandboxed" (default) runs Blender under bubblewrap
    /// without network, read-only inputs, write-only output. "trusted" only *requests* an unsandboxed run: it takes
    /// effect only when the operator opts in (`--trust-blender` or MOSIO_TRUST_BLENDER=1), never from this file alone
    #[serde(default = "sandboxed")]
    pub trust: String,
    #[serde(default)]
    pub timeout_s: Option<u64>,
    /// free-form parameters passed to the scene script as ctx.params (part of the job key)
    #[serde(default)]
    pub params: serde_json::Value,
    /// proxy quality for previews: resolution scale and samples
    #[serde(default)]
    pub proxy: Option<ProxyQuality>,
    /// also export a GLB proxy of the scene (interactive preview; not visually equivalent)
    #[serde(default)]
    pub glb_proxy: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ProxyQuality {
    #[serde(default = "quarter")]
    pub scale: f64,
    #[serde(default)]
    pub samples: Option<u32>,
}

pub(super) fn quarter() -> f64 {
    0.25
}
pub(super) fn eevee() -> String {
    "eevee".into()
}
pub(super) fn cpu() -> String {
    "cpu".into()
}
pub(super) fn png8() -> String {
    "png8".into()
}
pub(super) fn standard() -> String {
    "standard".into()
}
pub(super) fn sandboxed() -> String {
    "sandboxed".into()
}

pub const CAPABILITIES: &[&str] = &["webgl", "webgl2", "webgpu", "blender", "blender-eevee", "blender-cycles", "gpu"];

pub(super) fn default_bg() -> String {
    "#000000".into()
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    pub id: String,
    pub src: String,
    pub frames: u32,
    /// how frames are produced (format 1); only "canonical" (one sequential run per scene) is supported
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay: Option<String>,
    /// what the scene reads (format 1); absent means every param and every declared file
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reads: Option<Reads>,
    /// `false` = in the scene pool but not in the primary video's program (needs a `videos` block)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary: Option<bool>,
    /// how single frames (`stills`, `preview`, `frames`, `media frame`) reach a frame: "direct" seeks straight to it,
    /// for a scene whose picture is a pure function of the frame number; absent or "replay" replays from frame 0.
    /// Renders always replay (canonical history), so this never changes a rendered video or a cache key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seek: Option<String>,
}

impl Scene {
    /// `"seek": "direct"`: single frames of this scene seek straight to the frame (see [`Scene::seek`]).
    pub fn seek_direct(&self) -> bool {
        self.seek.as_deref() == Some("direct")
    }
}

/// The `videos` block (format 1, additive): names the top-level video and lists the other videos of the project.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct VideosBlock {
    /// names the video the top-level fields describe (default id `main`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary: Option<VideoMeta>,
    /// the video used when no `--video` is given and none is active
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub more: Vec<Video>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct VideoMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// One video besides the primary one. `width`, `height`, `fps`, `background`, `output` inherit from the primary
/// when absent; `scenes`, `transitions` and `audio` never inherit; `params.values` merge over the primary's.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Video {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps: Option<Fps>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(default)]
    pub scenes: Vec<VideoScene>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transitions: Vec<Transition>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio: Vec<AudioTrack>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<VideoParams>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<BTreeMap<String, serde_json::Value>>,
    /// per-video tool data; never part of a cache key
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: BTreeMap<String, serde_json::Value>,
}

/// A scene of a video's program: a pool scene by id, with an optional length that replaces the pool length.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct VideoScene {
    pub scene: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frames: Option<u32>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct VideoParams {
    #[serde(default)]
    pub values: BTreeMap<String, serde_json::Value>,
}

/// A video id: `[a-z0-9][a-z0-9-]{0,31}`. It names a directory, so it is never a path.
pub fn valid_video_id(id: &str) -> bool {
    let b = id.as_bytes();
    (1..=32).contains(&b.len())
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

/// One entry of the normalised video list.
#[derive(Debug, Clone)]
pub struct VideoRef {
    pub id: String,
    pub name: Option<String>,
    pub primary: bool,
}

/// `scenes[].reads` (format 1). A missing list means "all". Lists can only be narrowed later, never widened
/// implicitly, so enforcement can be added without changing meaning.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Reads {
    /// params the page may see in `__mosio.params`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<Vec<String>>,
    /// declared files the scene reads beyond what Mosio finds in its source; part of the scene's cache key
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<String>>,
}

/// `params` (format 1): typed inputs of the project with defaults, and the values of this variant.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Params {
    #[serde(default)]
    pub schema: BTreeMap<String, ParamSpec>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, serde_json::Value>,
}

/// Keys of `output.<preset>.audio`, of its `loudness`, and of `output.<preset>.color` (the schema lists the same).
pub const OUTPUT_AUDIO_KEYS: &[&str] = &["codec", "bitrate_kbps", "sample_rate", "channels", "loudness"];
pub const LOUDNESS_KEYS: &[&str] = &["standard", "mode", "target_lufs", "true_peak_dbtp", "lra_max"];
pub const OUTPUT_COLOR: &[(&str, &str)] = &[("primaries", "bt709"), ("transfer", "bt709"), ("range", "tv"), ("bit_depth", "8")];
