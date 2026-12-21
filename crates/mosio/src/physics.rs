//! Motion-physics checks for `mosio inspect --motion`: measured from the per-frame element boxes the motion probe
//! already samples (no second capture pass). None of them changes what is rendered.
//!
//! - `W_MOTION_FAST_UNBLURRED`: an element moves more than [`FAST_FRAME_SHARE`] of the canvas's longer side per frame,
//!   for at least two frames in a row, with no blur filter on it.
//! - `W_TEXT_MOVES_WHILE_READ`: a line of text is legible long enough to be read, but never holds still (or scales)
//!   for the reading time of [`crate::craft::reading_floor_s`].
//! - `W_MOTION_OVERSHOOT_TEXT` (the code `mosio check` uses for overshooting eases on text, here measured): text
//!   passes its final position or scale by more than [`OVERSHOOT_MAX_PCT`] of the move before it settles.
//! - `I_MIXED_DIRECTIONS` (advisory): siblings that enter in the same beat come from different sides.
//! - `W_POINTER_MISS`: at a cursor press, the pointer tip is outside the box of the element that reacts to the press.
//!
//! Everything here is pure, so it is unit-tested without a browser.

use crate::craft::{self, Line};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Every code this module can emit (documented in docs/CLI.md and docs/TROUBLESHOOTING.md; the tests check both).
#[cfg(test)]
const CODES: &[&str] =
    &["W_MOTION_FAST_UNBLURRED", "W_TEXT_MOVES_WHILE_READ", "W_MOTION_OVERSHOOT_TEXT", "I_MIXED_DIRECTIONS", "W_POINTER_MISS"];

/// A move faster than this share of the canvas's longer side per frame strobes without motion blur (64 px at
/// 1280x720, 96 px at 1920x1080): the eye sees separate copies instead of one moving object.
pub const FAST_FRAME_SHARE: f64 = 0.05;
/// Consecutive fast frames needed: one fast frame alone is a jump (`W_POSITION_JUMP`), not a strobing move.
const FAST_MIN_FRAMES: usize = 2;
/// Text counts as still for reading while it drifts slower than this share of the canvas width per second
/// (25.6 px/s at 1280 px) and scales slower than [`READ_SCALE_PER_S`].
pub const READ_DRIFT_SHARE_PER_S: f64 = 0.02;
/// Largest scale change per second (3 %) that still counts as still for reading.
pub const READ_SCALE_PER_S: f64 = 0.03;
/// Text overshooting its final position or scale by more than this percentage of the move is reported.
pub const OVERSHOOT_MAX_PCT: f64 = 5.0;
/// An overshoot smaller than this (px, or scale) is noise and never reported.
const OVERSHOOT_MIN_PX: f64 = 2.0;
const OVERSHOOT_MIN_SCALE: f64 = 0.005;
/// A move shorter than this (px, or scale) has no meaningful overshoot percentage.
const TRAVEL_MIN_PX: f64 = 8.0;
const TRAVEL_MIN_SCALE: f64 = 0.02;
/// Per-frame change under which an element counts as still (px, scale).
const STILL_PX: f64 = 0.25;
const STILL_SCALE: f64 = 0.002;
/// Entrances that start within this many seconds of each other are one beat.
pub const BEAT_S: f64 = 0.25;
/// An entrance shorter than this (px) has no direction.
const DIRECTION_MIN_PX: f64 = 16.0;
/// An entrance whose box width or height changes by more than this share is a draw or a wipe, not a slide.
const DRAW_SIZE_SHARE: f64 = 0.1;
/// A cursor press: the cursor shrinks below this share of its size at rest within [`PRESS_WINDOW`] frames.
const PRESS_DIP: f64 = 0.97;
/// The pressed element dips below this share of its size at the same time.
const TARGET_DIP: f64 = 0.995;
const PRESS_WINDOW: usize = 6;
/// A tip this close (px) to the target box counts as on it (sub-pixel rounding).
const MISS_TOLERANCE_PX: f64 = 1.0;
/// At most this many cursors are tracked per scene.
const MAX_POINTERS: usize = 16;
/// At most this many occurrences are listed in a finding (`count` has the total).
const MAX_LISTED: usize = 8;

/// One element on one frame: box centre and size in canvas CSS px, scale (box width over layout width), whether a
/// blur filter applies, whether it is visible, and its legible line, if any.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    pub cx: f32,
    pub cy: f32,
    pub w: f32,
    pub h: f32,
    pub scale: f32,
    pub blur: bool,
    pub visible: bool,
    pub line: Option<Line>,
}

/// What does not change per frame: the parent key (`data-mosio-id`, `~N` for an unnamed parent, "" for the body),
/// whether the element has its own text, and whether it is part of a cursor.
#[derive(Debug, Clone, Default)]
struct Meta {
    parent: String,
    text: bool,
    pointer: bool,
}

/// A cursor on one frame: its tip (the transform origin) and scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tip {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    pub visible: bool,
}

/// Per-element samples and per-cursor tips over the probed frames of one scene.
pub struct Tracks {
    frames: usize,
    index: HashMap<String, usize>,
    names: Vec<String>,
    meta: Vec<Meta>,
    data: Vec<Vec<Option<Sample>>>,
    tips: Vec<(String, Vec<Option<Tip>>)>,
}

