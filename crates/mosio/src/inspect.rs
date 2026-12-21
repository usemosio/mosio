//! Inspection and preview: stills at each scene's beats, per-ID boxes and
//! visibility, and measured findings with a stable code, the ID, the frame, an evidence image and a
//! fix hint. A scene that fails to render is reported as a finding, never silently skipped.

use crate::camera_inspect;
use crate::cdp::Browser;
use crate::compile;
use crate::craft;
use crate::export::Opts;
use crate::framing;
use crate::physics;
use crate::project::Project;
use crate::render::{SceneCtx, ScenePage};
use crate::review;
use crate::server::AssetServer;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::Path;

/// An element box in CSS pixels of the scene (protocol shape: an object, never an array).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    /// From the inspector's `[x, y, width, height]`.
    fn from_js(v: &Value) -> Rect {
        let n = |i: usize| v.get(i).and_then(Value::as_f64).unwrap_or(0.0);
        Rect { x: n(0), y: n(1), width: n(2), height: n(3) }
    }
}

/// One `data-mosio-id` element as `preview`/`inspect` report it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ElementBox {
    pub id: String,
    pub rect: Rect,
    pub visible: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_overflow: Option<bool>,
}

impl ElementBox {
    pub(crate) fn from_js(e: &Value, with_text: bool) -> ElementBox {
        ElementBox {
            id: e["id"].as_str().unwrap_or("").to_string(),
            rect: Rect::from_js(&e["rect"]),
            visible: e["visible"].as_bool().unwrap_or(false),
            text: if with_text { e["text"].as_str().map(String::from) } else { None },
            text_overflow: with_text.then(|| e["findings"].as_array().is_some_and(|a| a.iter().any(|x| x["code"] == "E_TEXT_OVERFLOW"))),
        }
    }
}

pub(crate) const INSPECTOR_JS: &str = include_str!("inspect/inspector.js");

/// Cheap per-frame probe for the motion checks. `e` has one row per element:
/// `[id, cx, cy, visible, text, w, h, scale, blur, own_text, parent, pointer]` (visible = shown and on the canvas; `text`
/// = the element's own text when it is fully legible: opacity at least 0.9 and the whole box on the canvas, else null;
/// `scale` = the box width over the layout width, so transforms count and a text swap does not; `blur` = 1 when the
/// element or an ancestor has a `blur()` or `url()` filter; `parent` = the nearest ancestor's `data-mosio-id`, or `~N`
/// for an ancestor without one, or "" for the body; `pointer` = 1 inside a cursor part). `p` has one row per cursor
/// (`[data-mp="cursor"]`): `[key, tip_x, tip_y, scale, visible]`, the tip being the cursor's transform origin.
const MOTION_JS: &str = include_str!("inspect/motion.js");

/// Review options of `inspect` beyond the project/scene/out arguments.
#[derive(Debug, Clone)]
pub struct Review {
    /// write a crop PNG of the element for each finding that has a box
    pub crops: bool,
    /// run the one-frame-pop and position-jump checks (bounded; opt-in because it plays the scene frame by frame)
    pub motion: bool,
    /// a move larger than this many CSS px between adjacent frames can be a `W_POSITION_JUMP`
    pub jump_px: f64,
}

impl Default for Review {
    fn default() -> Self {
        Review { crops: true, motion: false, jump_px: 200.0 }
    }
}

const MAX_CROPS: usize = 60;

/// Frames to render for one scene, each with the anchors that named it.
type FramePlan = Vec<(u32, Vec<String>)>;

/// Findings per severity; `info` findings are notices that do not count as warnings.
fn severity_of(f: &Value) -> &str {
    f["severity"].as_str().unwrap_or("error")
}

/// What the craft checks of the motion pass need to know about a scene beyond its page.
struct SceneShape {
    frames: u32,
    /// the last scene of the film (a hold that runs to its end is the end card)
    last: bool,
    /// per frame: a moving media clip is composited there (not part of the HTML capture)
    media: Vec<bool>,
    /// the canvas in CSS px (the motion-physics thresholds scale with it)
    size: (f64, f64),
}

/// Probe the first frames of a scene (see `review::MOTION_*` for the bounds) and report pops and jumps, short text
/// holds and dead spans. Returns the findings, the number of probed frames and why the probe stopped early, if it did.
fn motion_findings(
    sp: &mut ScenePage,
    scene: &str,
    shape: &SceneShape,
    plan: u32,
    fps: f64,
    jump_px: f64,
    deadline: std::time::Instant,
) -> Result<(Vec<Value>, u32, Option<&'static str>)> {
    let mut tracks = review::Tracks::new(plan);
    let mut texts = craft::TextTracks::new(plan);
    let mut phys = physics::Tracks::new(plan);
    let mut shots = Vec::with_capacity(plan as usize);
    let mut why = None;
    let mut done = 0;
    for f in 0..plan {
        if std::time::Instant::now() > deadline {
            why = Some("the wall-clock budget ended");
            break;
        }
        sp.advance(f)?;
        // a frame under moving media is never part of a dead span: the capture does not show the media
        shots.push(if shape.media.get(f as usize).copied().unwrap_or(false) { None } else { sp.shot_key() });
        let r = sp.eval(MOTION_JS).context("running the motion probe")?;
        for e in r["e"].as_array().into_iter().flatten() {
            let (Some(id), Some(cx), Some(cy), Some(v)) = (e[0].as_str(), e[1].as_f64(), e[2].as_f64(), e[3].as_u64()) else { continue };
            if !tracks.add(f, id, review::Pos { cx: cx as f32, cy: cy as f32, visible: v == 1 }) {
                why = Some("the scene has more elements than the element cap");
            }
            let line = e[4].as_str().map(craft::Line::of);
            if let Some(t) = e[4].as_str() {
                texts.add(f, id, t);
            }
            let n = |i: usize| e[i].as_f64().unwrap_or(0.0) as f32;
            let sample = physics::Sample {
                cx: cx as f32,
                cy: cy as f32,
                w: n(5),
                h: n(6),
                scale: e[7].as_f64().unwrap_or(1.0) as f32,
                blur: e[8].as_u64() == Some(1),
                visible: v == 1,
                line,
            };
            phys.add(f, id, e[10].as_str().unwrap_or(""), e[9].as_u64() == Some(1), e[11].as_u64() == Some(1), sample);
        }
        for c in r["p"].as_array().into_iter().flatten() {
            let (Some(key), Some(x), Some(y), Some(s), Some(v)) =
                (c[0].as_str(), c[1].as_f64(), c[2].as_f64(), c[3].as_f64(), c[4].as_u64())
            else {
                continue;
            };
            phys.add_tip(f, key, physics::Tip { x: x as f32, y: y as f32, scale: s as f32, visible: v == 1 });
        }
        done = f + 1;
    }
    let mut out = review::analyze(scene, done, fps, jump_px, &tracks);
    out.extend(craft::hold_findings(scene, done, shape.frames, shape.last, fps, &texts));
    out.extend(craft::dead_spans(scene, &shots, fps));
    out.extend(physics::findings(scene, done, shape.frames, fps, shape.size, &phys));
    Ok((out, done, why))
}

