use super::*;

// ----------------------------------------------------------------------------------------------------- the spec

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Num2 {
    One(f64),
    Pair([f64; 2]),
}

impl Num2 {
    pub(super) fn vals(self) -> Vec<f64> {
        match self {
            Num2::One(a) => vec![a],
            Num2::Pair(p) => p.to_vec(),
        }
    }
}

/// A place: a model id (its bounding-box centre at rest) or a world point `[x, y, z]` (Blender: metres, Z up).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Ref {
    Model(String),
    Point([f64; 3]),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    pub schema: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub models: Vec<Model>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground: Option<Ground>,
    #[serde(default)]
    pub lighting: Lighting,
    #[serde(default)]
    pub world: World,
    #[serde(default)]
    pub camera: Camera,
    #[serde(default)]
    pub animations: Vec<Animation>,
    #[serde(default)]
    pub render: RenderCfg,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    pub id: String,
    /// project-relative .glb (declared in "assets")
    pub src: String,
    #[serde(default)]
    pub position: [f64; 3],
    #[serde(default)]
    pub rotation_deg: [f64; 3],
    #[serde(default = "one")]
    pub scale: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit: Option<Fit>,
    /// glTF material name (or "*" for all) -> override
    #[serde(default)]
    pub materials: BTreeMap<String, MaterialOverride>,
    #[serde(default = "yes")]
    pub visible: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fit {
    /// scale the model so its largest dimension is this many metres (before `scale`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f64>,
    /// "floor" (bounding-box bottom centre at the origin, default) | "center" | "origin" (keep the file's origin)
    #[serde(default = "floor")]
    pub align: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roughness: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metallic: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emission: Option<Emission>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Emission {
    pub color: String,
    #[serde(default = "one")]
    pub strength: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ground {
    #[serde(default = "matte_dark")]
    pub preset: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default = "forty")]
    pub size: f64,
    #[serde(default)]
    pub z: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lighting {
    #[serde(default = "studio")]
    pub rig: String,
    /// what the rig is built around (default: the first model, else the origin)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Ref>,
    #[serde(default = "one")]
    pub intensity: f64,
    /// tint multiplied into every rig light
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// turns the rig around the target's vertical axis
    #[serde(default)]
    pub rotation_deg: f64,
    #[serde(default)]
    pub lights: Vec<Light>,
}

impl Default for Lighting {
    fn default() -> Self {
        Lighting { rig: studio(), target: None, intensity: 1.0, color: None, rotation_deg: 0.0, lights: vec![] }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Light {
    /// "area" | "point" | "spot" | "sun"
    pub kind: String,
    pub position: [f64; 3],
    /// aim (default: the lighting target)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look_at: Option<Ref>,
    /// watts (sun: strength in W/m2)
    #[serde(default = "five_hundred")]
    pub energy: f64,
    #[serde(default = "white")]
    pub color: String,
    #[serde(default = "one")]
    pub size_m: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spot_deg: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct World {
    /// "color" | "gradient" | "sky" (default: "sky" with the hdri rig, else "color")
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default = "dark")]
    pub color: String,
    #[serde(default = "one")]
    pub strength: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub horizon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zenith: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sun: Option<Sun>,
    /// false: the camera sees `color` behind the model while the world still lights it
    #[serde(default = "yes")]
    pub visible_to_camera: bool,
}

impl Default for World {
    fn default() -> Self {
        World { kind: None, color: dark(), strength: 1.0, horizon: None, zenith: None, sun: None, visible_to_camera: true }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sun {
    #[serde(default = "thirty_five")]
    pub elevation_deg: f64,
    #[serde(default = "forty")]
    pub azimuth_deg: f64,
    #[serde(default = "three")]
    pub energy: f64,
    #[serde(default = "warm_white")]
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Camera {
    #[serde(default = "fifty")]
    pub lens_mm: f64,
    #[serde(default = "thirty_six")]
    pub sensor_mm: f64,
    #[serde(default = "clip")]
    pub clip: [f64; 2],
    /// fixed camera position (exclusive with `path`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[f64; 3]>,
    /// what the camera looks at (default: the lighting target)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look_at: Option<Ref>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dof: Option<Dof>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<CamPath>,
}

impl Default for Camera {
    fn default() -> Self {
        Camera { lens_mm: 50.0, sensor_mm: 36.0, clip: clip(), position: None, look_at: None, dof: None, path: None }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dof {
    /// what is sharp (default: the look-at target); exclusive with `distance`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<Ref>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance: Option<f64>,
    #[serde(default = "two_eight")]
    pub f_stop: f64,
}

/// A keyframed camera path. Orbit, dolly and crane share one parametrisation (azimuth, elevation or height, distance
/// around the look-at point); each kind only allows the fields that make sense for it. Omitted distances frame the
/// target automatically.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CamPath {
    /// "orbit" | "dolly" | "crane" | "points"
    pub kind: String,
    #[serde(default = "linear")]
    pub ease: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub t0_s: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub t1_s: Option<f64>,
    /// degrees around the target, 0 = from the front (-Y), 90 = from +X
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub azimuth_deg: Option<Num2>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elevation_deg: Option<Num2>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance: Option<Num2>,
    /// crane: camera height above the target, metres, from..to
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<Num2>,
    /// points: world positions, evenly spaced in time
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<[f64; 3]>,
    /// points: "smooth" (Catmull-Rom, default) | "linear"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interpolation: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Animation {
    /// "turntable" | "exploded" | "keyframes"
    pub kind: String,
    pub model: String,
    #[serde(default = "linear")]
    pub ease: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub t0_s: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub t1_s: Option<f64>,
    /// turntable: turns over the span (negative reverses); default 1
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turns: Option<f64>,
    /// turntable: the model's own axis, "x" | "y" | "z" (default z, up)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<String>,
    /// exploded: how far parts move, in multiples of their distance from the model centre (default 1)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub factor: Option<f64>,
    /// exploded: "radial" (default) | "axis" (only along `axis`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// exploded: amount at the start and at the end of the span (default 0 -> 1)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<Key>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub t_s: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation_deg: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    /// how the channels move from this key to the next (default: the animation's ease)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ease: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderCfg {
    /// "eevee" | "cycles"
    #[serde(default = "eevee")]
    pub engine: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub samples: Option<u32>,
    /// Cycles only
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub denoise: Option<bool>,
    /// "cpu" (default, the deterministic baseline) | "gpu" (Cycles only; fails when no GPU, never falls back)
    #[serde(default = "cpu")]
    pub device: String,
    #[serde(default)]
    pub motion_blur: MotionBlur,
    #[serde(default)]
    pub transparent: bool,
    /// "standard" (default) | "agx" | "filmic"
    #[serde(default = "standard")]
    pub view: String,
}

impl Default for RenderCfg {
    fn default() -> Self {
        RenderCfg {
            engine: eevee(),
            samples: None,
            denoise: None,
            device: cpu(),
            motion_blur: MotionBlur::default(),
            transparent: false,
            view: standard(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotionBlur {
    #[serde(default)]
    pub enabled: bool,
    /// fraction of the frame the shutter is open, (0, 1]
    #[serde(default = "half")]
    pub shutter: f64,
}

impl Default for MotionBlur {
    fn default() -> Self {
        MotionBlur { enabled: false, shutter: 0.5 }
    }
}

pub(super) fn one() -> f64 {
    1.0
}
pub(super) fn yes() -> bool {
    true
}
pub(super) fn floor() -> String {
    "floor".into()
}
pub(super) fn matte_dark() -> String {
    "matte_dark".into()
}
pub(super) fn forty() -> f64 {
    40.0
}
pub(super) fn studio() -> String {
    "studio_3point".into()
}
pub(super) fn five_hundred() -> f64 {
    500.0
}
pub(super) fn white() -> String {
    "#ffffff".into()
}
pub(super) fn dark() -> String {
    "#0b0d12".into()
}
pub(super) fn thirty_five() -> f64 {
    35.0
}
pub(super) fn three() -> f64 {
    3.0
}
pub(super) fn warm_white() -> String {
    "#fff4e5".into()
}
pub(super) fn fifty() -> f64 {
    50.0
}
pub(super) fn thirty_six() -> f64 {
    36.0
}
pub(super) fn clip() -> [f64; 2] {
    [0.01, 1000.0]
}
pub(super) fn two_eight() -> f64 {
    2.8
}
pub(super) fn linear() -> String {
    "linear".into()
}
pub(super) fn eevee() -> String {
    "eevee".into()
}
pub(super) fn cpu() -> String {
    "cpu".into()
}
pub(super) fn standard() -> String {
    "standard".into()
}
pub(super) fn half() -> f64 {
    0.5
}