impl Tracks {
    pub fn new(frames: u32) -> Tracks {
        Tracks { frames: frames as usize, index: HashMap::new(), names: Vec::new(), meta: Vec::new(), data: Vec::new(), tips: Vec::new() }
    }

    /// Record element `id` at frame `f`; false when the element cap is reached.
    pub fn add(&mut self, f: u32, id: &str, parent: &str, text: bool, pointer: bool, s: Sample) -> bool {
        let i = match self.index.get(id) {
            Some(&i) => i,
            None => {
                if self.names.len() >= crate::review::MOTION_MAX_ELEMENTS {
                    return false;
                }
                self.names.push(id.to_string());
                self.meta.push(Meta { parent: parent.to_string(), text, pointer });
                self.data.push(vec![None; self.frames]);
                self.index.insert(id.to_string(), self.names.len() - 1);
                self.names.len() - 1
            }
        };
        self.meta[i].text |= text;
        if let Some(slot) = self.data[i].get_mut(f as usize) {
            *slot = Some(s);
        }
        true
    }

    /// Record cursor `key` at frame `f` (at most [`MAX_POINTERS`] cursors).
    pub fn add_tip(&mut self, f: u32, key: &str, t: Tip) {
        let i = match self.tips.iter().position(|(k, _)| k == key) {
            Some(i) => i,
            None if self.tips.len() < MAX_POINTERS => {
                self.tips.push((key.to_string(), vec![None; self.frames]));
                self.tips.len() - 1
            }
            None => return,
        };
        if let Some(slot) = self.tips[i].1.get_mut(f as usize) {
            *slot = Some(t);
        }
    }
}

fn dist(a: Sample, b: Sample) -> f64 {
    f64::from(a.cx - b.cx).hypot(f64::from(a.cy - b.cy))
}

