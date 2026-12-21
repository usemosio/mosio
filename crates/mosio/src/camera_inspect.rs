//! Camera readability checks for `mosio inspect`: does a viewer get to read what the camera points at? A scene with an
//! `application/mosio-camera` block is solved by the page runtime at a run of frame times (`__mosio._cameraSample`, the
//! same solver a render uses, a pure function of the frame time); this module judges those samples and the plan
//! (`__mosio._cameraPlan`) and reports warnings with the shot, the time range and a numeric fix. Everything here is pure,
//! so it is unit-tested without a browser.
//!
//! - `W_CAMERA_READ_TIME`: a hold shows text for less than `max(0.8 s, characters / 15)`.
//! - `W_CAMERA_TEXT_CUT`: text inside the target is not fully inside the frame during its hold.
//! - `W_CAMERA_MOVE_SPEED`: the camera zooms or pans faster than the provisional caps while readable text is on screen.
//! - `W_CAMERA_MOTION_BEHIND_TEXT`: layers moving relative to text cover more than 10% of the central field.
//! - `W_CAMERA_SHAKE`: a shake longer than 0.6 s, or more than 2 shakes within 5 s.
//! - `W_CAMERA_EMPTY_EDGES`: the frame shows past the edge of the stage.
//! - `W_CAMERA_SAFE_ZONE`: in a 9:16 film, target text sits inside the platform UI bands during a hold.
//! - `W_CAMERA_SKIPPED`: the camera pass itself failed for a scene (the beat checks are unaffected).
//!
//! The move-speed caps, the central field and the safe bands are provisional: they are named constants below and will be
//! tuned from measurements on real projects (docs/CLI.md "Camera checks").

use serde::Deserialize;
use serde_json::{Value, json};

/// Every code this module can emit (documented in docs/CLI.md and docs/TROUBLESHOOTING.md; the tests check both).
#[cfg(test)]
pub const CODES: &[&str] = &[
    "W_CAMERA_READ_TIME",
    "W_CAMERA_TEXT_CUT",
    "W_CAMERA_MOVE_SPEED",
    "W_CAMERA_MOTION_BEHIND_TEXT",
    "W_CAMERA_SHAKE",
    "W_CAMERA_EMPTY_EDGES",
    "W_CAMERA_SAFE_ZONE",
    "W_CAMERA_SKIPPED",
];

/// A hold shows its text for at least `max(READ_MIN_S, characters / READ_CHARS_PER_S)` seconds (the rule `hold: "auto"`
/// uses; subtitle reading speed is 12 to 17 characters per second).
pub const READ_MIN_S: f64 = 0.8;
pub const READ_CHARS_PER_S: f64 = 15.0;
/// PROVISIONAL cap on the zoom rate while readable text is on screen, in octaves (doublings of the zoom) per second.
pub const ZOOM_MAX_OCTAVES_PER_S: f64 = 3.0;
/// PROVISIONAL cap on the pan speed while readable text is on screen, in frame widths per second.
pub const PAN_MAX_WIDTHS_PER_S: f64 = 1.5;
/// Text counts as readable on screen when it is at least this opaque, at least this many on-screen px tall (font size
/// times zoom) and at least half inside the frame.
pub const READABLE_MIN_OPACITY: f64 = 0.5;
pub const READABLE_MIN_PX: f64 = 12.0;
/// The central field is the middle `CENTRAL_FIELD` of the frame on both axes; layers that move relative to text may
/// cover at most `BEHIND_MAX_FRACTION` of it.
pub const CENTRAL_FIELD: f64 = 0.6;
pub const BEHIND_MAX_FRACTION: f64 = 0.10;
/// A layer moves relative to the text when it shifts more than this many frame widths per second against it.
pub const REL_SPEED_MIN_WIDTHS_PER_S: f64 = 0.02;
/// Shake: one shake runs at most this long, and at most `SHAKE_MAX_COUNT` start within any `SHAKE_WINDOW_S`.
pub const SHAKE_MAX_S: f64 = 0.6;
pub const SHAKE_MAX_COUNT: usize = 2;
pub const SHAKE_WINDOW_S: f64 = 5.0;
/// Frame edge: text may be this many px past it, and the frame may show this many px past the stage, before it is reported.
pub const CUT_TOL_PX: f64 = 1.5;
pub const EDGE_TOL_PX: f64 = 1.0;
/// A cut-text or safe-zone condition must last this long (seconds) to be reported: an overshoot blip is not a defect.
pub const MIN_RUN_S: f64 = 0.1;
/// 9:16 safe bands, in px of a 1920 px tall frame (the numbers of the camera skill), scaled to the frame height.
pub const SAFE_TOP_PX: f64 = 250.0;
pub const SAFE_BOTTOM_PX: f64 = 400.0;
/// At most this many frames are solved per scene.
pub const MAX_SAMPLES: u32 = 600;

