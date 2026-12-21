//! Static GSAP and motion lint for `mosio check`.
//!
//! Every finding is a `W_` warning: it never fails `check` and never changes what is rendered. The engine stays
//! library-agnostic: the lint only reads scenes that call GSAP, and a scene without GSAP produces no finding.
//!
//! The analysis is a deterministic text scan, not a JavaScript engine. It understands the authoring style the
//! skill teaches: `gsap.timeline()` assigned to a variable, `.to/.from/.fromTo/.set` calls (also chained) with a
//! literal selector, a vars object literal and a GSAP position parameter, and `__mosio.timeline(tl)`. Anything it
//! cannot resolve (computed selectors, labels, non-literal values) is skipped, never guessed, so a finding always
//! names a concrete call site (`file:line`) and a computed fix.

use crate::compile::SceneDeps;
use crate::project::{Issue, Project, Scene};
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

mod api;
mod blur;
mod dom;
mod js;
mod rules;
mod scan;
#[cfg(test)]
mod tests;
mod transition;

use self::api::*;
use self::blur::*;
use self::dom::*;
use self::js::*;
use self::rules::*;
use self::scan::*;
use self::transition::*;

/// Every code this module can emit (documented in docs/TROUBLESHOOTING.md).
pub const CODES: &[&str] = &[
    "W_GSAP_REPEAT_INFINITE",
    "W_GSAP_RANDOM",
    "W_GSAP_FROM_HIDDEN",
    "W_GSAP_OVERLAP",
    "W_GSAP_LATE_TIMELINE",
    "W_GSAP_FUNCTION_VALUE",
    "W_GSAP_NESTED_SVG",
    "W_MOTION_NO_STAGGER",
    "W_MOTION_LINEAR_UI",
    "W_MOTION_TITLE_DRIFT",
    "W_MOTION_LONG_EXIT",
    "W_MOTION_LOOP_TITLE",
    "W_MOTION_SAME_MOTION",
    "W_MOTION_SCALE_FROM_ZERO",
    "W_MOTION_OVERSHOOT_TEXT",
    "W_MOTION_SAME_TRANSITION",
    "W_3D_2D_TRANSITION",
    "W_PARTICLES_BUDGET",
    "W_MOTION_BLUR_COST",
    "W_NONDETERMINISTIC_API",
    "W_REPLAY_FALLBACK",
    "W_BIG_ANIMATED_LAYER",
    "W_LINT_SKIPPED",
];

/// GSAP's default tween duration (seconds) when neither the tween nor the timeline's `defaults` set one.
const GSAP_DEFAULT_DURATION: f64 = 0.5;
/// Recommended stagger between elements that enter together (60–120 ms).
const STAGGER_S: f64 = 0.08;
/// Exits should take about this fraction of the entrance.
const EXIT_RATIO: f64 = 0.6;
/// An exit longer than this fraction of its entrance is reported.
const EXIT_MAX_RATIO: f64 = 0.7;
/// Linear moves shorter than this are too brief to read as mechanical.
const LINEAR_MIN_S: f64 = 0.3;
/// A camera-style drift: at least this long, at most this scale change and this travel (px or percent).
const DRIFT_MIN_S: f64 = 1.5;
const DRIFT_SCALE: f64 = 0.15;
const DRIFT_PX: f64 = 60.0;
const EPS: f64 = 1e-6;
/// A project needs at least this many scene changes before the same-transition rule applies.
const SAME_TRANSITION_MIN: usize = 3;
/// One transition family above this share (in tenths) of all scene changes is reported.
const SAME_TRANSITION_TENTHS: usize = 7;
/// How far from a scene's edges a scene-level tween counts as an in-scene transition.
const SEAM_WINDOW_S: f64 = 1.0;

// Limits that keep the scan linear on untrusted scene text. A scene over a limit is skipped with W_LINT_SKIPPED.
/// Largest file (scene document or script) the lint reads.
const MAX_FILE_BYTES: usize = 2 << 20;
/// Most tweens analysed per scene (the pairwise rules are quadratic in this).
const MAX_TWEENS: usize = 2000;
/// Most elements in the scene document.
const MAX_ELEMENTS: usize = 20_000;
/// Most distinct selectors of style rules that hide elements (each is matched against every element).
const MAX_HIDING_SELECTORS: usize = 500;
/// Most bytes read for one scene (its document and every script it loads).
const MAX_SCENE_BYTES: usize = 8 << 20;
/// Deepest element nesting tracked; deeper elements count as children of the deepest tracked one.
const MAX_DOM_DEPTH: usize = 256;
/// Deepest bracket nesting at which a call is analysed.
const MAX_CALL_DEPTH: u16 = 64;
/// Longest method chain followed back to its receiver.
const MAX_CHAIN: usize = 64;
/// The particle effects of one scene should add up to at most this many particles (one effect is capped at 4000).
const PARTICLES_BUDGET: u64 = 2000;