/// Wall-clock budget for the camera pass of one scene.
const CAMERA_BUDGET_S: u64 = 60;

/// The camera readability checks of one scene (none when it has no camera block): the plan and the camera and text at
/// up to [`camera_inspect::MAX_SAMPLES`] frame times, all from the page runtime, judged by [`camera_inspect::analyze`].
fn camera_findings(sp: &mut ScenePage, scene: &str, frames: u32, fps: f64, last: bool) -> Result<Vec<Value>> {
    let plan = sp.eval("(window.__mosio && window.__mosio._cameraPlan && window.__mosio._cameraPlan()) || null")?;
    if plan.is_null() || frames == 0 {
        return Ok(Vec::new());
    }
    let plan: camera_inspect::Plan = serde_json::from_value(plan).context("reading the camera plan")?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(CAMERA_BUDGET_S);
    let mut samples = Vec::new();
    for f in camera_inspect::sample_frames(&plan, frames, fps) {
        anyhow::ensure!(std::time::Instant::now() < deadline, "the {CAMERA_BUDGET_S} s budget ended at frame {f}");
        sp.advance(f)?;
        let v = sp.eval(&format!("window.__mosio._cameraSample({})", f64::from(f) / fps))?;
        let mut s: camera_inspect::Sample = serde_json::from_value(v).context("reading a camera sample")?;
        s.t = f64::from(f) / fps;
        samples.push(s);
    }
    Ok(camera_inspect::analyze(scene, &plan, &samples, fps, f64::from(frames) / fps, last))
}

/// Frame 0 and its colour when it is one flat colour and frame `grace` is too (`grace` 0: frame 0 alone).
fn blank_opening(sp: &mut ScenePage, grace: u32) -> Result<Option<([u8; 3], crate::render::Frame)>> {
    let fr = sp.frame(0)?;
    let Some(c) = craft::blank_color(&fr.rgba) else { return Ok(None) };
    if grace > 0 && craft::blank_color(&sp.frame(grace)?.rgba).is_none() {
        return Ok(None);
    }
    Ok(Some((c, fr)))
}

fn beats(frames: u32) -> Vec<u32> {
    let last = frames.saturating_sub(1);
    let set: BTreeSet<u32> = [0.15, 0.5, 0.9].iter().map(|p| ((last as f64) * p).round() as u32).collect();
    set.into_iter().collect()
}

fn first_family(css: &str) -> String {
    css.split(',').next().unwrap_or("").trim().trim_matches(['"', '\'']).to_string()
}

const GENERIC: &[&str] =
    &["serif", "sans-serif", "monospace", "cursive", "fantasy", "system-ui", "ui-sans-serif", "ui-serif", "ui-monospace"];

/// Visible text that has no `data-mosio-id` on its element or any ancestor (an id on an HTML element or an SVG `<g>` covers
/// the text inside it), so no per-element check can see it: `{ count, samples }` with up to 5 selectors.
const UNIDENTIFIED_TEXT_JS: &str = include_str!("inspect/unidentified_text.js");

/// `W_TEXT_NO_ID` for one scene from the probe's `{ count, samples }` (none when every visible text is covered by an id).
fn no_id_finding(scene: &str, probe: &Value) -> Option<Value> {
    let count = probe["count"].as_u64().filter(|&c| c > 0)?;
    let samples: Vec<Value> = probe["samples"].as_array().cloned().unwrap_or_default().into_iter().take(5).collect();
    Some(json!({ "code": "W_TEXT_NO_ID", "severity": "warning", "scene": scene, "count": count, "samples": samples,
        "detail": format!("{count} visible text element(s) have no data-mosio-id on them or on an ancestor, so inspect cannot check them"),
        "fix": "run `mosio ids <project> --write`" }))
}

