//! Declarative Blender scenes (docs/3d/BLENDER-SCENES.md): a `mosio.blender-scene/1` JSON file in the project
//! replaces a hand-written bpy script. The file is parsed, validated and expanded to a concrete build plan HERE, in
//! Rust; the Blender driver only receives that plan (never the project file's text, never any code) and builds the
//! scene from a fixed, built-in set of operations. Nothing in the spec can name a Python expression, a module or a
//! file other than a declared, project-relative GLB, so the sandbox never has to trust project code for these scenes.
//!
//! Determinism: every curve (camera progress, turntable angle, explode amount, keyframed channels) is evaluated here
//! per frame with plain f64 maths and rounded to 1e-9; seeds come from the job; there is no clock or random input.
//! The cache key of a render includes the BLAKE3 of the canonical spec and of the plan (blender::job).

use crate::project::{Issue, Project, RenderSource};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

mod load;
mod plan;
mod spec;
#[cfg(test)]
mod tests;
mod validate;
mod validate_motion;

pub use self::load::*;
pub use self::plan::*;
pub use self::spec::*;
pub use self::validate::*;
use self::validate_motion::*;

pub const SCHEMA: &str = "mosio.blender-scene/1";
/// A render source whose `scene` ends with this is a declarative scene (anything else is a .py script or a .blend).
pub const SCENE_SUFFIX: &str = ".blender.json";
const DOC: &str = "docs/3d/BLENDER-SCENES.md";

pub const MAX_SPEC_BYTES: u64 = 1 << 20;
const MAX_MODELS: usize = 16;
const MAX_LIGHTS: usize = 16;
const MAX_ANIMS: usize = 32;
const MAX_KEYS: usize = 256;
const MAX_POINTS: usize = 64;
const MAX_OVERRIDES: usize = 64;
const MAX_FRAMES: u32 = 36_000;
const MAX_GLB_BYTES: u64 = 128 << 20;
const MAX_TOTAL_GLB_BYTES: u64 = 256 << 20;
/// The JSON part of a glTF is read into memory; the binary part never is.
const MAX_GLTF_JSON_BYTES: u64 = 16 << 20;
const MAX_MESHES: usize = 2000;
/// mesh parts x frames of an exploded animation (one keyframe insert each)
const MAX_EXPLODE_WORK: u64 = 2_000_000;
const MAX_DIM: u32 = 8192;
const MAX_PIXELS: u64 = 33_554_432;
/// frames x pixels x samples of one render
const MAX_WORK: u128 = 1_000_000_000_000;
const MAX_PLAN_BYTES: usize = 32 << 20;

pub fn is_spec_scene(rel: &str) -> bool {
    rel.ends_with(SCENE_SUFFIX)
}

pub const EASES: &[&str] = &["linear", "ease_in", "ease_out", "ease_in_out", "sine_in_out", "back_out"];
pub const RIGS: &[&str] = &["studio_3point", "softbox", "rim", "hdri", "none"];
pub const WORLD_KINDS: &[&str] = &["color", "gradient", "sky"];
pub const PATH_KINDS: &[&str] = &["orbit", "dolly", "crane", "points"];
pub const ANIM_KINDS: &[&str] = &["turntable", "exploded", "keyframes"];
const LIGHT_KINDS: &[&str] = &["area", "point", "spot", "sun"];
const ALIGNS: &[&str] = &["floor", "center", "origin"];

/// Material presets: (name, base colour sRGB, metallic, roughness, transmission, ior, emission strength).
/// The expanded values go into the plan, so editing a preset changes every cache key that uses it.
const PRESETS: &[(&str, &str, f64, f64, f64, f64, f64)] = &[
    ("matte_white", "#e8e8e6", 0.0, 0.8, 0.0, 1.45, 0.0),
    ("matte_black", "#0f0f10", 0.0, 0.7, 0.0, 1.45, 0.0),
    ("matte_dark", "#14161b", 0.0, 0.55, 0.0, 1.45, 0.0),
    ("glossy_white", "#f2f2f0", 0.0, 0.12, 0.0, 1.45, 0.0),
    ("glossy_black", "#0a0a0c", 0.0, 0.1, 0.0, 1.45, 0.0),
    ("ceramic", "#f4f1ec", 0.0, 0.18, 0.0, 1.5, 0.0),
    ("rubber", "#1b1b1d", 0.0, 0.9, 0.0, 1.45, 0.0),
    ("brushed_aluminium", "#c8cacc", 1.0, 0.38, 0.0, 1.45, 0.0),
    ("steel", "#9aa0a6", 1.0, 0.3, 0.0, 1.45, 0.0),
    ("chrome", "#e6e8ea", 1.0, 0.04, 0.0, 1.45, 0.0),
    ("gold", "#ffc65c", 1.0, 0.22, 0.0, 1.45, 0.0),
    ("copper", "#d9825b", 1.0, 0.25, 0.0, 1.45, 0.0),
    ("glass", "#ffffff", 0.0, 0.0, 1.0, 1.45, 0.0),
    ("emissive", "#111111", 0.0, 0.5, 0.0, 1.45, 5.0),
];

pub fn preset_names() -> Vec<&'static str> {
    PRESETS.iter().map(|p| p.0).collect()
}

/// (kind, azimuth_deg, elevation_deg, distance in framing radii, size in framing radii, watts at radius 1 m, colour)
type RigLight = (&'static str, f64, f64, f64, f64, f64, &'static str);

fn rig_lights(rig: &str) -> &'static [RigLight] {
    match rig {
        "studio_3point" => &[
            ("area", 40.0, 35.0, 3.0, 1.6, 420.0, "#fff1e0"),
            ("area", -55.0, 12.0, 3.4, 2.2, 140.0, "#dbe8ff"),
            ("area", 160.0, 30.0, 3.0, 1.2, 300.0, "#ffffff"),
        ],
        "softbox" => &[("area", 0.0, 75.0, 2.6, 3.2, 450.0, "#ffffff"), ("area", 30.0, 20.0, 3.2, 3.0, 120.0, "#fff6ee")],
        "rim" => &[
            ("area", 140.0, 25.0, 3.0, 1.2, 400.0, "#cfe0ff"),
            ("area", -140.0, 25.0, 3.0, 1.2, 400.0, "#ffe2c8"),
            ("area", 0.0, 15.0, 3.6, 2.4, 60.0, "#ffffff"),
        ],
        _ => &[],
    }
}