/// Lint every scene of `p`. Scenes whose files cannot be read are skipped (the dependency scan reports them).
pub fn scene_issues(p: &Project, dir: &Path, deps: &BTreeMap<String, SceneDeps>) -> Vec<Issue> {
    let mut out = Vec::new();
    let mut hints: BTreeMap<String, SceneHints> = BTreeMap::new();
    let mut webgl: BTreeSet<String> = BTreeSet::new();
    for s in &p.scenes {
        let js: Vec<String> = deps
            .get(&s.id)
            .map(|d| {
                // library code (pinned or vendored) is not the author's: its timers and entropy are the runtime's to
                // drive, and a warning about them names nothing the author can change
                d.reads
                    .iter()
                    .filter(|r| r.ends_with(".js") || r.ends_with(".mjs"))
                    .filter(|r| !crate::compile::is_library_file(r, std::fs::metadata(dir.join(r)).map_or(0, |m| m.len() as usize)))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let mut too_big = None;
        let mut read = |f: &str| -> Option<String> {
            let path = dir.join(f);
            if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_FILE_BYTES as u64) {
                too_big.get_or_insert_with(|| f.to_string());
                return None;
            }
            std::fs::read_to_string(path).ok()
        };
        let Some(html) = read(&s.src) else {
            if let Some(f) = too_big {
                out.push(skipped(&f, format!("{f} is larger than {} MiB", MAX_FILE_BYTES >> 20)).issue(&s.id));
            }
            continue;
        };
        let mut files = vec![(s.src.clone(), html)];
        for f in js {
            if let Some(t) = read(&f) {
                files.push((f, t));
            }
        }
        if let Some(f) = too_big {
            out.push(skipped(&f, format!("{f} is larger than {} MiB", MAX_FILE_BYTES >> 20)).issue(&s.id));
            continue;
        }
        if files.iter().map(|(_, t)| t.len()).sum::<usize>() > MAX_SCENE_BYTES {
            out.push(
                skipped(&s.src, format!("the scene and its scripts are larger than {} MiB together", MAX_SCENE_BYTES >> 20)).issue(&s.id),
            );
            continue;
        }
        if let Some(f) = particle_budget(&files) {
            out.push(f.issue(&s.id));
        }
        if deps.get(&s.id).is_some_and(|d| d.libraries.iter().any(|l| l.starts_with("three@"))) || files.iter().any(|(_, t)| draws_3d(t)) {
            webgl.insert(s.id.clone());
        }
        let sc = scan(&files);
        if sc.skipped.is_none() {
            hints.insert(s.id.clone(), scene_hints(s, p.fps.as_f64().max(1.0), &sc));
        }
        for f in lint_with(p, s, &sc) {
            debug_assert!(CODES.contains(&f.code), "{} is not registered in CODES", f.code);
            out.push(f.issue(&s.id));
        }
    }
    out.extend(same_transition(p, &hints));
    out.extend(flat_seam_on_3d(p, &webgl));
    out
}

// ---------------------------------------------------------------------------------------------------------------
// Particle effects (W_PARTICLES_BUDGET): the `count` of every particle primitive call in a scene, summed.

static PARTICLE_CALL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"MosioPrims\s*\.\s*(confettiBurst|confettiRain|sparks|snow|dustDrift|smokePuff)\s*\(").unwrap());
static PARTICLE_COUNT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bcount\s*:\s*([0-9]{1,7})\b").unwrap());

/// The particle count a preset uses when the call names none (the manifest defaults of the primitives).
fn default_particles(name: &str) -> u64 {
    match name {
        "confettiBurst" => 220,
        "confettiRain" => 160,
        "sparks" => 140,
        "snow" => 320,
        "dustDrift" => 110,
        _ => 70,
    }
}

/// One finding when the particle primitives called in a scene add up to more than `PARTICLES_BUDGET`. It reports the
/// call that crosses the budget. A `count` that is not a number literal counts as the preset default.
fn particle_budget(files: &[(String, String)]) -> Option<Finding> {
    let mut total = 0u64;
    let mut calls = 0usize;
    let mut first: Option<(String, usize)> = None;
    for (file, text) in files {
        for m in PARTICLE_CALL.captures_iter(text) {
            let (Some(whole), Some(name)) = (m.get(0), m.get(1)) else { continue };
            let rest = &text[whole.end()..];
            let mut depth = 1i32;
            let mut end = rest.len().min(4000);
            for (i, b) in rest.bytes().enumerate().take(4000) {
                match b {
                    b'(' | b'{' | b'[' => depth += 1,
                    b')' | b'}' | b']' => {
                        depth -= 1;
                        if depth == 0 {
                            end = i;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let args = rest.get(..end).unwrap_or("");
            let n =
                PARTICLE_COUNT.captures(args).and_then(|c| c[1].parse::<u64>().ok()).unwrap_or_else(|| default_particles(name.as_str()));
            total += n;
            calls += 1;
            if total > PARTICLES_BUDGET && first.is_none() {
                first = Some((file.clone(), text[..whole.start()].matches('\n').count() + 1));
            }
        }
    }
    let (file, line) = first?;
    Some(Finding {
        code: "W_PARTICLES_BUDGET",
        file,
        line,
        message: format!("{calls} particle effects add up to {total} particles, above the budget of {PARTICLES_BUDGET} per scene"),
        fix: format!("lower `count` or drop a layer so the scene stays at or under {PARTICLES_BUDGET} particles in total"),
    })
}

#[derive(Debug, Clone, PartialEq)]
struct Finding {
    code: &'static str,
    file: String,
    line: usize,
    message: String,
    fix: String,
}

fn skipped(file: &str, why: String) -> Finding {
    Finding {
        code: "W_LINT_SKIPPED",
        file: file.to_string(),
        line: 1,
        message: format!("animation lint skipped: {why}"),
        fix: "split the scene or its scripts into smaller files to get animation findings".into(),
    }
}

impl Finding {
    fn issue(self, scene: &str) -> Issue {
        Issue { code: self.code, message: format!("scene '{scene}' {}:{}: {}", self.file, self.line, self.message), fix: self.fix }
    }
}