fn font_findings(sp: &ScenePage, elements: &[Value], frame: u32) -> Vec<Value> {
    let mut out = Vec::new();
    let _ = sp.cdp("DOM.enable", json!({}));
    let _ = sp.cdp("CSS.enable", json!({}));
    let Ok(doc) = sp.cdp("DOM.getDocument", json!({ "depth": 0 })) else { return out };
    let root = doc["root"]["nodeId"].clone();
    for e in elements.iter().filter(|e| e["text"].is_string() && e["visible"] == true) {
        let id = e["id"].as_str().unwrap_or("");
        let requested = first_family(e["font"].as_str().unwrap_or(""));
        if requested.is_empty() || GENERIC.contains(&requested.to_lowercase().as_str()) {
            continue;
        }
        let Ok(q) = sp.cdp("DOM.querySelector", json!({ "nodeId": root, "selector": format!("[data-mosio-id=\"{id}\"]") })) else {
            continue;
        };
        let Ok(f) = sp.cdp("CSS.getPlatformFontsForNode", json!({ "nodeId": q["nodeId"] })) else { continue };
        let used: Vec<String> = f["fonts"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x["familyName"].as_str().map(String::from)).collect())
            .unwrap_or_default();
        if !used.is_empty()
            && !used.iter().any(|u| u.eq_ignore_ascii_case(&requested) || u.to_lowercase().starts_with(&requested.to_lowercase()))
        {
            out.push(json!({ "code": "E_FONT_FALLBACK", "id": id, "frame": frame, "severity": "error",
                "detail": format!("requested \"{requested}\", rendered with {used:?}"),
                "fix": format!("declare an @font-face for \"{requested}\" with a file in assets/, or use a declared family") }));
        }
    }
    out
}

fn severity(code: &str) -> &'static str {
    if code.starts_with("W_") {
        "warning"
    } else if code.starts_with("I_") {
        "info"
    } else {
        "error"
    }
}