fn secs(f: usize, fps: f64) -> f64 {
    (f as f64 / fps * 1000.0).round() / 1000.0
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Frames an element must stay within [`STILL_PX`] / [`STILL_SCALE`] per frame to count as settled.
fn settle_frames(fps: f64) -> usize {
    ((fps / 5.0).round() as usize).max(3)
}

/// All findings of this module for one scene. `probed` is the number of probed frames (a prefix of the scene's
/// `scene_frames`), `size` the canvas in CSS px.
pub fn findings(scene: &str, probed: u32, scene_frames: u32, fps: f64, size: (f64, f64), t: &Tracks) -> Vec<Value> {
    let n = (probed as usize).min(t.frames);
    if fps <= 0.0 || n < 3 {
        return Vec::new();
    }
    let mut out = fast_unblurred(scene, n, fps, size, t);
    out.extend(text_moving(scene, n, probed >= scene_frames, fps, size, t));
    out.extend(overshoot(scene, n, fps, t));
    out.extend(mixed_directions(scene, n, fps, t));
    out.extend(pointer_miss(scene, n, fps, t));
    out
}

/// `W_MOTION_FAST_UNBLURRED`: runs of at least [`FAST_MIN_FRAMES`] frame steps faster than the limit, with the
/// element unblurred on both frames. A child is not reported when its named parent is, for an overlapping span (it
/// rides along). Cursor parts are not judged: a real pointer moves fast and sharp.
fn fast_unblurred(scene: &str, n: usize, fps: f64, size: (f64, f64), t: &Tracks) -> Vec<Value> {
    let limit = FAST_FRAME_SHARE * size.0.max(size.1);
    let mut spans: BTreeMap<usize, Vec<(usize, usize, f64)>> = BTreeMap::new();
    for (i, d) in t.data.iter().enumerate() {
        if t.meta[i].pointer {
            continue;
        }
        let d = &d[..n];
        let mut found = Vec::new();
        let mut run: Option<(usize, f64)> = None;
        for f in 1..=n {
            let v = (f < n)
                .then(|| match (d[f - 1], d[f]) {
                    (Some(a), Some(b)) if a.visible && b.visible && !a.blur && !b.blur => Some(dist(a, b)),
                    _ => None,
                })
                .flatten()
                .filter(|&v| v > limit);
            run = match (v, run) {
                (Some(v), Some((s, p))) => Some((s, p.max(v))),
                (Some(v), None) => Some((f, v)),
                (None, Some((s, p))) => {
                    if f - s >= FAST_MIN_FRAMES {
                        found.push((s - 1, f - 1, p));
                    }
                    None
                }
                (None, None) => None,
            };
        }
        if !found.is_empty() {
            spans.insert(i, found);
        }
    }
    let mut out = Vec::new();
    for (&i, list) in &spans {
        let parent = t.index.get(&t.meta[i].parent).and_then(|j| spans.get(j));
        let rides = |&(a, b, _): &(usize, usize, f64)| parent.is_some_and(|p| p.iter().any(|&(pa, pb, _)| a <= pb && pa <= b));
        let own: Vec<&(usize, usize, f64)> = list.iter().filter(|s| !rides(s)).collect();
        let Some(&&(a, b, peak)) = own.first() else { continue };
        let blur = (peak / 8.0).round().clamp(1.0, 12.0);
        let factor = round1((peak / limit).max(1.1));
        out.push(json!({ "code": "W_MOTION_FAST_UNBLURRED", "severity": "warning", "scene": scene, "id": t.names[i],
            "frame": a, "time_s": secs(a, fps), "to_frame": b, "speed_px_per_frame": peak.round(), "limit_px_per_frame": limit.round(),
            "spans": own.iter().take(MAX_LISTED).map(|s| json!({ "from": s.0, "to": s.1, "speed_px_per_frame": s.2.round() })).collect::<Vec<_>>(),
            "count": own.len(),
            "detail": format!("element moves up to {}px per frame over frames {a}-{b} with no motion blur (limit {}px per frame, {}% of the canvas): it strobes", peak.round(), limit.round(), FAST_FRAME_SHARE * 100.0),
            "fix": format!("blur it while it moves (filter: blur({blur}px) at the fastest frames, back to none as it settles), or slow the move to at most {}px per frame: make the tween about {factor}x longer or the distance shorter", limit.round()),
            "fix_options": [{ "action": "set", "property": "filter", "to": format!("blur({blur}px)"), "from_frame": a, "to_frame": b },
                { "action": "tween", "property": "position", "duration_factor": factor }] }));
    }
    out
}

/// `W_TEXT_MOVES_WHILE_READ`: a hold (a run of frames with the same legible line) long enough to read, in which the
/// longest still stretch is shorter than the reading time. A frame is moving when, over the last `fps/10` frames, the
/// centre moved faster than [`READ_DRIFT_SHARE_PER_S`] of the canvas width per second or the scale changed faster
/// than [`READ_SCALE_PER_S`]. A hold shorter than the reading time is `W_TEXT_HOLD_SHORT`'s, and a hold still running
/// where the probe stopped early is not judged (`complete`: the whole scene was probed).
fn text_moving(scene: &str, n: usize, complete: bool, fps: f64, size: (f64, f64), t: &Tracks) -> Vec<Value> {
    let v_max = READ_DRIFT_SHARE_PER_S * size.0 / fps;
    let s_max = READ_SCALE_PER_S / fps;
    let k = ((fps / 10.0).round() as usize).max(1);
    let mut out = Vec::new();
    for (i, d) in t.data.iter().enumerate() {
        if !t.meta[i].text || t.meta[i].pointer {
            continue;
        }
        let d = &d[..n];
        let line = |f: usize| d[f].and_then(|s| s.line);
        let mut a = 0;
        while a < n {
            let Some(l) = line(a) else {
                a += 1;
                continue;
            };
            let mut b = a + 1;
            while b < n && line(b) == Some(l) {
                b += 1;
            }
            let need = craft::frames_for(craft::reading_floor_s(l.words()), fps) as usize;
            if l.words() == 0 || b - a < need || (b == n && !complete) {
                a = b;
                continue;
            }
            let (mut best, mut cur, mut peak) = (0usize, 0usize, 0.0f64);
            for f in a..b {
                let g = f.saturating_sub(k).max(a);
                let moving = match (d[g], d[f]) {
                    (Some(p), Some(c)) if g < f => {
                        let steps = (f - g) as f64;
                        let v = dist(p, c) / steps;
                        let sc = if p.scale > 0.0 { (f64::from(c.scale) / f64::from(p.scale) - 1.0).abs() / steps } else { 0.0 };
                        peak = peak.max(v);
                        v > v_max || sc > s_max
                    }
                    _ => false,
                };
                cur = if moving { 0 } else { cur + 1 };
                best = best.max(cur);
            }
            if best < need {
                let floor = craft::reading_floor_s(l.words());
                out.push(json!({ "code": "W_TEXT_MOVES_WHILE_READ", "severity": "warning", "scene": scene, "id": t.names[i],
                    "frame": a, "time_s": secs(a, fps), "to_frame": b - 1, "words": l.words(), "hold_s": round2((b - a) as f64 / fps),
                    "still_s": round2(best as f64 / fps), "needed_s": round2(floor), "peak_px_per_s": (peak * fps).round(),
                    "detail": format!("{}-word text is legible for {}s (frames {a}-{}) but holds still for at most {}s of it; reading it needs {}s with the line still (it moves at up to {}px/s)",
                        l.words(), round2((b - a) as f64 / fps), b - 1, round2(best as f64 / fps), round2(floor), (peak * fps).round()),
                    "fix": format!("let the line settle before it has to be read: finish its move or scale, then keep it still for at least {need} frames ({}s); a drift under {}px/s and {}% scale per second counts as still", round2(floor), (v_max * fps).round(), READ_SCALE_PER_S * 100.0),
                    "fix_options": [{ "action": "hold", "min_frames": need, "still": true }] }));
                break;
            }
            a = b;
        }
    }
    out
}

/// One move of an element: from frame `a` (at rest or appearing) through the frames in motion to the settled frame
/// `end` (the last frame of the first run of [`settle_frames`] still frames). A move that does not settle while the
/// element stays visible is dropped.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Move {
    a: usize,
    end: usize,
}

fn moves(d: &[Option<Sample>], fps: f64) -> Vec<Move> {
    let settle = settle_frames(fps);
    let n = d.len();
    let vis = |f: usize| d[f].filter(|s| s.visible);
    let still = |f: usize| match (f.checked_sub(1).and_then(vis), vis(f)) {
        (Some(p), Some(c)) => dist(p, c) <= STILL_PX && f64::from((c.scale - p.scale).abs()) <= STILL_SCALE,
        _ => true,
    };
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut f = 0;
    while f < n {
        if vis(f).is_none() {
            start = None;
            f += 1;
            continue;
        }
        if !still(f) {
            start = start.or(Some(f - 1));
            f += 1;
            continue;
        }
        if let Some(a) = start {
            let mut e = f;
            while e < n && vis(e).is_some() && still(e) {
                e += 1;
            }
            if e - f >= settle {
                out.push(Move { a, end: f + settle - 1 });
                start = None;
                f = e;
                continue;
            }
            if e >= n || vis(e).is_none() {
                start = None;
                f = e;
                continue;
            }
        }
        f += 1;
    }
    out
}