#[derive(Debug, Clone, Deserialize)]
pub struct Plan {
    pub w: f64,
    pub h: f64,
    pub sw: f64,
    pub sh: f64,
    pub end: f64,
    pub mains: Vec<Main>,
    pub holds: Vec<Hold>,
    pub shakes: Vec<Overlay>,
    pub parallax: Vec<Overlay>,
    #[serde(default)]
    pub handheld: Vec<Overlay>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Main {
    pub index: usize,
    pub kind: String,
    pub at: f64,
    pub dur: f64,
    pub confine: bool,
    pub fit: Option<f64>,
    pub offset: [f64; 2],
    pub stops: Option<Vec<Stop>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Stop {
    pub start: f64,
    #[serde(rename = "move")]
    pub mv: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Hold {
    pub shot: usize,
    pub stop: Option<usize>,
    pub from: f64,
    /// `None`: until the next shot, or the end of the scene
    pub to: Option<f64>,
    pub ids: Vec<String>,
    pub chars: u32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Overlay {
    pub index: usize,
    pub at: f64,
    /// `None`: runs to the end of the scene
    pub dur: Option<f64>,
    #[serde(default)]
    pub strength: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Text {
    pub id: String,
    pub inside: Vec<String>,
    /// stage px: x, y, width, height
    pub r: [f64; 4],
    pub fs: f64,
    pub op: f64,
    pub depth: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Layer {
    pub r: [f64; 4],
    pub depth: f64,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Par {
    pub k: f64,
    pub dx: f64,
    pub dy: f64,
}

/// The solved camera and the measured text at one frame time.
#[derive(Debug, Clone, Deserialize)]
pub struct Sample {
    pub t: f64,
    pub z: f64,
    pub cx: f64,
    pub cy: f64,
    pub yaw: f64,
    pub pitch: f64,
    pub sx: f64,
    pub sy: f64,
    pub rot: f64,
    pub par: Option<Par>,
    pub texts: Vec<Text>,
    pub layers: Vec<Layer>,
}

/// Frame times to solve for a scene of `frames` frames: every frame (or every n-th when the span is longer than
/// [`MAX_SAMPLES`] frames) from the start to the end of the camera and of its last hold, plus the last frame of that span.
pub fn sample_frames(plan: &Plan, frames: u32, fps: f64) -> Vec<u32> {
    let fin = |a: f64, d: Option<f64>| a + d.unwrap_or(0.0);
    let mut end = plan.end;
    // a hold is judged to its end (the next shot, or the end of the scene)
    for h in &plan.holds {
        end = end.max(h.to.unwrap_or(f64::INFINITY));
    }
    for o in plan.shakes.iter().chain(&plan.parallax).chain(&plan.handheld) {
        end = end.max(fin(o.at, o.dur));
    }
    let last = if end.is_finite() { ((end * fps).ceil() as u32).saturating_add(1) } else { u32::MAX }.min(frames.saturating_sub(1));
    let step = (last + 1).div_ceil(MAX_SAMPLES).max(1);
    let mut v: Vec<u32> = (0..=last).step_by(step as usize).collect();
    if v.last() != Some(&last) {
        v.push(last);
    }
    v
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn ceil2(v: f64) -> f64 {
    // a tiny allowance so a value that is 1.0000000001 by float error does not round up to 1.01
    (v * 100.0 - 1e-6).ceil() / 100.0
}

/// Screen box (x0, y0, x1, y1) of a stage rect `r` under the sample's camera.
fn screen(s: &Sample, r: [f64; 4], w: f64, h: f64) -> (f64, f64, f64, f64) {
    let sx = |x: f64| s.z * (x - s.cx) + w / 2.0 + s.sx;
    let sy = |y: f64| s.z * (y - s.cy) + h / 2.0 + s.sy;
    (sx(r[0]), sy(r[1]), sx(r[0] + r[2]), sy(r[1] + r[3]))
}

fn flat(s: &Sample) -> bool {
    s.yaw == 0.0 && s.pitch == 0.0
}

/// Text that is on screen and big and opaque enough to be read.
fn readable(s: &Sample, t: &Text, w: f64, h: f64) -> bool {
    if !flat(s) || t.op < READABLE_MIN_OPACITY || t.fs * s.z < READABLE_MIN_PX {
        return false;
    }
    let (x0, y0, x1, y1) = screen(s, t.r, w, h);
    let (ix, iy) = ((x1.min(w) - x0.max(0.0)).max(0.0), (y1.min(h) - y0.max(0.0)).max(0.0));
    let area = (x1 - x0) * (y1 - y0);
    area > 0.0 && ix * iy >= 0.5 * area
}

/// Runs of consecutive indices where `bad[i]`, as inclusive (first, last).
fn runs(bad: &[bool]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < bad.len() {
        if bad[i] {
            let a = i;
            while i + 1 < bad.len() && bad[i + 1] {
                i += 1;
            }
            out.push((a, i));
        }
        i += 1;
    }
    out
}

/// The main shot running at `t`.
fn main_at(plan: &Plan, t: f64) -> Option<&Main> {
    plan.mains.iter().rev().find(|m| m.at <= t + 1e-9 && t <= m.at + m.dur + 1e-9)
}

struct Ctx<'a> {
    scene: &'a str,
    fps: f64,
    plan: &'a Plan,
}

impl Ctx<'_> {
    /// One finding. `range` is the time span in seconds, `shot` the camera shot's index in the block.
    #[expect(clippy::too_many_arguments, reason = "one flat constructor for the finding's fixed fields keeps every call site readable")]
    fn finding(
        &self,
        code: &str,
        shot: Option<usize>,
        range: (f64, f64),
        id: Option<&str>,
        detail: String,
        fix: String,
        opts: Vec<Value>,
        extra: Value,
    ) -> Value {
        let kind = shot.and_then(|i| self.plan.mains.iter().find(|m| m.index == i)).map(|m| m.kind.clone());
        let mut f = json!({ "code": code, "severity": "warning", "scene": self.scene, "shot": shot, "shot_kind": kind,
            "frame": (range.0 * self.fps).round() as i64, "time_s": round2(range.0), "range_s": [round2(range.0), round2(range.1)],
            "detail": detail, "fix": fix, "fix_options": opts });
        if let Some(id) = id {
            f["id"] = json!(id);
        }
        if let (Some(o), Some(e)) = (f.as_object_mut(), extra.as_object()) {
            for (k, v) in e {
                o.insert(k.clone(), v.clone());
            }
        }
        f
    }
}

/// All camera findings of one scene. `samples` are the solved frames in time order, `scene_s` the scene's length in
/// seconds, `last` whether it is the last scene of the film (a hold that runs to the end of the film is the end card).
pub fn analyze(scene: &str, plan: &Plan, samples: &[Sample], fps: f64, scene_s: f64, last: bool) -> Vec<Value> {
    let cx = Ctx { scene, fps, plan };
    let mut out = Vec::new();
    out.extend(read_time(&cx, scene_s, last));
    out.extend(text_cut(&cx, samples, scene_s));
    out.extend(safe_zone(&cx, samples, scene_s));
    out.extend(move_speed(&cx, samples));
    out.extend(motion_behind(&cx, samples));
    out.extend(shake(&cx));
    out.extend(empty_edges(&cx, samples));
    out
}

/// Hold windows clipped to the scene: (hold, from, to).
fn windows<'a>(cx: &'a Ctx, scene_s: f64) -> impl Iterator<Item = (&'a Hold, f64, f64)> {
    cx.plan.holds.iter().map(move |h| (h, h.from, h.to.unwrap_or(scene_s).min(scene_s)))
}

fn read_time(cx: &Ctx, scene_s: f64, last: bool) -> Vec<Value> {
    let mut out = Vec::new();
    for (h, from, to) in windows(cx, scene_s) {
        if h.chars == 0 || (h.to.is_none() && last) {
            continue;
        }
        let need = READ_MIN_S.max(f64::from(h.chars) / READ_CHARS_PER_S);
        let have = (to - from).max(0.0);
        if have + 1e-3 >= need {
            continue;
        }
        let target = h.ids.join(", ");
        let (fix, opts) = match h.stop {
            Some(k) => (
                format!(
                    "hold stop {} of shot #{} for {} s (now {} s): set `hold` for that stop to {}",
                    k + 1,
                    h.shot,
                    ceil2(need),
                    round2(have),
                    ceil2(need)
                ),
                vec![
                    json!({ "action": "set", "shot": h.shot, "stop": k, "property": "hold", "from": round2(have), "to": ceil2(need), "unit": "s" }),
                ],
            ),
            None => {
                let next = round2(from + ceil2(need));
                (
                    format!(
                        "keep the camera on {target} for {} s (now {} s): start the next shot (or end the scene) at {next} s or later, or cut the text to {} characters",
                        ceil2(need),
                        round2(have),
                        (have * READ_CHARS_PER_S).floor().max(0.0)
                    ),
                    vec![
                        json!({ "action": "hold", "shot": h.shot, "min_s": ceil2(need), "from_s": round2(have), "until_s": next }),
                        json!({ "action": "cut_chars", "from_chars": h.chars, "to_chars": (have * READ_CHARS_PER_S).floor().max(0.0) }),
                    ],
                )
            }
        };
        out.push(cx.finding(
            "W_CAMERA_READ_TIME",
            Some(h.shot),
            (from, to.max(from)),
            h.ids.first().map(String::as_str),
            format!("{} characters in {target} are framed for {} s; reading them needs at least {} s", h.chars, round2(have), round2(need)),
            fix,
            opts,
            json!({ "chars": h.chars, "hold_s": round2(have), "needed_s": round2(need), "stop": h.stop }),
        ));
    }
    out
}

/// Samples inside a hold with the text of its targets that is visible: (sample index, texts).
fn hold_texts<'a>(samples: &'a [Sample], h: &Hold, from: f64, to: f64) -> Vec<(usize, Vec<&'a Text>)> {
    samples
        .iter()
        .enumerate()
        .filter(|(_, s)| s.t >= from - 1e-9 && s.t <= to + 1e-9 && flat(s))
        .map(|(i, s)| (i, s.texts.iter().filter(|t| t.op > 0.05 && t.inside.iter().any(|x| h.ids.contains(x))).collect::<Vec<_>>()))
        .filter(|(_, v)| !v.is_empty())
        .collect()
}

/// Union of the screen boxes of `texts`.
fn union(s: &Sample, texts: &[&Text], w: f64, h: f64) -> (f64, f64, f64, f64) {
    let mut u = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for t in texts {
        let b = screen(s, t.r, w, h);
        u = (u.0.min(b.0), u.1.min(b.1), u.2.max(b.2), u.3.max(b.3));
    }
    u
}

/// Runs of a condition over the hold's samples that last at least [`MIN_RUN_S`]: (first, last) positions in `items`.
fn long_runs(items: &[(usize, Vec<&Text>)], samples: &[Sample], bad: &[bool]) -> Vec<(usize, usize)> {
    runs(bad).into_iter().filter(|&(a, b)| samples[items[b].0].t - samples[items[a].0].t >= MIN_RUN_S - 1e-9).collect()
}

fn text_cut(cx: &Ctx, samples: &[Sample], scene_s: f64) -> Vec<Value> {
    let (w, h) = (cx.plan.w, cx.plan.h);
    let mut out = Vec::new();
    for (hold, from, to) in windows(cx, scene_s) {
        let items = hold_texts(samples, hold, from, to);
        let over: Vec<f64> = items
            .iter()
            .map(|(i, ts)| {
                let u = union(&samples[*i], ts, w, h);
                (-u.0).max(-u.1).max(u.2 - w).max(u.3 - h)
            })
            .collect();
        let bad: Vec<bool> = over.iter().map(|&o| o > CUT_TOL_PX).collect();
        let rs = long_runs(&items, samples, &bad);
        let Some(&(a, b)) = rs.first() else { continue };
        let worst = (a..=b).max_by(|&x, &y| over[x].total_cmp(&over[y])).unwrap_or(a);
        let (si, ts) = (&items[worst].0, &items[worst].1);
        let s = &samples[*si];
        // the zoom at which the text box, centred on the camera, fits with 2% air: the box's farthest stage-px distance from the view centre
        let (mut dx, mut dy) = (1e-9_f64, 1e-9_f64);
        for t in ts {
            dx = dx.max((t.r[0] - s.cx).abs()).max((t.r[0] + t.r[2] - s.cx).abs());
            dy = dy.max((t.r[1] - s.cy).abs()).max((t.r[1] + t.r[3] - s.cy).abs());
        }
        let z_fit = ((0.98 * w / 2.0) / dx).min((0.98 * h / 2.0) / dy);
        let mk = cx.plan.mains.iter().find(|m| m.index == hold.shot);
        let (fix, opts) = match mk.and_then(|m| m.fit) {
            Some(fit) if z_fit < s.z => {
                let to_fit = (fit * z_fit / s.z * 100.0).floor() / 100.0;
                (
                    format!(
                        "lower `fit` of shot #{} from {fit} to {to_fit} (zoom {}x to {}x) so the text fits, or move the text inwards from the stage edge",
                        hold.shot,
                        round2(s.z),
                        round2(z_fit)
                    ),
                    vec![json!({ "action": "set", "shot": hold.shot, "property": "fit", "from": fit, "to": to_fit })],
                )
            }
            _ => (
                format!(
                    "zoom out to {}x or less (now {}x) or move the text inwards from the stage edge (the confiner keeps the frame inside the stage, so a target at the edge cannot be centred)",
                    round2(z_fit.min(s.z)),
                    round2(s.z)
                ),
                vec![json!({ "action": "set", "shot": hold.shot, "property": "zoom", "from": round2(s.z), "to": round2(z_fit.min(s.z)) })],
            ),
        };
        let id = ts.iter().find(|t| over_of(s, t, w, h) > CUT_TOL_PX).map_or(ts[0].id.as_str(), |t| t.id.as_str());
        out.push(cx.finding(
            "W_CAMERA_TEXT_CUT",
            Some(hold.shot),
            (samples[items[a].0].t, samples[items[b].0].t),
            Some(id),
            format!("text of {} reaches {} px past the frame during the hold", hold.ids.join(", "), round2(over[worst])),
            fix,
            opts,
            json!({ "overflow_px": round2(over[worst]), "runs": rs.len(), "stop": hold.stop }),
        ));
    }
    out
}

fn over_of(s: &Sample, t: &Text, w: f64, h: f64) -> f64 {
    let b = screen(s, t.r, w, h);
    (-b.0).max(-b.1).max(b.2 - w).max(b.3 - h)
}

/// 9:16 frame (the platform safe bands apply).
fn is_vertical(w: f64, h: f64) -> bool {
    h > 0.0 && (w / h - 9.0 / 16.0).abs() < 0.01
}

fn safe_zone(cx: &Ctx, samples: &[Sample], scene_s: f64) -> Vec<Value> {
    let (w, h) = (cx.plan.w, cx.plan.h);
    if !is_vertical(w, h) {
        return Vec::new();
    }
    let (top, bottom) = (SAFE_TOP_PX * h / 1920.0, h - SAFE_BOTTOM_PX * h / 1920.0);
    let mut out = Vec::new();
    for (hold, from, to) in windows(cx, scene_s) {
        let items = hold_texts(samples, hold, from, to);
        // how far the text union reaches into the top band (+) and the bottom band (+)
        let into: Vec<(f64, f64)> = items
            .iter()
            .map(|(i, ts)| {
                let u = union(&samples[*i], ts, w, h);
                ((top - u.1).max(0.0), (u.3 - bottom).max(0.0))
            })
            .collect();
        let bad: Vec<bool> = into.iter().map(|&(a, b)| a > CUT_TOL_PX || b > CUT_TOL_PX).collect();
        let rs = long_runs(&items, samples, &bad);
        let Some(&(a, b)) = rs.first() else { continue };
        let worst = (a..=b).max_by(|&x, &y| (into[x].0 + into[x].1).total_cmp(&(into[y].0 + into[y].1))).unwrap_or(a);
        let (t_in, b_in) = into[worst];
        let mk = cx.plan.mains.iter().find(|m| m.index == hold.shot);
        let cur = mk.map_or(0.0, |m| m.offset[1]);
        let (fix, opts) = if t_in > 0.0 && b_in > 0.0 {
            let s = &samples[items[worst].0];
            let u = union(s, &items[worst].1, w, h);
            let band = bottom - top;
            let scale = (band / (u.3 - u.1)).min(1.0);
            let fit = mk.and_then(|m| m.fit);
            let to_fit = fit.map(|f| (f * scale * 100.0).floor() / 100.0);
            (
                format!(
                    "the text is {} px tall but the safe band is {} px: zoom out by {}%{}",
                    round2(u.3 - u.1),
                    round2(band),
                    round2((1.0 - scale) * 100.0),
                    to_fit.map_or(String::new(), |t| format!(" (`fit` {} to {t})", fit.unwrap_or(0.0)))
                ),
                vec![json!({ "action": "set", "shot": hold.shot, "property": "fit", "from": fit, "to": to_fit })],
            )
        } else {
            let d = if t_in > 0.0 { t_in } else { -b_in };
            let to = round2(cur + d);
            (
                format!(
                    "move the framed text {} px {} the platform band: set `offset` of shot #{} to [{}, {}] (now [{}, {}])",
                    ceil2(d.abs()),
                    if d > 0.0 { "down, below" } else { "up, above" },
                    hold.shot,
                    round2(mk.map_or(0.0, |m| m.offset[0])),
                    to,
                    round2(mk.map_or(0.0, |m| m.offset[0])),
                    round2(cur)
                ),
                vec![
                    json!({ "action": "set", "shot": hold.shot, "property": "offset", "from": [mk.map_or(0.0, |m| m.offset[0]), round2(cur)], "to": [mk.map_or(0.0, |m| m.offset[0]), to] }),
                ],
            )
        };
        let id = items[worst].1.first().map(|t| t.id.as_str());
        out.push(cx.finding(
            "W_CAMERA_SAFE_ZONE",
            Some(hold.shot),
            (samples[items[a].0].t, samples[items[b].0].t),
            id,
            format!("target text sits {} px inside the platform UI band (safe zone: {} px from the top, {} px from the bottom of a {} px frame)", round2(t_in.max(b_in)), round2(top), round2(h - bottom), h),
            fix,
            opts,
            json!({ "into_top_px": round2(t_in), "into_bottom_px": round2(b_in), "safe_top_px": round2(top), "safe_bottom_px": round2(bottom), "stop": hold.stop }),
        ));
    }
    out
}

fn move_speed(cx: &Ctx, samples: &[Sample]) -> Vec<Value> {
    let (w, h) = (cx.plan.w, cx.plan.h);
    let n = samples.len();
    if n < 2 {
        return Vec::new();
    }
    // per interval i-1 -> i: zoom (octaves/s), pan (frame widths/s), and whether readable text is on screen and the shot is not a whip
    let mut zoom = vec![0.0; n];
    let mut pan = vec![0.0; n];
    let mut live = vec![false; n];
    for i in 1..n {
        let (a, b) = (&samples[i - 1], &samples[i]);
        let dt = b.t - a.t;
        if dt <= 0.0 || !flat(a) || !flat(b) {
            continue;
        }
        zoom[i] = (b.z / a.z).ln().abs() / std::f64::consts::LN_2 / dt;
        pan[i] = (b.cx - a.cx).hypot(b.cy - a.cy) * (a.z + b.z) / 2.0 / w / dt;
        let whip = main_at(cx.plan, b.t).is_some_and(|m| m.kind == "whip");
        live[i] = !whip && (b.texts.iter().any(|t| readable(b, t, w, h)) || a.texts.iter().any(|t| readable(a, t, w, h)));
    }
    let mut out = Vec::new();
    for (name, v, cap, unit) in
        [("zoom", &zoom, ZOOM_MAX_OCTAVES_PER_S, "octaves/s"), ("pan", &pan, PAN_MAX_WIDTHS_PER_S, "frame widths/s")]
    {
        let bad: Vec<bool> = (0..n).map(|i| live[i] && v[i] > cap).collect();
        for (a, b) in runs(&bad) {
            let (t0, t1) = (samples[a - 1].t, samples[b].t);
            let peak = (a..=b).map(|i| v[i]).fold(0.0, f64::max);
            let shot = main_at(cx.plan, samples[a].t).map(|m| (m.index, m));
            let k = peak / cap;
            let (fix, opts) = match shot {
                Some((i, m)) => match m
                    .stops
                    .as_ref()
                    .and_then(|st| st.iter().position(|s| samples[a].t >= s.start - 1e-9 && samples[a].t <= s.start + s.mv + 1e-9))
                {
                    Some(si) => {
                        let mv = m.stops.as_ref().map_or(0.0, |s| s[si].mv);
                        (
                            format!(
                                "slow the {name}: lengthen the move into stop {} of shot #{i} from {} s to {} s (peak {} {unit}, provisional cap {cap})",
                                si + 1,
                                round2(mv),
                                ceil2(mv * k),
                                round2(peak)
                            ),
                            vec![
                                json!({ "action": "set", "shot": i, "stop": si, "property": "move", "from": round2(mv), "to": ceil2(mv * k), "unit": "s" }),
                            ],
                        )
                    }
                    None => (
                        format!(
                            "slow the {name}: lengthen shot #{i} from {} s to {} s (peak {} {unit}, provisional cap {cap})",
                            round2(m.dur),
                            ceil2(m.dur * k),
                            round2(peak)
                        ),
                        vec![
                            json!({ "action": "set", "shot": i, "property": "dur", "from": round2(m.dur), "to": ceil2(m.dur * k), "unit": "s" }),
                        ],
                    ),
                },
                None => (
                    format!(
                        "slow the {name} (peak {} {unit}, provisional cap {cap}): lower `damping` or lengthen the shot by {}%",
                        round2(peak),
                        round2((k - 1.0) * 100.0)
                    ),
                    vec![],
                ),
            };
            let id = samples[b].texts.iter().find(|t| readable(&samples[b], t, w, h)).map(|t| t.id.as_str());
            out.push(cx.finding(
                "W_CAMERA_MOVE_SPEED",
                shot.map(|s| s.0),
                (t0, t1),
                id,
                format!(
                    "the camera {} at up to {} {unit} while readable text is on screen (provisional cap {cap})",
                    if name == "zoom" { "zooms" } else { "pans" },
                    round2(peak)
                ),
                fix,
                opts,
                json!({ "metric": name, "peak": round2(peak), "cap": cap, "unit": unit }),
            ));
        }
    }
    out
}

fn motion_behind(cx: &Ctx, samples: &[Sample]) -> Vec<Value> {
    let (w, h) = (cx.plan.w, cx.plan.h);
    let n = samples.len();
    let mut frac = vec![0.0; n];
    let mut who: Vec<Option<&str>> = vec![None; n];
    let mut rel = vec![0.0_f64; n];
    for i in 1..n {
        let (a, b) = (&samples[i - 1], &samples[i]);
        let (Some(pa), Some(pb)) = (a.par, b.par) else { continue };
        let dt = b.t - a.t;
        if dt <= 0.0 || !flat(a) || !flat(b) {
            continue;
        }
        let (x0, y0, x1, y1) = (
            (1.0 - CENTRAL_FIELD) / 2.0 * w,
            (1.0 - CENTRAL_FIELD) / 2.0 * h,
            (1.0 + CENTRAL_FIELD) / 2.0 * w,
            (1.0 + CENTRAL_FIELD) / 2.0 * h,
        );
        for t in b.texts.iter().filter(|t| readable(b, t, w, h)) {
            let mut moving: Vec<(f64, f64, f64, f64)> = Vec::new();
            let mut fastest = 0.0_f64;
            for l in b.layers.iter().filter(|l| (l.depth - t.depth).abs() > 1e-9) {
                let d = l.depth - t.depth;
                // screen offset of the layer against the text, now and one sample ago: z * d * k * (cx - W/2, cy - H/2)
                let (ox, oy) = (b.z * d * pb.k * pb.dx - a.z * d * pa.k * pa.dx, b.z * d * pb.k * pb.dy - a.z * d * pa.k * pa.dy);
                let speed = ox.hypot(oy) / dt;
                if speed > REL_SPEED_MIN_WIDTHS_PER_S * w {
                    fastest = fastest.max(speed);
                    let r = screen(b, l.r, w, h);
                    moving.push(r);
                }
            }
            if moving.is_empty() {
                continue;
            }
            const G: usize = 24;
            let mut hit = 0;
            for gy in 0..G {
                for gx in 0..G {
                    let (px, py) = (x0 + (gx as f64 + 0.5) / G as f64 * (x1 - x0), y0 + (gy as f64 + 0.5) / G as f64 * (y1 - y0));
                    if moving.iter().any(|r| px >= r.0 && px <= r.2 && py >= r.1 && py <= r.3) {
                        hit += 1;
                    }
                }
            }
            let f = f64::from(hit) / (G * G) as f64;
            if f > frac[i] {
                frac[i] = f;
                who[i] = Some(t.id.as_str());
                rel[i] = fastest;
            }
        }
    }
    let bad: Vec<bool> = frac.iter().map(|&f| f > BEHIND_MAX_FRACTION).collect();
    let mut out = Vec::new();
    for (a, b) in runs(&bad) {
        let peak = (a..=b).max_by(|&x, &y| frac[x].total_cmp(&frac[y])).unwrap_or(a);
        let par = cx.plan.parallax.iter().find(|p| p.at <= samples[a].t + 1e-9 && p.dur.is_none_or(|d| samples[a].t <= p.at + d + 1e-9));
        let k = (REL_SPEED_MIN_WIDTHS_PER_S * w / rel[peak].max(1e-9)).min(1.0);
        let (fix, opts) = match par {
            Some(p) => {
                let to = round2(p.strength * k * 0.9);
                (
                    format!(
                        "put the text on the same `data-mosio-depth` as the layers behind it, or lower `strength` of parallax shot #{} from {} to {to} (relative speed under {} frame widths/s), or end the parallax before the text is read",
                        p.index, p.strength, REL_SPEED_MIN_WIDTHS_PER_S
                    ),
                    vec![json!({ "action": "set", "shot": p.index, "property": "strength", "from": p.strength, "to": to })],
                )
            }
            None => (
                "put the text on the same `data-mosio-depth` as the layers behind it, or end the parallax before the text is read"
                    .to_string(),
                vec![],
            ),
        };
        out.push(cx.finding(
            "W_CAMERA_MOTION_BEHIND_TEXT",
            par.map(|p| p.index),
            (samples[a - 1].t, samples[b].t),
            who[peak],
            format!("layers moving against the text cover {}% of the central field behind it (limit {}%)", round2(frac[peak] * 100.0), BEHIND_MAX_FRACTION * 100.0),
            fix,
            opts,
            json!({ "moving_area_pct": round2(frac[peak] * 100.0), "limit_pct": BEHIND_MAX_FRACTION * 100.0, "relative_speed_px_s": round2(rel[peak]) }),
        ));
    }
    out
}

fn shake(cx: &Ctx) -> Vec<Value> {
    let mut out = Vec::new();
    let mut sh: Vec<&Overlay> = cx.plan.shakes.iter().collect();
    sh.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.index.cmp(&b.index)));
    for o in &sh {
        let d = o.dur.unwrap_or(0.0);
        if d > SHAKE_MAX_S + 1e-9 {
            out.push(cx.finding(
                "W_CAMERA_SHAKE",
                Some(o.index),
                (o.at, o.at + d),
                None,
                format!(
                    "shake #{} runs {} s; a hit longer than {SHAKE_MAX_S} s reads as a mistake and makes text unreadable",
                    o.index,
                    round2(d)
                ),
                format!("shorten shake #{} from {} s to {SHAKE_MAX_S} s: set `dur` to {SHAKE_MAX_S}", o.index, round2(d)),
                vec![json!({ "action": "set", "shot": o.index, "property": "dur", "from": round2(d), "to": SHAKE_MAX_S, "unit": "s" })],
                json!({ "reason": "long", "dur_s": round2(d), "max_s": SHAKE_MAX_S }),
            ));
        }
    }
    let mut i = 0;
    while i < sh.len() {
        let inside: Vec<&&Overlay> = sh[i..].iter().take_while(|o| o.at < sh[i].at + SHAKE_WINDOW_S - 1e-9).collect();
        if inside.len() > SHAKE_MAX_COUNT {
            let keep: Vec<usize> = inside.iter().take(SHAKE_MAX_COUNT).map(|o| o.index).collect();
            let drop: Vec<usize> = inside.iter().skip(SHAKE_MAX_COUNT).map(|o| o.index).collect();
            let move_to = round2(sh[i].at + SHAKE_WINDOW_S);
            let last = inside[inside.len() - 1];
            out.push(cx.finding(
                "W_CAMERA_SHAKE",
                Some(sh[i].index),
                (sh[i].at, last.at + last.dur.unwrap_or(0.0)),
                None,
                format!(
                    "{} shakes start within {SHAKE_WINDOW_S} s (shots {}); more than {SHAKE_MAX_COUNT} reads as a mistake",
                    inside.len(),
                    inside.iter().map(|o| format!("#{}", o.index)).collect::<Vec<_>>().join(", ")
                ),
                format!(
                    "keep shakes #{} and drop #{}, or move #{} to {move_to} s or later",
                    keep.iter().map(ToString::to_string).collect::<Vec<_>>().join(", #"),
                    drop.iter().map(ToString::to_string).collect::<Vec<_>>().join(", #"),
                    drop[0]
                ),
                vec![
                    json!({ "action": "remove", "shots": drop }),
                    json!({ "action": "set", "shot": drop[0], "property": "at", "to": move_to, "unit": "s" }),
                ],
                json!({ "reason": "repeated", "count": inside.len(), "window_s": SHAKE_WINDOW_S, "max_count": SHAKE_MAX_COUNT }),
            ));
            i += inside.len();
        } else {
            i += 1;
        }
    }
    out
}

fn empty_edges(cx: &Ctx, samples: &[Sample]) -> Vec<Value> {
    let (w, h, sw, sh) = (cx.plan.w, cx.plan.h, cx.plan.sw, cx.plan.sh);
    // screen px by which the frame shows past the stage (rotation of a shake counted at the frame corner)
    let breach: Vec<f64> = samples
        .iter()
        .map(|s| {
            if !flat(s) {
                return 0.0;
            }
            let rot = s.rot.to_radians().abs().sin() * w.hypot(h) / 2.0;
            let (hw, hh) = (w / (2.0 * s.z), h / (2.0 * s.z));
            let (dx, dy, m) = (s.sx / s.z, s.sy / s.z, rot / s.z);
            let b = (hw - s.cx + dx + m).max(s.cx + hw - dx + m - sw).max(hh - s.cy + dy + m).max(s.cy + hh - dy + m - sh);
            (b * s.z).max(0.0)
        })
        .collect();
    let bad: Vec<bool> = breach.iter().map(|&b| b > EDGE_TOL_PX).collect();
    let mut out = Vec::new();
    for (a, b) in runs(&bad) {
        let worst = (a..=b).max_by(|&x, &y| breach[x].total_cmp(&breach[y])).unwrap_or(a);
        let s = &samples[worst];
        let m = main_at(cx.plan, samples[a].t);
        let shaking = cx
            .plan
            .shakes
            .iter()
            .chain(&cx.plan.handheld)
            .any(|o| samples[a].t >= o.at - 1e-9 && o.dur.is_none_or(|d| samples[a].t <= o.at + d + 1e-9));
        let need = s.z * w / (w - 2.0 * breach[worst]).max(w * 0.1);
        let (fix, opts, why) = match m {
            Some(m) if !m.confine => (
                format!(
                    "the confiner is off for shot #{}: set `confine` to true (the frame then never leaves the stage), or keep the target at least {} px from the stage edge",
                    m.index,
                    ceil2(breach[worst] / s.z)
                ),
                vec![json!({ "action": "set", "shot": m.index, "property": "confine", "from": false, "to": true })],
                "confiner off",
            ),
            _ if shaking => (
                format!(
                    "the shake pushes the frame {} px past the stage: keep the zoom at {}x or more while it runs (now {}x), or lower its `amp`",
                    round2(breach[worst]),
                    ceil2(need),
                    round2(s.z)
                ),
                vec![json!({ "action": "set", "property": "zoom", "from": round2(s.z), "to": ceil2(need) })],
                "shake",
            ),
            _ => (
                format!(
                    "the frame shows {} px past the stage: zoom in to {}x or more (now {}x), or enlarge `stage` / the artwork by {} px per side",
                    round2(breach[worst]),
                    ceil2(need),
                    round2(s.z),
                    ceil2(breach[worst] / s.z)
                ),
                vec![json!({ "action": "set", "property": "zoom", "from": round2(s.z), "to": ceil2(need) })],
                "overshoot or stage too small",
            ),
        };
        out.push(cx.finding(
            "W_CAMERA_EMPTY_EDGES",
            m.map(|m| m.index),
            (samples[a].t, samples[b].t),
            None,
            format!("the frame shows {} px beyond the edge of the stage ({why}), so the page background is visible", round2(breach[worst])),
            fix,
            opts,
            json!({ "breach_px": round2(breach[worst]), "cause": why }),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: f64 = 1920.0;
    const H: f64 = 1080.0;

    fn plan(holds: Vec<Hold>, mains: Vec<Main>) -> Plan {
        Plan { w: W, h: H, sw: W, sh: H, end: 10.0, mains, holds, shakes: vec![], parallax: vec![], handheld: vec![] }
    }

    fn shot(index: usize, kind: &str, at: f64, dur: f64) -> Main {
        Main { index, kind: kind.into(), at, dur, confine: true, fit: Some(0.8), offset: [0.0, 0.0], stops: None }
    }

    fn hold(shot: usize, from: f64, to: Option<f64>, chars: u32) -> Hold {
        Hold { shot, stop: None, from, to, ids: vec!["t".into()], chars }
    }

    fn text(r: [f64; 4]) -> Text {
        Text { id: "t".into(), inside: vec!["t".into()], r, fs: 40.0, op: 1.0, depth: 0.0 }
    }

    fn sample(t: f64, z: f64, cx: f64, cy: f64, texts: Vec<Text>) -> Sample {
        Sample { t, z, cx, cy, yaw: 0.0, pitch: 0.0, sx: 0.0, sy: 0.0, rot: 0.0, par: None, texts, layers: vec![] }
    }

    fn run(p: &Plan, s: &[Sample], scene_s: f64, last: bool) -> Vec<Value> {
        analyze("s", p, s, 30.0, scene_s, last)
    }

    fn codes(v: &[Value]) -> Vec<&str> {
        v.iter().map(|f| f["code"].as_str().unwrap()).collect()
    }

    /// 1 s of samples at 30 fps from `t0` on a view of `z` at the stage centre
    fn still(t0: f64, secs: f64, z: f64, r: [f64; 4]) -> Vec<Sample> {
        (0..(secs * 30.0) as usize).map(|i| sample(t0 + i as f64 / 30.0, z, W / 2.0, H / 2.0, vec![text(r)])).collect()
    }

    #[test]
    fn a_calm_readable_hold_has_no_findings() {
        let p = plan(vec![hold(0, 1.0, Some(4.0), 30)], vec![shot(0, "zoom-in", 0.0, 1.0)]);
        let s = still(0.0, 4.0, 1.0, [800.0, 500.0, 320.0, 60.0]);
        assert!(run(&p, &s, 6.0, false).is_empty());
    }

    #[test]
    fn read_time_is_max_of_floor_and_chars_per_second() {
        // 60 characters need 4 s; the hold is 2 s
        let p = plan(vec![hold(0, 1.0, Some(3.0), 60)], vec![shot(0, "zoom-in", 0.0, 1.0)]);
        let f = run(&p, &[], 6.0, false);
        assert_eq!(codes(&f), ["W_CAMERA_READ_TIME"]);
        assert_eq!(f[0]["needed_s"], 4.0);
        assert_eq!(f[0]["hold_s"], 2.0);
        assert_eq!(f[0]["shot"], 0);
        assert_eq!(f[0]["range_s"], json!([1.0, 3.0]));
        assert!(f[0]["fix"].as_str().unwrap().contains("4 s"));
        // a short label still needs 0.8 s
        let p = plan(vec![hold(0, 1.0, Some(1.5), 3)], vec![shot(0, "zoom-in", 0.0, 1.0)]);
        assert_eq!(f_needed(&run(&p, &[], 6.0, false)), 0.8);
        // exactly enough is fine
        let p = plan(vec![hold(0, 1.0, Some(5.0), 60)], vec![shot(0, "zoom-in", 0.0, 1.0)]);
        assert!(run(&p, &[], 6.0, false).is_empty());
    }

    fn f_needed(f: &[Value]) -> f64 {
        f[0]["needed_s"].as_f64().unwrap()
    }

    #[test]
    fn a_hold_to_the_end_of_the_film_is_the_end_card_but_a_scene_cut_is_not() {
        let p = plan(vec![hold(0, 1.0, None, 60)], vec![shot(0, "zoom-in", 0.0, 1.0)]);
        assert!(run(&p, &[], 2.0, true).is_empty());
        assert_eq!(codes(&run(&p, &[], 2.0, false)), ["W_CAMERA_READ_TIME"]);
    }

    #[test]
    fn a_tour_stop_names_its_stop_in_the_fix() {
        let mut h = hold(0, 1.0, Some(1.5), 60);
        h.stop = Some(2);
        let f = run(&plan(vec![h], vec![shot(0, "tour", 0.0, 3.0)]), &[], 6.0, false);
        assert_eq!(f[0]["fix_options"][0]["stop"], 2);
        assert_eq!(f[0]["fix_options"][0]["to"], 4.0);
    }

    #[test]
    fn text_past_the_frame_edge_is_cut_and_the_fix_gives_a_fit() {
        // at 2x on the centre the frame shows stage x 480..1440; text from 1300 to 1600 is cut by 2 * 160 = 320 px
        let p = plan(vec![hold(0, 0.0, Some(1.0), 5)], vec![shot(0, "zoom-in", 0.0, 1.0)]);
        let s = still(0.0, 1.0, 2.0, [1300.0, 500.0, 300.0, 60.0]);
        let f = run(&p, &s, 4.0, false);
        assert_eq!(codes(&f), ["W_CAMERA_TEXT_CUT"]);
        assert_eq!(f[0]["overflow_px"], 320.0);
        // farthest text edge 640 px from the centre: z_fit = 0.98 * 960 / 640 = 1.47; fit 0.8 * 1.47 / 2 = 0.58
        assert_eq!(f[0]["fix_options"][0]["to"], 0.58);
        assert_eq!(f[0]["fix_options"][0]["property"], "fit");
        // the same text fully inside is fine
        let ok = still(0.0, 1.0, 2.0, [1000.0, 500.0, 300.0, 60.0]);
        assert!(run(&p, &ok, 4.0, false).is_empty());
    }

    #[test]
    fn an_overshoot_blip_shorter_than_the_minimum_run_is_not_cut_text() {
        let p = plan(vec![hold(0, 0.0, Some(1.0), 5)], vec![shot(0, "zoom-in", 0.0, 1.0)]);
        let mut s = still(0.0, 1.0, 1.0, [800.0, 500.0, 300.0, 60.0]);
        s[2].texts[0].r = [1800.0, 500.0, 300.0, 60.0];
        assert!(run(&p, &s, 4.0, false).is_empty());
    }

    #[test]
    fn move_speed_is_flagged_only_with_readable_text_and_gives_a_longer_duration() {
        let p = plan(vec![], vec![shot(0, "zoom-in", 0.0, 0.5)]);
        // zoom 1 -> 8 in 0.5 s: 3 octaves in 0.5 s = 6 octaves/s
        let mk = |tx: Vec<Text>| -> Vec<Sample> {
            (0..=15)
                .map(|i| {
                    let u = i as f64 / 15.0;
                    sample(u * 0.5, 8f64.powf(u), W / 2.0, H / 2.0, tx.clone())
                })
                .collect()
        };
        let f = run(&p, &mk(vec![text([800.0, 500.0, 300.0, 60.0])]), 4.0, false);
        assert_eq!(codes(&f), ["W_CAMERA_MOVE_SPEED"]);
        assert_eq!(f[0]["metric"], "zoom");
        assert_eq!(f[0]["shot"], 0);
        assert_eq!(f[0]["fix_options"][0]["to"], 1.0, "0.5 s * 6 / 3 = 1.0 s");
        // no text: no finding
        assert!(run(&p, &mk(vec![]), 4.0, false).is_empty());
        // a whip is a cut, not a move to read
        let w = plan(vec![], vec![shot(0, "whip", 0.0, 0.5)]);
        assert!(run(&w, &mk(vec![text([800.0, 500.0, 300.0, 60.0])]), 4.0, false).is_empty());
    }

    #[test]
    fn a_fast_pan_is_flagged_in_frame_widths_per_second() {
        let mut p = plan(vec![], vec![shot(0, "pan", 0.0, 0.5)]);
        p.sw = 10_000.0;
        // 1 frame width in 0.5 s = 2 widths/s at zoom 1
        // the text stays on screen as the stage coordinates move with the camera
        let s: Vec<Sample> = (0..=15)
            .map(|i| {
                let u = i as f64 / 15.0;
                let cx = W / 2.0 + u * W;
                sample(u * 0.5, 1.0, cx, H / 2.0, vec![text([cx - 150.0, 500.0, 300.0, 60.0])])
            })
            .collect();
        let f = run(&p, &s, 4.0, false);
        assert_eq!(codes(&f), ["W_CAMERA_MOVE_SPEED"]);
        assert_eq!(f[0]["metric"], "pan");
    }

    #[test]
    fn moving_layers_behind_text_are_flagged_over_ten_percent_of_the_central_field() {
        let mut p = plan(vec![], vec![shot(0, "pan", 0.0, 1.0)]);
        p.sw = 10_000.0;
        p.parallax = vec![Overlay { index: 1, at: 0.0, dur: None, strength: 0.5 }];
        let mk = |layer: [f64; 4]| -> Vec<Sample> {
            (0..=10)
                .map(|i| {
                    let mut s = sample(i as f64 / 10.0, 1.0, W / 2.0 + i as f64 * 40.0, H / 2.0, vec![text([800.0, 500.0, 300.0, 60.0])]);
                    s.par = Some(Par { k: 0.5, dx: i as f64 * 40.0, dy: 0.0 });
                    s.layers = vec![Layer { r: layer, depth: 1.0 }];
                    s
                })
                .collect()
        };
        let f = run(&p, &mk([0.0, 0.0, W, H]), 4.0, false);
        assert_eq!(codes(&f), ["W_CAMERA_MOTION_BEHIND_TEXT"]);
        assert_eq!(f[0]["shot"], 1);
        assert!(f[0]["moving_area_pct"].as_f64().unwrap() > 90.0);
        // a small moving speck outside the central field is fine
        assert!(run(&p, &mk([0.0, 0.0, 100.0, 100.0]), 4.0, false).is_empty());
        // a layer on the text's own depth moves with it
        let mut same = mk([0.0, 0.0, W, H]);
        for s in &mut same {
            s.texts[0].depth = 1.0;
        }
        assert!(run(&p, &same, 4.0, false).is_empty());
    }

    #[test]
    fn long_and_repeated_shakes_are_flagged() {
        let mut p = plan(vec![], vec![]);
        p.shakes = vec![Overlay { index: 0, at: 1.0, dur: Some(1.2), strength: 0.0 }];
        let f = run(&p, &[], 10.0, false);
        assert_eq!(codes(&f), ["W_CAMERA_SHAKE"]);
        assert_eq!(f[0]["reason"], "long");
        assert_eq!(f[0]["fix_options"][0]["to"], 0.6);
        // three short shakes within 5 s
        p.shakes = [0.5, 2.0, 4.0].iter().enumerate().map(|(i, &a)| Overlay { index: i, at: a, dur: Some(0.5), strength: 0.0 }).collect();
        let f = run(&p, &[], 10.0, false);
        assert_eq!(codes(&f), ["W_CAMERA_SHAKE"]);
        assert_eq!(f[0]["reason"], "repeated");
        // two within 5 s, and a third later than the window, are fine
        p.shakes = [0.5, 2.0, 6.0].iter().enumerate().map(|(i, &a)| Overlay { index: i, at: a, dur: Some(0.5), strength: 0.0 }).collect();
        assert!(run(&p, &[], 10.0, false).is_empty());
        // a shake of exactly 0.6 s is fine
        p.shakes = vec![Overlay { index: 0, at: 1.0, dur: Some(0.6), strength: 0.0 }];
        assert!(run(&p, &[], 10.0, false).is_empty());
    }

    #[test]
    fn the_frame_past_the_stage_is_empty_edges_with_a_cause() {
        let mut p = plan(vec![], vec![shot(0, "pan", 0.0, 1.0)]);
        p.mains[0].confine = false;
        // zoom 2 centred 100 px from the stage's left edge: the frame starts at 100 - 480 = -380 stage px = 760 screen px past it
        let s: Vec<Sample> = (0..5).map(|i| sample(i as f64 / 10.0, 2.0, 100.0, H / 2.0, vec![])).collect();
        let f = run(&p, &s, 4.0, false);
        assert_eq!(codes(&f), ["W_CAMERA_EMPTY_EDGES"]);
        assert_eq!(f[0]["breach_px"], 760.0);
        assert_eq!(f[0]["fix_options"][0]["property"], "confine");
        // confined and centred: nothing
        let ok: Vec<Sample> = (0..5).map(|i| sample(i as f64 / 10.0, 2.0, 480.0, H / 2.0, vec![])).collect();
        p.mains[0].confine = true;
        assert!(run(&p, &ok, 4.0, false).is_empty());
        // a shake on a full-stage view pushes the edge in
        let mut sh = sample(0.0, 1.0, W / 2.0, H / 2.0, vec![]);
        sh.sx = 14.0;
        p.shakes = vec![Overlay { index: 1, at: 0.0, dur: Some(0.5), strength: 0.0 }];
        let f = run(&p, &[sh], 4.0, false);
        assert_eq!(f[0]["cause"], "shake");
    }

    #[test]
    fn vertical_text_in_the_platform_bands_is_flagged_and_horizontal_films_are_exempt() {
        let (w, h) = (1080.0, 1920.0);
        let mut p = plan(vec![hold(0, 0.0, Some(1.0), 5)], vec![shot(0, "zoom-in", 0.0, 1.0)]);
        p.w = w;
        p.h = h;
        p.sw = w;
        p.sh = h;
        // text at stage y 100..160 at zoom 1: inside the top 250 px band
        let s: Vec<Sample> =
            (0..30).map(|i| sample(i as f64 / 30.0, 1.0, w / 2.0, h / 2.0, vec![text([300.0, 100.0, 400.0, 60.0])])).collect();
        let f = analyze("s", &p, &s, 30.0, 4.0, false);
        assert_eq!(codes(&f), ["W_CAMERA_SAFE_ZONE"]);
        assert_eq!(f[0]["into_top_px"], 150.0);
        assert_eq!(f[0]["fix_options"][0]["to"], json!([0.0, 150.0]));
        // in the safe area: fine
        let ok: Vec<Sample> =
            (0..30).map(|i| sample(i as f64 / 30.0, 1.0, w / 2.0, h / 2.0, vec![text([300.0, 900.0, 400.0, 60.0])])).collect();
        assert!(analyze("s", &p, &ok, 30.0, 4.0, false).is_empty());
        // the same near the top of a 16:9 film is not a safe-zone matter
        let mut q = plan(vec![hold(0, 0.0, Some(1.0), 5)], vec![shot(0, "zoom-in", 0.0, 1.0)]);
        q.w = W;
        let s2: Vec<Sample> =
            (0..30).map(|i| sample(i as f64 / 30.0, 1.0, W / 2.0, H / 2.0, vec![text([800.0, 20.0, 400.0, 60.0])])).collect();
        assert!(run(&q, &s2, 4.0, false).is_empty());
    }

    #[test]
    fn sampling_covers_the_camera_and_is_capped() {
        let p = plan(vec![], vec![shot(0, "zoom-in", 0.0, 2.0)]);
        let mut q = p;
        q.end = 2.0;
        let f = sample_frames(&q, 300, 30.0);
        assert_eq!(f.first(), Some(&0));
        assert_eq!(f.last(), Some(&61));
        assert_eq!(f.len(), 62);
        // a hold that runs to the end of the scene is sampled to the end of the scene
        q.holds = vec![hold(0, 2.0, None, 5)];
        assert_eq!(sample_frames(&q, 300, 30.0).last(), Some(&299));
        q.holds = vec![];
        q.end = 1000.0;
        let f = sample_frames(&q, 30_000, 30.0);
        assert!(f.len() as u32 <= MAX_SAMPLES + 1);
        assert_eq!(f.last(), Some(&29_999));
    }

    #[test]
    fn every_code_is_documented() {
        for (name, doc) in
            [("CLI.md", include_str!("../../../docs/CLI.md")), ("TROUBLESHOOTING.md", include_str!("../../../docs/TROUBLESHOOTING.md"))]
        {
            for c in CODES {
                assert!(doc.contains(&format!("`{c}`")), "{c} missing in docs/{name}");
            }
        }
    }
}