pub fn inspect(lock: &Path, project: &Path, scene: Option<&str>, out: Option<&Path>, o: &Opts, rv: &Review) -> Result<Value> {
    let p = Project::load_checked(project)?;
    let scenes: Option<Vec<String>> = scene.map(|s| vec![s.to_string()]);
    let (env, _) = crate::blender::project_env(lock, &p, project, o.render_quality, true, scenes.as_deref())?;
    let od = review::OutDir::open(project, out, "out/inspect")?;
    let mut sheet = review::Sheet::new()?;
    let mut motion_left = review::MOTION_TOTAL_FRAMES;
    // the motion pass's wall-clock pool: only motion probing draws from it, and each scene gets a fair share of what
    // is left (time a scene does not use goes back), so a slow first scene cannot leave the rest unprobed
    let mut motion_time = std::time::Duration::from_secs(review::MOTION_BUDGET_S);
    let mut motion_scenes = p.scenes.iter().filter(|s| scene.is_none_or(|x| x == s.id) && s.frames > 2).count() as u32;
    let server = AssetServer::start(project, &env.lib_dir, o.delays.clone(), &env.renders)?;
    let b = Browser::launch(&env.chrome, &env.extra_flags)?;
    let mut findings: Vec<Value> = Vec::new();
    let mut stills = Vec::new();
    let sources = review::Sources::load(&p, project);
    let fps = p.fps.num as f64 / p.fps.den.max(1) as f64;
    let canvas = (f64::from(p.width), f64::from(p.height));
    let mut crops = 0usize;
    let mut crops_skipped = 0usize;
    // static findings first (check)
    let deps = compile::all_deps(&p, project)?;
    let (errs, warns) = compile::dep_issues(&p, &deps);
    for i in errs.iter().chain(warns.iter()) {
        findings.push(json!({ "code": i.code, "severity": severity(i.code), "detail": i.message, "fix": i.fix, "source": "check" }));
    }
    findings.extend(craft::silent_film(&p));
    // the film opens on the first scene's frame 0 (judged when the HTML capture is the whole picture there)
    let opening = p.scenes.first().map(|s| s.id.as_str()).filter(|_| craft::first_frame_judged(&p));
    let starts = crate::notes::scene_starts(&p);
    let closing = p.scenes.last().map(|s| s.id.as_str());
    for (si, s) in p.scenes.iter().enumerate() {
        if scene.is_some_and(|x| x != s.id) {
            continue;
        }
        let ctx = SceneCtx::new(&p, s, &deps[&s.id], 1.0, o.timeout_ms, &o.capture);
        let mut sp = match ScenePage::open(&b, &server.origin, ctx.clone()) {
            Ok(sp) => sp,
            Err(e) => {
                findings.push(err_finding(&s.id, None, &e));
                continue;
            }
        };
        if o.direct_seek || s.seek_direct() {
            sp.direct_seek();
        }
        let bs = beats(s.frames);
        // under a camera the frame shows part of the stage on purpose: what the camera leaves outside is not off canvas
        // (the camera checks judge whether the text it frames is cut)
        let has_camera = sp
            .eval("!!(window.__mosio && window.__mosio._cameraPlan && window.__mosio._cameraPlan())")
            .ok()
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let mut seen = BTreeSet::new();
        let mut last_elements = Vec::new();
        let mut mid_hash = None;
        let mid = bs[bs.len() / 2];
        let mut failed = false;
        // framing: judged where the HTML capture is the whole picture (no video or image clip over the scene)
        let framed = framing::judged(&p, starts[si], s.frames);
        let mut bands = Vec::new();
        if opening == Some(s.id.as_str()) {
            // blank at frame 0 and still blank after the grace period (a fade-in from the background is deliberate)
            let grace = ((craft::BLANK_GRACE_S * fps).ceil() as u32).min(s.frames.saturating_sub(1));
            match blank_opening(&mut sp, grace) {
                Ok(Some((c, fr))) => {
                    let mut ff = craft::blank_first_frame(&s.id, c);
                    ff["evidence_image"] = json!(od.write(&format!("{}-00000.png", s.id), &fr.png)?);
                    findings.push(ff);
                }
                Ok(None) => {}
                Err(e) => {
                    findings.push(err_finding(&s.id, Some(0), &e));
                    failed = true;
                }
            }
        }
        for &f in &bs {
            if failed {
                break;
            }
            let fr = match sp.frame(f) {
                Ok(fr) => fr,
                Err(e) => {
                    findings.push(err_finding(&s.id, Some(f), &e));
                    failed = true;
                    break;
                }
            };
            let img = od.write(&format!("{}-{f:05}.png", s.id), &fr.png)?;
            sheet.add(&fr.png)?;
            if f == mid {
                mid_hash = Some(blake3::hash(&fr.rgba).to_hex().to_string());
            }
            if let Some(band) = framing::empty_band(&fr.rgba, p.width as usize, p.height as usize).filter(|_| framed) {
                bands.push(framing::Beat { frame: f, band, image: img.clone() });
            }
            let r = sp.eval(INSPECTOR_JS).context("running inspector")?;
            let elements = r["elements"].as_array().cloned().unwrap_or_default();
            for e in &elements {
                for fnd in e["findings"].as_array().into_iter().flatten() {
                    let code = fnd["code"].as_str().unwrap_or("");
                    // geometric findings at the first beat are usually entrance animations
                    if f == bs[0] && bs.len() > 1 && code != "W_LOW_CONTRAST" {
                        continue;
                    }
                    if has_camera && code == "E_OFF_CANVAS" {
                        continue;
                    }
                    if seen.insert((code.to_string(), e["id"].as_str().unwrap_or("").to_string())) {
                        let mut ff = json!({ "code": code, "severity": severity(code), "scene": s.id, "id": e["id"], "frame": f,
                            "time_s": (f as f64 / fps * 1000.0).round() / 1000.0,
                            "detail": fnd["detail"], "fix": fnd["fix"], "evidence_image": img });
                        for k in ["fix_options", "covered_by", "clipped_by", "card", "overflow_px", "ratio", "needed"] {
                            if !fnd[k].is_null() {
                                ff[k] = fnd[k].clone();
                            }
                        }
                        review::attach_source(&mut ff, &sources);
                        let rect =
                            fnd["rect"].as_array().filter(|a| a.len() == 4).map(|a| [0, 1, 2, 3].map(|i| a[i].as_f64().unwrap_or(0.0)));
                        if let Some(r) = rect {
                            ff["rect"] = json!(Rect { x: r[0], y: r[1], width: r[2], height: r[3] });
                            if rv.crops {
                                if crops >= MAX_CROPS {
                                    crops_skipped += 1;
                                } else {
                                    let name = format!("crops/{}", review::crop_name(&s.id, e["id"].as_str().unwrap_or(""), code));
                                    match review::crop_png(&fr.png, r, canvas).and_then(|b| od.write(&name, &b)) {
                                        Ok(c) => {
                                            ff["crop_image"] = json!(c);
                                            crops += 1;
                                        }
                                        Err(err) => ff["crop_error"] = json!(format!("{err:#}")),
                                    }
                                }
                            }
                        }
                        findings.push(ff);
                    }
                }
            }
            stills.push(json!({ "scene": s.id, "frame": f, "image": img, "boxes": elements.iter().map(|e| ElementBox::from_js(e, false)).collect::<Vec<_>>() }));
            last_elements = elements;
        }
        if !failed {
            findings.extend(framing::finding(&s.id, &bands, p.height as usize, fps));
            for mut ff in font_findings(&sp, &last_elements, *bs.last().unwrap()) {
                ff["scene"] = json!(s.id);
                review::attach_source(&mut ff, &sources);
                findings.push(ff);
            }
            match sp.eval(UNIDENTIFIED_TEXT_JS) {
                Ok(v) => findings.extend(no_id_finding(&s.id, &v)),
                Err(e) => findings.push(err_finding(&s.id, None, &e)),
            }
            // camera readability: solved at frame times with the runtime's own solver (scenes with a camera block only)
            match camera_findings(&mut sp, &s.id, s.frames, fps, closing == Some(s.id.as_str())) {
                Ok(list) => {
                    for mut ff in list {
                        review::attach_camera_source(&mut ff, &sources);
                        findings.push(ff);
                    }
                }
                Err(e) => findings.push(json!({ "code": "W_CAMERA_SKIPPED", "severity": "warning", "scene": s.id,
                    "detail": format!("the camera checks failed and were skipped: {e:#}"), "fix": "the beat checks are unaffected; re-run with --scene to retry" })),
            }
            for c in sp.console.drain(..) {
                findings.push(json!({ "code": "W_CONSOLE_ERROR", "severity": "warning", "scene": s.id, "detail": c, "fix": "fix the error logged by the scene script" }));
            }
        }
        sp.close();
        let share = motion_time / motion_scenes.max(1);
        if s.frames > 2 {
            motion_scenes = motion_scenes.saturating_sub(1);
        }
        if rv.motion && !failed && s.frames > 2 {
            let started = std::time::Instant::now();
            let deadline = started + share;
            let plan = review::motion_plan(s.frames, motion_left);
            if plan < 3 {
                findings.push(json!({ "code": "I_MOTION_CAPPED", "severity": "info", "scene": s.id, "frames": s.frames, "frames_probed": 0,
                    "detail": "the motion check skipped this scene: the project-wide frame budget is used up", "fix": "run `mosio inspect --scene <id> --motion` for the scenes that matter" }));
            } else {
                let r = ScenePage::open(&b, &server.origin, ctx.clone()).and_then(|mut m| {
                    let shape = SceneShape {
                        frames: s.frames,
                        last: closing == Some(s.id.as_str()),
                        media: craft::media_moving(&p, starts[si], s.frames),
                        size: canvas,
                    };
                    let r = motion_findings(&mut m, &s.id, &shape, plan, fps, rv.jump_px, deadline);
                    m.close();
                    r
                });
                motion_time = motion_time.saturating_sub(started.elapsed());
                match r {
                    Ok((list, done, why)) => {
                        motion_left = motion_left.saturating_sub(done);
                        for mut ff in list {
                            review::attach_source(&mut ff, &sources);
                            findings.push(ff);
                        }
                        if done < s.frames || why.is_some() {
                            let reason = why.map_or_else(
                                || format!("a scene is probed for at most {} frames", review::MOTION_SCENE_FRAMES),
                                |w| format!("probing stopped because {w}"),
                            );
                            findings.push(json!({ "code": "I_MOTION_CAPPED", "severity": "info", "scene": s.id, "frames": s.frames, "frames_probed": done,
                                "detail": format!("the motion check covered {done} of {} frames and was limited: {reason}", s.frames),
                                "fix": "split the scene, or inspect it alone with --scene; later frames were not checked" }));
                        }
                    }
                    Err(e) => findings.push(json!({ "code": "W_MOTION_SKIPPED", "severity": "warning", "scene": s.id,
                        "detail": format!("the motion check failed and was skipped: {e:#}"), "fix": "the beat checks above are unaffected; re-run with --scene to retry" })),
                }
            }
        }
        // determinism canary: the mid beat on a fresh page must be identical
        if let Some(h) = mid_hash {
            let mut fresh = ScenePage::open(&b, &server.origin, ctx)?;
            // the same seek as the beat (direct or replay): entropy, the wall clock or external state still differ
            if o.direct_seek || s.seek_direct() {
                fresh.direct_seek();
            }
            match fresh.frame(mid) {
                Ok(fr) if blake3::hash(&fr.rgba).to_hex().to_string() != h => findings.push(json!({
                    "code": "E_NONDETERMINISTIC", "severity": "error", "scene": s.id, "frame": mid,
                    "detail": "the same frame rendered on a fresh page differs (unseeded entropy, wall clock or external state)",
                    "fix": "use Math.random, __mosio.random or crypto.getRandomValues (seeded) and scene time instead of workers, blob URL ids, the animation clock or external state" })),
                Ok(_) => {}
                Err(e) => findings.push(err_finding(&s.id, Some(mid), &e)),
            }
            fresh.close();
        }
    }
    let sheet = match sheet.len() {
        0 => None,
        _ => match sheet.finish().and_then(|b| od.write("contact-sheet.png", &b)) {
            Ok(p) => Some(p),
            Err(e) => {
                findings.push(json!({ "code": "W_CONTACT_SHEET_FAILED", "severity": "warning", "detail": format!("{e:#}"),
                    "fix": "check that ffmpeg is installed and the output directory is writable" }));
                None
            }
        },
    };
    let count = |s: &str| findings.iter().filter(|f| severity_of(f) == s).count();
    let (errors, warnings, infos) = (count("error"), count("warning"), count("info"));
    let mut res = json!({ "ok": errors == 0, "errors": errors, "warnings": warnings, "info": infos, "findings": findings, "stills": stills, "contact_sheet": sheet });
    if crops_skipped > 0 {
        res["crops_truncated"] = json!(crops_skipped);
    }
    Ok(res)
}