/// The largest overshoot of one move as `(percent of the move, absolute, peak frame, axis)`, if measurable.
fn move_overshoot(d: &[Option<Sample>], m: Move) -> Option<(f64, f64, usize, &'static str)> {
    let (s, e) = (d[m.a]?, d[m.end]?);
    let (dx, dy) = (f64::from(e.cx - s.cx), f64::from(e.cy - s.cy));
    let len = dx.hypot(dy);
    let mut best: Option<(f64, f64, usize, &'static str)> = None;
    if len >= TRAVEL_MIN_PX {
        let (over, f) = (m.a..=m.end)
            .filter_map(|f| d[f].map(|p| ((f64::from(p.cx - e.cx) * dx + f64::from(p.cy - e.cy) * dy) / len, f)))
            .fold((0.0, m.a), |acc, x| if x.0 > acc.0 { x } else { acc });
        if over >= OVERSHOOT_MIN_PX {
            best = Some((over / len * 100.0, over, f, "position"));
        }
    }
    let ds = f64::from(e.scale - s.scale);
    if ds.abs() >= TRAVEL_MIN_SCALE {
        let (over, f) = (m.a..=m.end)
            .filter_map(|f| d[f].map(|p| (f64::from(p.scale - e.scale) * ds.signum(), f)))
            .fold((0.0, m.a), |acc, x| if x.0 > acc.0 { x } else { acc });
        let pct = over / ds.abs() * 100.0;
        if over >= OVERSHOOT_MIN_SCALE && best.is_none_or(|b| pct > b.0) {
            best = Some((pct, over, f, "scale"));
        }
    }
    best
}

/// `W_MOTION_OVERSHOOT_TEXT`, measured: the largest overshoot of any move of a text element, when above
/// [`OVERSHOOT_MAX_PCT`].
fn overshoot(scene: &str, n: usize, fps: f64, t: &Tracks) -> Vec<Value> {
    let mut out = Vec::new();
    for (i, d) in t.data.iter().enumerate() {
        if !t.meta[i].text || t.meta[i].pointer {
            continue;
        }
        let d = &d[..n];
        let worst = moves(d, fps).into_iter().filter_map(|m| move_overshoot(d, m).map(|o| (m, o))).max_by(|a, b| a.1.0.total_cmp(&b.1.0));
        let Some((m, (pct, abs, peak, axis))) = worst else { continue };
        if pct <= OVERSHOOT_MAX_PCT {
            continue;
        }
        let amount = if axis == "position" { format!("{}px", round1(abs)) } else { format!("{} in scale", round2(abs)) };
        let value = if axis == "position" { round1(abs) } else { round2(abs) };
        out.push(json!({ "code": "W_MOTION_OVERSHOOT_TEXT", "severity": "warning", "source": "measured", "scene": scene, "id": t.names[i],
            "frame": m.a, "time_s": secs(m.a, fps), "peak_frame": peak, "settle_frame": m.end, "axis": axis,
            "overshoot_pct": round1(pct), "overshoot": value, "threshold_pct": OVERSHOOT_MAX_PCT,
            "detail": format!("text passes its final {axis} by {}% of the move ({amount}) at frame {peak} before settling at frame {}; text that bounces past its place is harder to read", round1(pct), m.end),
            "fix": format!("use an ease that stops at its end on this text (power3.out or expo.out), or damp the spring so it overshoots at most {OVERSHOOT_MAX_PCT}%; keep back, elastic and bouncy springs for small non-text marks"),
            "fix_options": [{ "action": "set", "property": "ease", "to": "power3.out" }] }));
    }
    out
}

/// The side an entrance comes from (screen y grows downwards).
fn side(dx: f64, dy: f64) -> &'static str {
    if dx.abs() >= dy.abs() {
        if dx > 0.0 { "left" } else { "right" }
    } else if dy > 0.0 {
        "top"
    } else {
        "bottom"
    }
}