fn err_finding(scene: &str, frame: Option<u32>, e: &anyhow::Error) -> Value {
    let msg = format!("{e:#}");
    let code = crate::render::error_code(e).unwrap_or_else(|| "E_RENDER".into());
    let fix = match code.as_str() {
        "E_BARRIER_TIMEOUT" => "a font, image, video or delayFrame handle never became ready; see the pending list",
        "E_ASSET_DECODE" => "the file is corrupt or not a supported format; replace it",
        "E_UNDECLARED_READ" => "declare the file in mosio.json assets, or remove the request (pages have no network)",
        "E_SCENE_SCRIPT_ERROR" => "fix the exception in the scene script",
        "E_SCRIPT_LOAD" => {
            "a script the scene loads did not load (the detail names it), so its timeline never ran: fix the path, or list the library in mosio.json libraries and load it from /_lib/<name>@<version>/"
        }
        "E_STYLESHEET_LOAD" => {
            "a stylesheet the scene links did not load (the detail names it): fix the path or declare the file in mosio.json assets"
        }
        _ => "see detail",
    };
    json!({ "code": code, "severity": "error", "scene": scene, "frame": frame, "detail": msg, "fix": fix })
}

/// One scene and the scene-local frames a batch preview takes of it (`--at SCENE=F[,F...]`).
pub type SceneFrames = (String, Vec<u32>);

/// Parse `SCENE=F[,F...]` (frames are scene-local numbers).
pub fn parse_at(spec: &str) -> Result<SceneFrames> {
    let bad = || anyhow::anyhow!("E_FRAME_RANGE: --at expects SCENE=FRAME[,FRAME...], got '{spec}'");
    let (scene, frames) = spec.split_once('=').ok_or_else(bad)?;
    anyhow::ensure!(!scene.trim().is_empty(), "{}", bad());
    let frames = frames.split(',').map(|x| x.trim().parse::<u32>()).collect::<Result<Vec<_>, _>>().map_err(|_| bad())?;
    Ok((scene.trim().to_string(), frames))
}

/// `mosio preview`: stills at `frames` (or the beats) of one scene or all; with `at`, an explicit frame list per
/// scene (the Storyboard: one still for each of several scenes in one run, scenes rendered in parallel).
pub fn preview(
    lock: &Path,
    project: &Path,
    scene: Option<&str>,
    frames: Option<&str>,
    at: &[SceneFrames],
    out: Option<&Path>,
    o: &Opts,
) -> Result<Value> {
    if !at.is_empty() {
        anyhow::ensure!(scene.is_none() && frames.is_none(), "E_ARGS: --at replaces --scene and --frames");
        let total: usize = at.iter().map(|(_, l)| l.len()).sum();
        anyhow::ensure!(
            total <= review::MAX_STILLS && at.iter().all(|(_, l)| !l.is_empty()),
            "E_FRAME_RANGE: --at lists {total} frames in all (1..={} a preview takes, at least one per scene)",
            review::MAX_STILLS
        );
        let known: BTreeSet<String> = Project::load_checked(project)?.scenes.iter().map(|s| s.id.clone()).collect();
        for (s, _) in at {
            anyhow::ensure!(known.contains(s), "E_SCENE: no scene {s}");
        }
        // the sets are per scene: a scene named twice gets the union, in the order given
        let wanted: std::collections::HashMap<&str, Vec<u32>> = at.iter().fold(Default::default(), |mut m, (s, l)| {
            m.entry(s.as_str()).or_default().extend(l);
            m
        });
        let mut v = capture_stills(lock, project, None, out, o, "out/preview", None, true, |_, s| match wanted.get(s.id.as_str()) {
            Some(l) => l.iter().map(|&f| (f, Vec::new())).collect(),
            None => Vec::new(),
        })?;
        // keep the order the caller listed the scenes in
        if let Some(a) = v["stills"].as_array_mut() {
            let rank = |x: &Value| at.iter().position(|(s, _)| Some(s.as_str()) == x["scene"].as_str()).unwrap_or(usize::MAX);
            a.sort_by_key(rank);
        }
        return Ok(v);
    }
    let explicit: Option<Vec<u32>> = match frames {
        Some(spec) => Some(
            spec.split(',')
                .map(|x| x.trim().parse::<u32>())
                .collect::<Result<_, _>>()
                .context("E_FRAME_RANGE: --frames expects a comma list of frame numbers")?,
        ),
        None => None,
    };
    if let Some(l) = &explicit {
        anyhow::ensure!(
            l.len() <= review::MAX_STILLS,
            "E_FRAME_RANGE: --frames lists {} frames, more than the {} a preview takes",
            l.len(),
            review::MAX_STILLS
        );
    }
    capture_stills(lock, project, scene, out, o, "out/preview", None, true, |_, s| match &explicit {
        Some(l) => l.iter().map(|&f| (f, Vec::new())).collect(),
        None => beats(s.frames).into_iter().map(|f| (f, Vec::new())).collect(),
    })
}

/// `mosio stills`: a contact sheet at time anchors (`scene.start`, `scene.end`, `transition.start`, `transition.end`,
/// a frame number, or seconds such as `1.5s`), one tile per distinct frame in scene order.
pub fn stills(lock: &Path, project: &Path, at: &str, scene: Option<&str>, out: Option<&Path>, o: &Opts) -> Result<Value> {
    let anchors = review::parse_anchors(at)?;
    let used: std::cell::RefCell<BTreeSet<String>> = Default::default();
    let mut v = capture_stills(lock, project, scene, out, o, "out/stills", Some(review::MAX_STILLS), true, |p, s| {
        let l = review::scene_frames(&anchors, p, s);
        used.borrow_mut().extend(l.iter().flat_map(|(_, a)| a.iter().cloned()));
        l
    })?;
    let unresolved: Vec<String> = anchors.iter().map(review::Anchor::label).filter(|l| !used.borrow().contains(l)).collect();
    anyhow::ensure!(
        !v["stills"].as_array().is_some_and(Vec::is_empty),
        "E_ANCHOR: none of the anchors ({at}) resolve in this project (transition anchors need a transition)"
    );
    v["anchors"] = json!(anchors.iter().map(review::Anchor::label).collect::<Vec<_>>());
    v["unresolved"] = json!(unresolved);
    Ok(v)
}

/// One frame of one scene (scene-local) with the boxes of its `data-mosio-id` elements: what `mosio notes add` captures.
pub fn frame_boxes(lock: &Path, project: &Path, scene: &str, frame: u32, o: &Opts) -> Result<(crate::render::Frame, Vec<ElementBox>)> {
    let p = Project::load_checked(project)?;
    let s = p.scenes.iter().find(|s| s.id == scene).with_context(|| format!("E_SCENE: no scene {scene}"))?;
    let scenes = vec![scene.to_string()];
    let (env, _) = crate::blender::project_env(lock, &p, project, o.render_quality, true, Some(&scenes))?;
    let server = AssetServer::start(project, &env.lib_dir, o.delays.clone(), &env.renders)?;
    let b = Browser::launch(&env.chrome, &env.extra_flags)?;
    let deps = compile::all_deps(&p, project)?;
    let mut sp = ScenePage::open(&b, &server.origin, SceneCtx::new(&p, s, &deps[&s.id], 1.0, o.timeout_ms, &o.capture))?;
    sp.replay_progress();
    if o.direct_seek || s.seek_direct() {
        sp.direct_seek();
    }
    let fr = sp.frame(frame.min(s.frames.saturating_sub(1)))?;
    let r = sp.eval(INSPECTOR_JS)?;
    let boxes = r["elements"].as_array().into_iter().flatten().map(|e| ElementBox::from_js(e, false)).collect();
    sp.close();
    Ok((fr, boxes))
}