/// `I_MIXED_DIRECTIONS`: siblings (same parent element, other than the body) whose entrances start within
/// [`BEAT_S`] of each other (chained) and come from more than one side. An entrance is the first move that starts
/// within [`settle_frames`] of the element appearing and travels at least [`DIRECTION_MIN_PX`] relative to its named
/// parent (an element riding its parent's move has no direction of its own) with its box size kept within
/// [`DRAW_SIZE_SHARE`] (a rule drawn or a bar grown by width or scale is a draw, not a slide).
fn mixed_directions(scene: &str, n: usize, fps: f64, t: &Tracks) -> Vec<Value> {
    let settle = settle_frames(fps);
    let mut groups: BTreeMap<&str, Vec<(usize, usize, &'static str)>> = BTreeMap::new();
    for (i, d) in t.data.iter().enumerate() {
        let meta = &t.meta[i];
        if meta.pointer || meta.parent.is_empty() {
            continue;
        }
        let d = &d[..n];
        let Some(appear) = (0..n).find(|&f| d[f].is_some_and(|s| s.visible) && (f == 0 || !d[f - 1].is_some_and(|s| s.visible))) else {
            continue;
        };
        let Some(m) = moves(d, fps).into_iter().find(|m| m.a >= appear && m.a <= appear + settle) else { continue };
        let (Some(s), Some(e)) = (d[m.a], d[m.end]) else { continue };
        let resized = |a: f32, b: f32| f64::from((a - b).abs()) > DRAW_SIZE_SHARE * f64::from(a.max(b));
        if resized(s.w, e.w) || resized(s.h, e.h) {
            continue;
        }
        let (mut dx, mut dy) = (f64::from(e.cx - s.cx), f64::from(e.cy - s.cy));
        if let Some(pd) = t.index.get(&meta.parent).map(|&j| &t.data[j])
            && let (Some(ps), Some(pe)) = (pd[m.a], pd[m.end])
        {
            dx -= f64::from(pe.cx - ps.cx);
            dy -= f64::from(pe.cy - ps.cy);
        }
        if dx.hypot(dy) < DIRECTION_MIN_PX {
            continue;
        }
        groups.entry(meta.parent.as_str()).or_default().push((m.a, i, side(dx, dy)));
    }
    let beat = ((BEAT_S * fps).round() as usize).max(1);
    let mut out = Vec::new();
    for (parent, mut list) in groups {
        list.sort_unstable();
        let mut clusters: Vec<Vec<(usize, usize, &str)>> = Vec::new();
        for x in list {
            match clusters.last_mut() {
                Some(c) if c.last().is_some_and(|l| x.0 - l.0 <= beat) => c.push(x),
                _ => clusters.push(vec![x]),
            }
        }
        for c in clusters {
            let sides: HashSet<&str> = c.iter().map(|x| x.2).collect();
            if sides.len() < 2 {
                continue;
            }
            let mut tally: BTreeMap<&str, usize> = BTreeMap::new();
            for x in &c {
                *tally.entry(x.2).or_default() += 1;
            }
            let major = tally.iter().max_by_key(|(_, v)| **v).map_or("bottom", |(k, _)| *k);
            let named = !parent.starts_with('~');
            let id = if named { parent.to_string() } else { t.names[c[0].1].clone() };
            let dirs: BTreeMap<&str, &str> = c.iter().map(|x| (t.names[x.1].as_str(), x.2)).collect();
            let list = dirs.iter().map(|(k, v)| format!("{k} from the {v}")).collect::<Vec<_>>().join(", ");
            let mut f = json!({ "code": "I_MIXED_DIRECTIONS", "severity": "info", "scene": scene, "id": id,
                "frame": c[0].0, "time_s": secs(c[0].0, fps), "directions": dirs, "count": c.len(),
                "detail": format!("{} siblings enter in the same beat from different sides ({list})", c.len()),
                "fix": format!("enter the group from one side (most come from the {major}), or give the odd ones their own beat at least {BEAT_S}s later; mirrored entrances that meet in the middle are a deliberate choice and can stay"),
                "fix_options": [{ "action": "set", "property": "direction", "to": major }] });
            if named {
                f["parent"] = json!(parent);
            }
            out.push(f);
        }
    }
    out
}

/// `W_POINTER_MISS`: for every press of a cursor (its scale dips below [`PRESS_DIP`] within [`PRESS_WINDOW`] frames
/// from rest), the element that dips with it (below [`TARGET_DIP`], the outermost one, nearest the tip) is the
/// target; the tip at the frame the press starts must be inside the target's box. Presses with no reacting tracked
/// element are not judged.
fn pointer_miss(scene: &str, n: usize, fps: f64, t: &Tracks) -> Vec<Value> {
    let mut out = Vec::new();
    for (key, tips) in &t.tips {
        let tips = &tips[..n];
        let sc = |f: usize| tips[f].filter(|x| x.visible).map(|x| f64::from(x.scale));
        let mut f = 1;
        while f < n {
            let (Some(p0), Some(p1)) = (sc(f - 1), sc(f)) else {
                f += 1;
                continue;
            };
            let low = (f..(f + PRESS_WINDOW).min(n)).filter_map(sc).fold(f64::INFINITY, f64::min);
            if !(p1 < p0 - 1e-4 && low < PRESS_DIP * p0) {
                f += 1;
                continue;
            }
            let p = f - 1;
            f += 2 * PRESS_WINDOW;
            let Some(tip) = tips[p] else { continue };
            let (tx, ty) = (f64::from(tip.x), f64::from(tip.y));
            let dips = |j: usize| {
                let d = &t.data[j];
                let Some(base) = d[p].filter(|s| s.visible && s.w > 0.0 && s.h > 0.0) else { return false };
                ((p + 1)..(p + 1 + PRESS_WINDOW).min(n))
                    .filter_map(|g| d[g])
                    .any(|s| f64::from(s.scale) < TARGET_DIP * f64::from(base.scale))
            };
            let cands: Vec<usize> = (0..t.names.len()).filter(|&j| !t.meta[j].pointer && dips(j)).collect();
            let gap = |j: usize| {
                let Some(s) = t.data[j][p] else { return (f64::INFINITY, 0.0, 0.0) };
                let (x0, x1) = (f64::from(s.cx - s.w / 2.0), f64::from(s.cx + s.w / 2.0));
                let (y0, y1) = (f64::from(s.cy - s.h / 2.0), f64::from(s.cy + s.h / 2.0));
                let gx = if tx < x0 {
                    x0 - tx
                } else if tx > x1 {
                    x1 - tx
                } else {
                    0.0
                };
                let gy = if ty < y0 {
                    y0 - ty
                } else if ty > y1 {
                    y1 - ty
                } else {
                    0.0
                };
                (gx.hypot(gy), gx, gy)
            };
            let outer = cands.iter().copied().filter(|&j| t.index.get(&t.meta[j].parent).is_none_or(|q| !cands.contains(q)));
            let Some(j) = outer.min_by(|&a, &b| gap(a).0.total_cmp(&gap(b).0)) else { continue };
            let (miss, gx, gy) = gap(j);
            if miss <= MISS_TOLERANCE_PX {
                continue;
            }
            let Some(s) = t.data[j][p] else { continue };
            let (mx, my) = (f64::from(s.cx) - tx, f64::from(s.cy) - ty);
            let mut wh = Vec::new();
            if gx != 0.0 {
                wh.push(format!("{}px {}", gx.abs().round(), if gx > 0.0 { "left of" } else { "right of" }));
            }
            if gy != 0.0 {
                wh.push(format!("{}px {}", gy.abs().round(), if gy > 0.0 { "above" } else { "below" }));
            }
            out.push(json!({ "code": "W_POINTER_MISS", "severity": "warning", "scene": scene, "id": t.names[j], "pointer": key,
                "frame": p, "time_s": secs(p, fps), "tip": [round1(tx), round1(ty)], "distance_px": round1(miss),
                "rect": { "x": round1(f64::from(s.cx - s.w / 2.0)), "y": round1(f64::from(s.cy - s.h / 2.0)), "width": round1(f64::from(s.w)), "height": round1(f64::from(s.h)) },
                "detail": format!("at the press (frame {p}) the pointer tip is {} the box of {}, {}px from it", wh.join(" and "), t.names[j], round1(miss)),
                "fix": format!("land the tip on the target: move it {}px right and {}px down (to the target's centre). With cursor-click and `press`, the click point is measured when the primitive is called, so add the target's own tweens (entrance, layout changes) before calling it; if the cursor artwork's tip is not at `hotspot`, set `hotspot` to it", mx.round(), my.round()),
                "fix_options": [{ "action": "move", "target": key, "dx": mx.round(), "dy": my.round() }] }));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (f64, f64) = (1280.0, 720.0);

    fn s(cx: f32, cy: f32) -> Sample {
        Sample { cx, cy, w: 100.0, h: 40.0, scale: 1.0, blur: false, visible: true, line: None }
    }

    /// One element over frames, from a per-frame function.
    fn track(t: &mut Tracks, id: &str, parent: &str, text: bool, frames: u32, f: impl Fn(u32) -> Option<Sample>) {
        for i in 0..frames {
            if let Some(x) = f(i) {
                t.add(i, id, parent, text, false, x);
            }
        }
    }

    fn back_out(x: f64) -> f64 {
        let c = 1.70158;
        1.0 + (c + 1.0) * (x - 1.0).powi(3) + c * (x - 1.0).powi(2)
    }

    fn power3_out(x: f64) -> f64 {
        1.0 - (1.0 - x).powi(3)
    }

    /// Progress of a tween from frame `a` over `len` frames with `ease`.
    fn prog(f: u32, a: u32, len: u32, ease: fn(f64) -> f64) -> f64 {
        ease(((f64::from(f) - f64::from(a)) / f64::from(len)).clamp(0.0, 1.0))
    }

    #[test]
    fn fast_unblurred_flags_a_sustained_sharp_move_only() {
        let mut t = Tracks::new(60);
        // 100 px per frame for 6 frames (limit 64 at 1280x720)
        track(&mut t, "s/fast", "s/box", false, 60, |f| Some(s(100.0 * f.clamp(10, 16) as f32, 100.0)));
        // the same move with a blur filter while moving
        track(&mut t, "s/blurred", "", false, 60, |f| {
            Some(Sample { blur: (10..=16).contains(&f), ..s(100.0 * f.clamp(10, 16) as f32, 300.0) })
        });
        // a single 300 px jump is W_POSITION_JUMP's, not a strobing move
        track(&mut t, "s/jump", "", false, 60, |f| Some(s(if f < 20 { 0.0 } else { 300.0 }, 500.0)));
        // a child riding along with a fast parent is not reported twice
        track(&mut t, "s/box", "", false, 60, |f| Some(s(100.0 * f.clamp(10, 16) as f32, 100.0)));
        let f = findings("s", 60, 60, 30.0, SIZE, &t);
        let ids: Vec<&str> = f.iter().filter(|x| x["code"] == "W_MOTION_FAST_UNBLURRED").filter_map(|x| x["id"].as_str()).collect();
        assert_eq!(ids, vec!["s/box"], "{f:#?}");
        let x = &f[0];
        assert_eq!((x["frame"].as_u64(), x["to_frame"].as_u64(), x["speed_px_per_frame"].as_f64()), (Some(10), Some(16), Some(100.0)));
        assert_eq!(x["limit_px_per_frame"].as_f64(), Some(64.0));
        assert!(x["fix"].as_str().unwrap().contains("blur(12px)"), "{}", x["fix"]);
        assert_eq!(x["fix_options"][1]["duration_factor"].as_f64(), Some(1.6));
        // the limit scales with the canvas: at 3840x2160 (192 px) the same move is fine
        assert!(findings("s", 60, 60, 30.0, (3840.0, 2160.0), &t).iter().all(|x| x["code"] != "W_MOTION_FAST_UNBLURRED"));
    }

    fn text(cx: f32, cy: f32, scale: f32, line: Option<Line>) -> Sample {
        Sample { scale, line, ..s(cx, cy) }
    }

    #[test]
    fn text_that_never_settles_while_legible_is_flagged() {
        let l = Line::of("Five words to read here");
        // 5 words need 2.0 s = 60 frames; legible for 120 frames but drifting 2 px per frame (60 px/s) all along
        let mut t = Tracks::new(150);
        track(&mut t, "s/drift", "", true, 150, |f| Some(text(200.0 + 2.0 * f as f32, 100.0, 1.0, (f < 120).then_some(l))));
        // a line that slides in (still legible while settling) and then holds still for 80 frames
        track(&mut t, "s/settles", "", true, 150, |f| {
            let x = 400.0 + 60.0 * prog(f, 0, 20, power3_out) as f32;
            Some(text(x, 300.0, 1.0, (f < 100).then_some(l)))
        });
        // a slow push of 1 % scale per second counts as still
        track(&mut t, "s/push", "", true, 150, |f| Some(text(600.0, 500.0, 1.0 + 0.01 * f as f32 / 30.0, (f < 120).then_some(l))));
        // a short hold is W_TEXT_HOLD_SHORT's
        track(&mut t, "s/short", "", true, 150, |f| Some(text(5.0 * f as f32, 600.0, 1.0, (f < 30).then_some(l))));
        let f = findings("s", 150, 150, 30.0, SIZE, &t);
        let hits: Vec<&Value> = f.iter().filter(|x| x["code"] == "W_TEXT_MOVES_WHILE_READ").collect();
        assert_eq!(hits.len(), 1, "{f:#?}");
        let x = hits[0];
        assert_eq!((x["id"].as_str(), x["frame"].as_u64(), x["words"].as_u64()), (Some("s/drift"), Some(0), Some(5)));
        assert_eq!((x["needed_s"].as_f64(), x["peak_px_per_s"].as_f64()), (Some(2.0), Some(60.0)));
        assert_eq!(x["fix_options"][0], json!({ "action": "hold", "min_frames": 60, "still": true }));
        // a hold still running where a capped probe stopped is not judged
        let g = findings("s", 150, 900, 30.0, SIZE, &{
            let mut t = Tracks::new(150);
            track(&mut t, "s/drift", "", true, 150, |f| Some(text(200.0 + 2.0 * f as f32, 100.0, 1.0, Some(l))));
            t
        });
        assert!(g.iter().all(|x| x["code"] != "W_TEXT_MOVES_WHILE_READ"), "{g:#?}");
    }

    #[test]
    fn overshoot_is_measured_on_text_with_back_but_not_power3() {
        let l = Some(Line::of("Title"));
        let mut t = Tracks::new(60);
        // a 60 px rise with back.out over 20 frames overshoots by about 10 %
        track(&mut t, "s/back", "", true, 60, |f| Some(text(200.0, 300.0 - 60.0 * prog(f, 5, 20, back_out) as f32, 1.0, l)));
        track(&mut t, "s/smooth", "", true, 60, |f| Some(text(500.0, 300.0 - 60.0 * prog(f, 5, 20, power3_out) as f32, 1.0, l)));
        // a scale pop 0.6 -> 1 with back.out, on text
        track(&mut t, "s/pop", "", true, 60, |f| Some(text(800.0, 300.0, 0.6 + 0.4 * prog(f, 5, 20, back_out) as f32, l)));
        // the same bounce on a non-text mark is allowed
        track(&mut t, "s/dot", "", false, 60, |f| Some(text(1000.0, 300.0 - 60.0 * prog(f, 5, 20, back_out) as f32, 1.0, None)));
        let f = findings("s", 60, 60, 30.0, SIZE, &t);
        let hits: BTreeMap<&str, &Value> =
            f.iter().filter(|x| x["code"] == "W_MOTION_OVERSHOOT_TEXT").map(|x| (x["id"].as_str().unwrap(), x)).collect();
        assert_eq!(hits.keys().copied().collect::<Vec<_>>(), vec!["s/back", "s/pop"], "{f:#?}");
        let b = hits["s/back"];
        assert_eq!((b["axis"].as_str(), b["source"].as_str()), (Some("position"), Some("measured")));
        let pct = b["overshoot_pct"].as_f64().unwrap();
        assert!((9.0..=11.0).contains(&pct), "{pct}");
        assert_eq!(hits["s/pop"]["axis"], "scale");
        assert!(b["fix"].as_str().unwrap().contains("power3.out"));
    }

    #[test]
    fn moves_split_at_settles_and_drop_unsettled_ones() {
        let d: Vec<Option<Sample>> = (0..40)
            .map(|f| {
                let x = match f {
                    0..5 => 0.0,
                    5..10 => (f - 4) as f32 * 10.0,
                    10..20 => 50.0,
                    _ => 50.0 + (f - 19) as f32 * 5.0,
                };
                Some(s(x, 0.0))
            })
            .collect();
        assert_eq!(moves(&d, 30.0), vec![Move { a: 4, end: 15 }], "the second move never settles");
    }

    #[test]
    fn siblings_entering_from_different_sides_are_advised() {
        let mut t = Tracks::new(60);
        let rise = |x: f32, dx: f32, dy: f32, at: u32| {
            move |f: u32| {
                (f >= at).then(|| {
                    s(x + dx * (1.0 - prog(f, at, 12, power3_out) as f32), 300.0 + dy * (1.0 - prog(f, at, 12, power3_out) as f32))
                })
            }
        };
        // a list whose items rise from below, except one that slides in from the left
        track(&mut t, "s/a", "s/list", false, 60, rise(100.0, 0.0, 40.0, 5));
        track(&mut t, "s/b", "s/list", false, 60, rise(300.0, 0.0, 40.0, 7));
        track(&mut t, "s/c", "s/list", false, 60, rise(500.0, -80.0, 0.0, 9));
        // the same mix in another group, but a beat apart (1 s): not reported
        track(&mut t, "s/d", "~0", false, 60, rise(100.0, 0.0, 40.0, 5));
        track(&mut t, "s/e", "~0", false, 60, rise(300.0, -80.0, 0.0, 35));
        // a child riding its parent's move (s/h, next to s/i that slides in from the left inside it), and a rule drawn
        // leftwards (its width grows), have no direction
        track(&mut t, "s/h", "s/a", false, 60, rise(100.0, 0.0, 40.0, 5));
        track(&mut t, "s/i", "s/a", false, 60, rise(200.0, -80.0, 0.0, 5));
        track(&mut t, "s/rule", "s/list", false, 60, |f| {
            let k = prog(f, 6, 12, power3_out) as f32;
            (f >= 6).then(|| Sample { cx: 700.0 - 50.0 * k, w: 1.0 + 100.0 * k, ..s(0.0, 300.0) })
        });
        // body-level elements are not a group
        track(&mut t, "s/f", "", false, 60, rise(100.0, 0.0, 40.0, 5));
        track(&mut t, "s/g", "", false, 60, rise(300.0, 80.0, 0.0, 5));
        let f = findings("s", 60, 60, 30.0, SIZE, &t);
        let hits: Vec<&Value> = f.iter().filter(|x| x["code"] == "I_MIXED_DIRECTIONS").collect();
        assert_eq!(hits.len(), 1, "{f:#?}");
        let x = hits[0];
        assert_eq!((x["id"].as_str(), x["severity"].as_str(), x["count"].as_u64()), (Some("s/list"), Some("info"), Some(3)));
        assert_eq!(x["directions"], json!({ "s/a": "bottom", "s/b": "bottom", "s/c": "left" }));
        assert!(x["fix"].as_str().unwrap().contains("from the bottom"));
    }

    /// A cursor gliding to `to` and pressing at frame 30 (scale 1 -> 0.85 -> 1 over 6 frames), and a button at
    /// (600, 400) 160x48 that dips 0.95 at the same time, with a label inside it that dips too.
    fn press_scene(to: (f32, f32)) -> Tracks {
        let mut t = Tracks::new(60);
        let dip = |f: u32, depth: f32| if (30..36).contains(&f) { 1.0 - depth * (1.0 - ((f as f32 - 33.0) / 3.0).abs()) } else { 1.0 };
        for f in 0..60u32 {
            let k = prog(f, 3, 27, power3_out) as f32;
            t.add_tip(
                f,
                "s/cursor",
                Tip { x: 100.0 + (to.0 - 100.0) * k, y: 600.0 + (to.1 - 600.0) * k, scale: dip(f, 0.15), visible: true },
            );
            let b = Sample { w: 160.0 * dip(f, 0.05), h: 48.0 * dip(f, 0.05), scale: dip(f, 0.05), ..s(600.0, 400.0) };
            t.add(f, "s/button", "s/ui", true, false, b);
            t.add(f, "s/label", "s/button", true, false, Sample { w: 80.0, h: 20.0, ..b });
            t.add(f, "s/cursor", "s/layer", false, true, s(0.0, 0.0));
        }
        t
    }

    #[test]
    fn a_press_beside_its_target_is_a_miss_and_one_on_it_is_not() {
        let hit = findings("s", 60, 60, 30.0, SIZE, &press_scene((610.0, 405.0)));
        assert!(hit.iter().all(|x| x["code"] != "W_POINTER_MISS"), "{hit:#?}");
        // the tip lands 30 px right of the button's right edge (680)
        let f = findings("s", 60, 60, 30.0, SIZE, &press_scene((710.0, 400.0)));
        let x = f.iter().find(|x| x["code"] == "W_POINTER_MISS").expect("a miss");
        assert_eq!((x["id"].as_str(), x["pointer"].as_str(), x["frame"].as_u64()), (Some("s/button"), Some("s/cursor"), Some(30)));
        assert_eq!(x["distance_px"].as_f64(), Some(30.0));
        assert_eq!(x["fix_options"][0], json!({ "action": "move", "target": "s/cursor", "dx": -110.0, "dy": 0.0 }));
        assert!(x["detail"].as_str().unwrap().contains("30px right of"), "{}", x["detail"]);
        // a press with nothing reacting is not judged
        let mut lone = Tracks::new(60);
        for f in 0..60u32 {
            lone.add_tip(f, "c", Tip { x: 5.0, y: 5.0, scale: if f == 31 { 0.8 } else { 1.0 }, visible: true });
        }
        assert!(findings("s", 60, 60, 30.0, SIZE, &lone).is_empty());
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