/// Plan the frames of every scene before a browser starts. `cap` bounds the total (`stills`, whose count comes from
/// the operator's list); default `preview` passes `None`: its frame set is the beats, three per scene, however many scenes.
fn plan_stills(
    p: &Project,
    scene: Option<&str>,
    cap: Option<usize>,
    pick: impl Fn(&Project, &crate::project::Scene) -> FramePlan,
) -> Result<Vec<(usize, FramePlan)>> {
    let mut plan = Vec::new();
    let mut total = 0usize;
    for (i, s) in p.scenes.iter().enumerate() {
        if scene.is_some_and(|x| x != s.id) {
            continue;
        }
        let mut list: FramePlan = Vec::new();
        for (f, a) in pick(p, s) {
            match list.iter_mut().find(|(g, _)| *g == f) {
                Some((_, labels)) => labels.extend(a),
                None => list.push((f, a)),
            }
        }
        total += list.len();
        if let Some(cap) = cap {
            anyhow::ensure!(total <= cap, "E_STILLS_LIMIT: more than {cap} stills requested; list fewer frames or anchors, or use --scene");
        }
        if !list.is_empty() {
            plan.push((i, list));
        }
    }
    Ok(plan)
}

/// Shared by `preview`, `stills` and `review-sheet`: render the frames `pick` names for each scene, with element boxes
/// and (when `contact_sheet`) a contact sheet. Frames of a scene are taken in increasing order (one sequential page per
/// scene).
#[expect(clippy::too_many_arguments, reason = "capture settings are passed explicitly to keep the stills pipeline free of shared state")]
pub(crate) fn capture_stills(
    lock: &Path,
    project: &Path,
    scene: Option<&str>,
    out: Option<&Path>,
    o: &Opts,
    default_out: &str,
    cap: Option<usize>,
    contact_sheet: bool,
    pick: impl Fn(&Project, &crate::project::Scene) -> Vec<(u32, Vec<String>)>,
) -> Result<Value> {
    let p = Project::load_checked(project)?;
    let scenes: Option<Vec<String>> = scene.map(|s| vec![s.to_string()]);
    let (env, _) = crate::blender::project_env(lock, &p, project, o.render_quality, true, scenes.as_deref())?;
    let od = review::OutDir::open(project, out, default_out)?;
    let plan = plan_stills(&p, scene, cap, pick)?;
    let server = AssetServer::start(project, &env.lib_dir, o.delays.clone(), &env.renders)?;
    let deps = compile::all_deps(&p, project)?;
    let fps = p.fps.num as f64 / p.fps.den.max(1) as f64;
    // Scenes are independent pages: a small pool of browsers takes them in plan order, so one slow scene never
    // holds the others, and each scene reports as soon as it is done.
    let (workers, _) = crate::export::choose_workers(o.workers, plan.len());
    // longest replays first: the scene that needs the most frames starts first, the short ones fill the gaps
    let mut order: Vec<usize> = (0..plan.len()).collect();
    order.sort_by_key(|&k| std::cmp::Reverse(plan[k].1.iter().map(|(f, _)| *f).max().unwrap_or(0)));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failed = std::sync::atomic::AtomicBool::new(false);
    type SceneOut = (Vec<Value>, Vec<std::sync::Arc<[u8]>>, Vec<crate::palette::Grid>);
    let done: std::sync::Mutex<Vec<Option<SceneOut>>> = std::sync::Mutex::new((0..plan.len()).map(|_| None).collect());
    let total: usize = plan.iter().map(|(_, l)| l.len()).sum();
    let count = std::sync::atomic::AtomicUsize::new(0);
    let results: Vec<Result<()>> = std::thread::scope(|sc| {
        let hs: Vec<_> = (0..workers)
            .map(|_| {
                sc.spawn(|| -> Result<()> {
                    let mut browser: Option<Browser> = None;
                    loop {
                        let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if n >= plan.len() || failed.load(std::sync::atomic::Ordering::Relaxed) {
                            return Ok(());
                        }
                        let k = order[n];
                        let mut run = || -> Result<SceneOut> {
                            if browser.is_none() {
                                browser = Some(Browser::launch(&env.chrome, &env.extra_flags)?);
                            }
                            let b = browser.as_ref().expect("launched above");
                            let (i, list) = &plan[k];
                            let s = &p.scenes[*i];
                            let mut sp =
                                ScenePage::open(b, &server.origin, SceneCtx::new(&p, s, &deps[&s.id], 1.0, o.timeout_ms, &o.capture))?;
                            sp.fast_replay();
                            sp.replay_progress();
                            if o.direct_seek || s.seek_direct() {
                                sp.direct_seek();
                            }
                            let (mut out, mut pngs, mut grids) = (Vec::new(), Vec::new(), Vec::new());
                            for (f, anchors) in list {
                                let fr = sp.frame((*f).min(s.frames - 1))?;
                                let img = od.write(&format!("{}-{f:05}.png", s.id), &fr.png)?;
                                let r = sp.eval(INSPECTOR_JS)?;
                                let boxes: Vec<ElementBox> =
                                    r["elements"].as_array().into_iter().flatten().map(|e| ElementBox::from_js(e, true)).collect();
                                let mut st = json!({ "scene": s.id, "frame": f, "time_s": (*f as f64 / fps * 1000.0).round() / 1000.0,
                                    "image": img, "boxes": boxes, "hash": blake3::hash(&fr.rgba).to_hex().to_string(),
                                    "seek": if sp.seeks_directly() { "direct" } else { "replay" } });
                                if !anchors.is_empty() {
                                    st["anchors"] = json!(anchors);
                                }
                                if let Some(g) = crate::palette::grid(&fr.rgba, p.width, p.height) {
                                    st["palette"] = crate::palette::measure(&[&g]);
                                    grids.push(g);
                                }
                                out.push(st);
                                if contact_sheet {
                                    pngs.push(fr.png);
                                }
                            }
                            sp.close();
                            Ok((out, pngs, grids))
                        };
                        match run() {
                            Ok(r) => {
                                let n = count.fetch_add(r.0.len(), std::sync::atomic::Ordering::Relaxed) + r.0.len();
                                if let Some(pr) = &o.progress {
                                    for st in &r.0 {
                                        pr.0(json!({ "event": "still", "still": st, "done": n, "total": total }));
                                    }
                                }
                                done.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[k] = Some(r);
                            }
                            Err(e) => {
                                failed.store(true, std::sync::atomic::Ordering::Relaxed);
                                return Err(e);
                            }
                        }
                    }
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(anyhow::anyhow!("E_PANIC: a still worker panicked")))).collect()
    });
    for r in results {
        r?;
    }
    let mut stills = Vec::new();
    let mut grids = Vec::new();
    let mut sheet = review::Sheet::new()?;
    for (st, pngs, gs) in done.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner).into_iter().flatten() {
        stills.extend(st);
        grids.extend(gs);
        if contact_sheet {
            for png in pngs {
                sheet.add(&png)?;
            }
        }
    }
    let mut res = json!({ "ok": true, "stills": stills, "contact_sheet": null });
    if !grids.is_empty() {
        res["palette"] = crate::palette::measure(&grids.iter().collect::<Vec<_>>());
    }
    if sheet.len() > 0 {
        match sheet.finish().and_then(|b| od.write("contact-sheet.png", &b)) {
            Ok(p) => res["contact_sheet"] = json!(p),
            Err(e) => {
                res["warnings"] = json!([{ "code": "W_CONTACT_SHEET_FAILED", "severity": "warning", "detail": format!("{e:#}"),
                    "fix": "check that ffmpeg is installed and the output directory is writable" }]);
            }
        }
    }
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unidentified_text_is_one_scene_warning_with_samples() {
        assert!(no_id_finding("s", &json!({ "count": 0, "samples": [] })).is_none());
        let f = no_id_finding("s", &json!({ "count": 7, "samples": ["p.a: x", "text#t: y", "b", "i", "u", "extra"] })).unwrap();
        assert_eq!((f["code"].as_str(), f["scene"].as_str(), f["count"].as_u64()), (Some("W_TEXT_NO_ID"), Some("s"), Some(7)));
        assert_eq!(f["samples"].as_array().unwrap().len(), 5);
        assert_eq!(f["fix"], "run `mosio ids <project> --write`");
        assert_eq!(severity("W_TEXT_NO_ID"), "warning");
    }

    #[test]
    fn the_no_id_code_is_documented() {
        for doc in [include_str!("../../../docs/CLI.md"), include_str!("../../../docs/TROUBLESHOOTING.md")] {
            assert!(doc.contains("`W_TEXT_NO_ID`"));
        }
    }

    #[test]
    fn boxes_serialize_rect_as_an_object() {
        let e = json!({ "id": "a/t", "rect": [1.5, 2.0, 30.0, 4.0], "visible": true, "text": "Hi", "findings": [] });
        let v = serde_json::to_value(ElementBox::from_js(&e, false)).unwrap();
        assert_eq!(v, json!({ "id": "a/t", "rect": { "x": 1.5, "y": 2.0, "width": 30.0, "height": 4.0 }, "visible": true }));
        let t = serde_json::to_value(ElementBox::from_js(&e, true)).unwrap();
        assert_eq!((t["text"].as_str(), t["text_overflow"].as_bool()), (Some("Hi"), Some(false)));
    }

    #[test]
    fn default_preview_plans_every_scene_but_stills_are_capped() {
        let scenes: Vec<Value> = (0..25).map(|i| json!({ "id": format!("s{i}"), "src": format!("s{i}.html"), "frames": 60 })).collect();
        let p: Project = serde_json::from_value(json!({ "mosio": 0, "name": "t", "width": 1280, "height": 720, "fps": 30, "seed": 1,
            "libraries": [], "shared": [], "assets": [], "scenes": scenes, "transitions": [], "audio": [] }))
        .unwrap();
        let by_beats = |_: &Project, s: &crate::project::Scene| beats(s.frames).into_iter().map(|f| (f, Vec::new())).collect::<FramePlan>();
        let plan = plan_stills(&p, None, None, by_beats).unwrap();
        assert_eq!((plan.len(), plan.iter().map(|(_, l)| l.len()).sum::<usize>()), (25, 75));
        let e = plan_stills(&p, None, Some(review::MAX_STILLS), by_beats).unwrap_err().to_string();
        assert!(e.starts_with("E_STILLS_LIMIT"), "{e}");
        assert!(plan_stills(&p, Some("s3"), Some(review::MAX_STILLS), by_beats).is_ok());
    }

    #[test]
    fn at_names_a_scene_and_its_frames() {
        assert_eq!(parse_at("hook=150").unwrap(), ("hook".to_string(), vec![150]));
        assert_eq!(parse_at(" demo = 3, 40 ").unwrap(), ("demo".to_string(), vec![3, 40]));
        for bad in ["hook", "=5", "hook=", "hook=a", "hook=1,,2"] {
            assert!(parse_at(bad).unwrap_err().to_string().starts_with("E_FRAME_RANGE"), "{bad}");
        }
    }

    #[test]
    fn beats_are_unique_and_inside_the_scene() {
        assert_eq!(beats(100), vec![15, 50, 89]);
        assert_eq!(beats(1), vec![0]);
    }

    #[test]
    fn first_family_strips_quotes_and_fallbacks() {
        assert_eq!(first_family("\"Mosio Missing Display\", sans-serif"), "Mosio Missing Display");
        assert_eq!(first_family("Inter"), "Inter");
    }
}
