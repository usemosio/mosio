//! Named time points (docs/design/TIME-EVENTS.md): `__mosio.at(label, seconds)` in scene code, hand-tuned overrides in
//! the project-level `timing.json` (`mosio.timing/1`).
//!
//! The scene code keeps its defaults; an override moves one point of one scene. Overrides are render inputs: a scene's
//! entry is given to the page as `__MOSIO_CFG.timing` (render, frames, inspect and the bridge's preview origin alike)
//! and joins the scene's cache key when it is not empty. The labels themselves are discovered at run time: the page
//! runtime records every `at` call made while the scene settles at frame 0, and `mosio scene times` reports them.
//!
//! The edit (`mosio edit P time-point …`) is one transaction under the project lock, like `scene-move`: verify the
//! base, rewrite `timing.json` atomically, record the op and commit a revision; a failed commit restores the file.

use crate::project::Project;
use crate::revision::{self, Base, CommitMeta};
use anyhow::{Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

pub const FILE: &str = "timing.json";
pub const SCHEMA: &str = "mosio.timing/1";
/// labels per scene
pub const MAX_LABELS: usize = 256;
const MAX_FILE_BYTES: u64 = 1 << 20;

/// label -> seconds from the start of the scene
pub type SceneTimes = BTreeMap<String, f64>;
/// scene id -> its overrides
pub type Overrides = BTreeMap<String, SceneTimes>;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Doc {
    schema: String,
    #[serde(default)]
    scenes: Overrides,
}

/// The same rule as the page runtime's `at` (runtime.js): 1 to 64 of letters, digits, `.`, `_`, `-`, starting with a
/// letter or digit.
pub fn check_label(label: &str) -> Result<()> {
    let b = label.as_bytes();
    let ok = !b.is_empty()
        && b.len() <= 64
        && b[0].is_ascii_alphanumeric()
        && b.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'));
    ensure!(ok, "E_TIME_LABEL: time point label {label:?} must be 1-64 letters, digits, '.', '_' or '-', starting with a letter or digit");
    Ok(())
}

fn check_doc(d: &Doc) -> Result<()> {
    ensure!(d.schema == SCHEMA, "E_TIMING_FORMAT: {FILE} has schema {:?}; this engine reads {SCHEMA}", d.schema);
    for (scene, times) in &d.scenes {
        ensure!(times.len() <= MAX_LABELS, "E_TIMING_FORMAT: {FILE}: scene {scene} has {} overrides, at most {MAX_LABELS}", times.len());
        for (label, v) in times {
            check_label(label).map_err(|e| anyhow!("E_TIMING_FORMAT: {FILE}: scene {scene}: {e:#}"))?;
            ensure!(v.is_finite() && *v >= 0.0, "E_TIMING_FORMAT: {FILE}: {scene}/{label} = {v} must be a finite number of seconds >= 0");
        }
    }
    Ok(())
}

/// Every override of the project. No file is no overrides; a malformed file is `E_TIMING_FORMAT`. Read without
/// following a symlink and size-capped, like the other project-owned state.
pub fn load(dir: &Path) -> Result<Overrides> {
    match crate::safefs::Root::open(dir)?.read(Path::new(FILE), MAX_FILE_BYTES)? {
        Some(bytes) => parse(&bytes),
        None => Ok(Overrides::new()),
    }
}

/// Parse and validate the bytes of a `timing.json` (the working file or a revision's blob).
pub fn parse(bytes: &[u8]) -> Result<Overrides> {
    let d: Doc = serde_json::from_slice(bytes).map_err(|e| anyhow!("E_TIMING_FORMAT: {FILE} is not a {SCHEMA} document: {e}"))?;
    check_doc(&d)?;
    Ok(d.scenes.into_iter().filter(|(_, t)| !t.is_empty()).collect())
}

/// The file as written by mosio: pretty, sorted keys, trailing newline.
fn render(o: &Overrides) -> Result<String> {
    let d = Doc { schema: SCHEMA.into(), scenes: o.clone() };
    Ok(serde_json::to_string_pretty(&d)? + "\n")
}

/// A scene's length in seconds (`frames / fps`).
pub fn scene_seconds(p: &Project, scene: &str) -> Option<f64> {
    p.scenes.iter().find(|s| s.id == scene).map(|s| s.frames as f64 * p.fps.den as f64 / p.fps.num.max(1) as f64)
}

/// Parse a CLI value: seconds (`1.25`, `1.25s`), frames (`38f`) or `reset`/`clear` (None).
pub fn parse_value(v: &str, p: &Project) -> Result<Option<f64>> {
    if matches!(v, "reset" | "clear") {
        return Ok(None);
    }
    let bad = || anyhow!("E_TIME_VALUE: {v:?} is not a time (seconds such as 1.25 or 1.25s, frames such as 38f, or reset)");
    let s = if let Some(f) = v.strip_suffix('f') {
        ensure!(!f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()), "{}", bad());
        f.parse::<u64>().map_err(|_| bad())? as f64 * p.fps.den as f64 / p.fps.num.max(1) as f64
    } else {
        let n = v.strip_suffix('s').unwrap_or(v);
        ensure!(!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit() || b == b'.'), "{}", bad());
        n.parse::<f64>().map_err(|_| bad())?
    };
    Ok(Some(s))
}

/// Microsecond resolution keeps the file readable; the stored number is what both preview and render use.
fn round_us(s: f64) -> f64 {
    (s * 1e6).round() / 1e6
}

/// Set (or with `None`, clear) one override in memory and validate it against the scene. Returns `(from, to)`.
pub fn apply(o: &mut Overrides, p: &Project, scene: &str, label: &str, value: Option<f64>) -> Result<(Option<f64>, Option<f64>)> {
    check_label(label)?;
    let dur = scene_seconds(p, scene).ok_or_else(|| {
        anyhow!("E_UNKNOWN_SCENE: no scene '{scene}' (scenes: {})", p.scenes.iter().map(|s| s.id.as_str()).collect::<Vec<_>>().join(", "))
    })?;
    let value = value.map(round_us);
    if let Some(v) = value {
        ensure!(
            v.is_finite() && (0.0..=dur).contains(&v),
            "E_TIME_RANGE: {scene}/{label} = {v}s is outside the scene: allowed 0s to {dur}s ({} frames at {} fps)",
            p.scenes.iter().find(|s| s.id == scene).map_or(0, |s| s.frames),
            p.fps
        );
    }
    let times = o.entry(scene.to_string()).or_default();
    let from = match value {
        Some(v) => times.insert(label.to_string(), v),
        None => times.remove(label),
    };
    ensure!(times.len() <= MAX_LABELS, "E_TIMING_FORMAT: scene {scene} would have more than {MAX_LABELS} overrides");
    if times.is_empty() {
        o.remove(scene);
    }
    Ok((from, value))
}

/// Write the overrides (removing the file when there are none). Under the caller's project lock.
fn write(dir: &Path, o: &Overrides) -> Result<()> {
    if o.is_empty() {
        if dir.join(FILE).exists() {
            crate::safefs::Root::open(dir)?.remove_file(Path::new(FILE))?;
        }
        return Ok(());
    }
    revision::atomic_write(dir, &dir.join(FILE), render(o)?.as_bytes())
}

/// `mosio edit P time-point SCENE LABEL VALUE`: base required, one revision per change. The JSON is the CLI result.
pub fn run(dir: &Path, scene: &str, label: &str, value: &str, base: &Base, meta: &CommitMeta) -> Result<Value> {
    ensure!(
        base.tree.is_some() || base.rev.is_some(),
        "E_BASE_REQUIRED: time-point edits need --base-tree or --base-rev (a time is only meaningful against the timeline you read)"
    );
    revision::guarded(dir, base, |st| {
        let p = Project::load_single(dir)?;
        let v = parse_value(value, &p)?;
        let old_bytes = crate::safefs::Root::open(dir)?.read(Path::new(FILE), MAX_FILE_BYTES)?;
        let mut o = p.timing.clone();
        let (from, to) = apply(&mut o, &p, scene, label, v)?;
        let edited = json!({ "op": "time-point", "scene": scene, "label": label, "from": from, "to": to, "changed": from != to });
        if from == to {
            return Ok(json!({ "ok": true, "edited": edited, "revision": null, "tree": revision::tree_token(dir)? }));
        }
        write(dir, &o)?;
        let mut note = edited.clone();
        if let Some(a) = &meta.author {
            note["author"] = json!(a);
        }
        let message = match to {
            Some(t) => format!("time-point {scene}/{label} to {t}s"),
            None => format!("time-point {scene}/{label} reset"),
        };
        let pending = std::fs::read(dir.join(revision::PENDING_OPS)).ok();
        match revision::note_op(dir, note).and_then(|()| st.commit_with(&message, meta)) {
            Ok((rev, created)) => Ok(json!({ "ok": true, "edited": edited, "revision": { "id": rev.id, "created": created },
                    "tree": revision::tree_token(dir)?, "next": "mosio plan (only this scene is re-rendered), then mosio render" })),
            Err(e) => {
                // best effort, under the lock: the commit error is the one the caller needs
                let restored = match &old_bytes {
                    Some(b) => revision::atomic_write(dir, &dir.join(FILE), b),
                    None => crate::safefs::Root::open(dir).and_then(|r| r.remove_file(Path::new(FILE))),
                };
                let ops = dir.join(revision::PENDING_OPS);
                match pending {
                    Some(p) => revision::atomic_write(dir, &ops, &p).ok(),
                    None => std::fs::remove_file(&ops).ok(),
                };
                match restored {
                    Ok(()) => Err(e),
                    Err(r) => Err(e.context(format!("and restoring {FILE} failed: {r:#}"))),
                }
            }
        }
    })
}

/// `mosio check` warnings: overrides for scenes that no longer exist, and overrides past the end of a scene that was
/// shortened after they were set.
pub fn check_warnings(p: &Project) -> Vec<crate::project::Issue> {
    let mut out = Vec::new();
    for (scene, times) in &p.timing {
        let Some(dur) = scene_seconds(p, scene) else {
            out.push(crate::project::Issue {
                code: "W_TIMING_SCENE",
                message: format!("{FILE} has overrides for scene '{scene}', which mosio.json does not declare"),
                fix: format!("remove them (mosio edit … time-point {scene} LABEL reset) or restore the scene"),
            });
            continue;
        };
        for (label, v) in times.iter().filter(|(_, v)| **v > dur) {
            out.push(crate::project::Issue {
                code: "W_TIME_RANGE",
                message: format!("{scene}/{label} is overridden to {v}s, after the end of the scene ({dur}s)"),
                fix: format!("move it (mosio edit … time-point {scene} {label} SECONDS) or reset it"),
            });
        }
    }
    out
}

/// A scene's report from what the runtime declared (`_timePoints()`), with the lint warnings.
pub fn scene_report(p: &Project, scene: &str, reported: &Value) -> Value {
    let dur = scene_seconds(p, scene).unwrap_or(0.0);
    let frames = p.scenes.iter().find(|s| s.id == scene).map_or(0, |s| s.frames);
    let points = reported["points"].as_array().cloned().unwrap_or_default();
    let unknown = reported["unknown"].as_array().cloned().unwrap_or_default();
    let mut warnings = Vec::new();
    for u in unknown.iter().filter_map(Value::as_str) {
        warnings.push(json!({ "code": "W_TIME_LABEL_UNKNOWN",
            "message": format!("{FILE} overrides {scene}/{u}, but the scene declares no time point '{u}' (the override is ignored)"),
            "fix": format!("reset it (mosio edit … time-point {scene} {u} reset) or declare it with __mosio.at(\"{u}\", seconds)") }));
    }
    let num = |v: &Value, k: &str| v[k].as_f64().unwrap_or(0.0);
    for pt in points.iter().filter(|pt| pt["overridden"] == true) {
        let (d, v) = (num(pt, "default"), num(pt, "value"));
        if dur > 0.0 && (v - d).abs() > dur / 4.0 {
            warnings.push(json!({ "code": "W_TIME_FAR",
                "message": format!("{scene}/{} is moved {:.3}s from its default {d}s (more than a quarter of the scene)", pt["label"].as_str().unwrap_or(""), v - d),
                "fix": "check the override, or change the default in the scene code" }));
        }
    }
    let order = |key: &str| {
        let mut v: Vec<(f64, usize)> = points.iter().enumerate().map(|(i, pt)| (num(pt, key), i)).collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        v.into_iter().map(|(_, i)| i).collect::<Vec<_>>()
    };
    if order("default") != order("value") {
        let names =
            |key: &str| order(key).iter().map(|&i| points[i]["label"].as_str().unwrap_or("").to_string()).collect::<Vec<_>>().join(", ");
        warnings.push(json!({ "code": "W_TIME_REORDER",
            "message": format!("the overrides reorder the time points of {scene}: {} by default, {} now", names("default"), names("value")),
            "fix": "intended? otherwise move the handle back past its neighbour" }));
    }
    for l in reported["late"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        warnings.push(json!({ "code": "W_TIME_LATE",
            "message": format!("{scene}/{l} is first declared after frame 0 (in seek code), so a timeline cannot show a handle for it"),
            "fix": format!("call __mosio.at(\"{l}\", seconds) once when the scene loads and keep the value") }));
    }
    json!({ "scene": scene, "frames": frames, "duration_s": dur, "complete": true, "points": points, "unknown": unknown, "warnings": warnings })
}

/// A scene whose points could not be read without starting work `scene times` must not start (a missing render).
pub fn incomplete_report(p: &Project, scene: &str, reason: &str) -> Value {
    let mut v = scene_report(p, scene, &json!({ "points": [], "unknown": [] }));
    v["complete"] = json!(false);
    v["reason"] = json!(reason);
    v
}

#[cfg(test)]
mod tests {
    #[test]
    fn extreme_values_are_refused_not_panics() {
        let d = project(None);
        let p = Project::load(&d).unwrap();
        for v in ["18446744073709551615f", "99999999999999999999f", "1e9", ".", "..", "1.2.3", "9".repeat(400).as_str(), "-1", "f", "s", ""]
        {
            match parse_value(v, &p) {
                Ok(Some(s)) => {
                    let mut o = Overrides::new();
                    assert!(apply(&mut o, &p, "a", "x", Some(s)).is_err(), "{v} must be outside the scene");
                }
                Ok(None) => unreachable!(),
                Err(_) => {}
            }
        }
    }

    use super::*;

    fn project(timing: Option<&str>) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let d = std::env::temp_dir().join(format!("mosio-timing-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("scenes")).unwrap();
        std::fs::write(
            d.join("mosio.json"),
            r#"{"mosio":1,"name":"t","width":64,"height":64,"fps":30,"scenes":[{"id":"a","src":"scenes/a.html","frames":90},{"id":"b","src":"scenes/b.html","frames":30}]}"#,
        )
        .unwrap();
        for s in ["a", "b"] {
            std::fs::write(d.join(format!("scenes/{s}.html")), "<html><body></body></html>").unwrap();
        }
        if let Some(t) = timing {
            std::fs::write(d.join(FILE), t).unwrap();
        }
        revision::guarded(&d, &Base::default(), |st| Ok(st.commit("init")?.0)).unwrap();
        d
    }
    fn base(d: &Path) -> Base {
        Base { tree: Some(revision::tree_token(d).unwrap()), rev: None }
    }
    fn code(e: anyhow::Error) -> String {
        format!("{e:#}").split(':').next().unwrap().to_string()
    }

    #[test]
    fn load_reads_validates_and_defaults_to_empty() {
        assert!(load(&project(None)).unwrap().is_empty());
        let d = project(Some(r#"{"schema":"mosio.timing/1","scenes":{"a":{"title-in":1.25},"b":{}}}"#));
        let o = load(&d).unwrap();
        assert_eq!(o.len(), 1, "an empty scene entry is no entry");
        assert_eq!(o["a"]["title-in"], 1.25);
        assert_eq!(Project::load(&d).unwrap().timing, o, "Project::load carries the overrides");
        for bad in [
            r#"{"schema":"mosio.timing/2","scenes":{}}"#,
            r#"{"schema":"mosio.timing/1","scenes":{"a":{"-x":1}}}"#,
            r#"{"schema":"mosio.timing/1","scenes":{"a":{"x":-1}}}"#,
            r#"{"schema":"mosio.timing/1","scenes":{},"extra":1}"#,
            r#"{"schema":"mosio.timing/1","scenes":{"a":{"x":"1"}}}"#,
            "{",
        ] {
            assert_eq!(code(load(&project(Some(bad))).unwrap_err()), "E_TIMING_FORMAT", "{bad}");
        }
    }

    #[test]
    fn labels_follow_the_runtime_rule() {
        for ok in ["a", "title-in", "Logo.hit_2", &"x".repeat(64)] {
            check_label(ok).unwrap();
        }
        for bad in ["", "-a", ".a", "_a", "a b", "a/b", "é", &"x".repeat(65)] {
            assert_eq!(code(check_label(bad).unwrap_err()), "E_TIME_LABEL", "{bad:?}");
        }
    }

    #[test]
    fn values_parse_and_clamp_to_the_scene() {
        let d = project(None);
        let p = Project::load(&d).unwrap();
        assert_eq!(parse_value("1.25", &p).unwrap(), Some(1.25));
        assert_eq!(parse_value("1.25s", &p).unwrap(), Some(1.25));
        assert_eq!(parse_value("45f", &p).unwrap(), Some(1.5));
        assert_eq!(parse_value("reset", &p).unwrap(), None);
        for bad in ["", "s", "-1", "1e3", "abc", "1.2.3", "f"] {
            assert!(parse_value(bad, &p).is_err(), "{bad:?}");
        }
        let mut o = Overrides::new();
        assert_eq!(apply(&mut o, &p, "a", "x", Some(3.0)).unwrap(), (None, Some(3.0)), "the last instant of a 3 s scene is allowed");
        let e = format!("{:#}", apply(&mut o, &p, "b", "x", Some(1.5)).unwrap_err());
        assert!(e.starts_with("E_TIME_RANGE") && e.contains("allowed 0s to 1s"), "{e}");
        assert_eq!(code(apply(&mut o, &p, "zz", "x", Some(0.0)).unwrap_err()), "E_UNKNOWN_SCENE");
        assert_eq!(apply(&mut o, &p, "a", "x", Some(1.000_000_4)).unwrap(), (Some(3.0), Some(1.0)), "microsecond resolution");
        assert_eq!(apply(&mut o, &p, "a", "x", None).unwrap(), (Some(1.0), None));
        assert!(o.is_empty(), "clearing the last override of a scene drops the scene");
    }

    #[test]
    fn edit_records_a_revision_and_checks_the_base() {
        let d = project(None);
        let b0 = base(&d);
        assert_eq!(code(run(&d, "a", "x", "1", &Base::default(), &CommitMeta::default()).unwrap_err()), "E_BASE_REQUIRED");
        let r = run(&d, "a", "title-in", "1.5s", &b0, &CommitMeta::default()).unwrap();
        assert_eq!(r["edited"], json!({ "op": "time-point", "scene": "a", "label": "title-in", "from": null, "to": 1.5, "changed": true }));
        let st = revision::Store::open(&d).unwrap();
        assert_eq!(st.head().as_deref(), r["revision"]["id"].as_str());
        assert_eq!(r["tree"], json!(revision::tree_token(&d).unwrap()));
        let text = std::fs::read_to_string(d.join(FILE)).unwrap();
        assert!(text.contains("\"schema\": \"mosio.timing/1\"") && text.ends_with('\n'), "{text}");
        // the old base is stale now: refused, nothing written
        assert_eq!(code(run(&d, "a", "title-in", "2", &b0, &CommitMeta::default()).unwrap_err()), "E_REVISION_CONFLICT");
        assert_eq!(load(&d).unwrap()["a"]["title-in"], 1.5);
        // out of range: refused, nothing written, no revision
        let head = st.head();
        assert_eq!(code(run(&d, "b", "x", "2s", &base(&d), &CommitMeta::default()).unwrap_err()), "E_TIME_RANGE");
        assert_eq!(revision::Store::open(&d).unwrap().head(), head);
        // the same value again changes nothing and records nothing
        let same = run(&d, "a", "title-in", "45f", &base(&d), &CommitMeta::default()).unwrap();
        assert_eq!((same["edited"]["changed"].clone(), same["revision"].clone()), (json!(false), Value::Null));
        // reset removes the file with the last override
        run(&d, "a", "title-in", "reset", &base(&d), &CommitMeta::default()).unwrap();
        assert!(!d.join(FILE).exists());
    }

    #[test]
    fn check_warns_about_orphans_and_shortened_scenes() {
        let d = project(Some(r#"{"schema":"mosio.timing/1","scenes":{"gone":{"x":1},"b":{"x":0.5,"y":2}}}"#));
        let p = Project::load(&d).unwrap();
        let w: Vec<&str> = check_warnings(&p).iter().map(|i| i.code).collect();
        assert_eq!(w, ["W_TIME_RANGE", "W_TIMING_SCENE"]);
        assert!(p.check(&d, false).warnings.iter().any(|i| i.code == "W_TIMING_SCENE"), "mosio check reports them");
    }

    #[test]
    fn report_flags_unknown_far_and_reordered_points() {
        let d = project(None);
        let p = Project::load(&d).unwrap();
        let reported = json!({ "points": [
            { "label": "a", "default": 0.5, "value": 0.5, "overridden": false },
            { "label": "b", "default": 1.0, "value": 2.5, "overridden": true },
            { "label": "c", "default": 2.0, "value": 2.0, "overridden": false } ], "unknown": ["old"] });
        let r = scene_report(&p, "a", &reported);
        let codes: Vec<&str> = r["warnings"].as_array().unwrap().iter().map(|w| w["code"].as_str().unwrap()).collect();
        assert_eq!(codes, ["W_TIME_LABEL_UNKNOWN", "W_TIME_FAR", "W_TIME_REORDER"]);
        let late = scene_report(&p, "a", &json!({ "points": [], "unknown": [], "late": ["pulse"] }));
        assert_eq!(late["warnings"][0]["code"], "W_TIME_LATE");
        let inc = incomplete_report(&p, "a", "render 'hero' has no cached frames yet");
        assert_eq!((inc["complete"].clone(), inc["points"].clone()), (json!(false), json!([])));
        assert_eq!((r["duration_s"].as_f64(), r["frames"].as_u64()), (Some(3.0), Some(90)));
        let calm = json!({ "points": [{ "label": "a", "default": 0.5, "value": 0.6, "overridden": true }], "unknown": [] });
        assert!(scene_report(&p, "a", &calm)["warnings"].as_array().unwrap().is_empty());
    }

    #[test]
    fn overrides_reach_the_page_and_the_cache_key_of_their_scene_only() {
        let d = project(None);
        let env = crate::render::Env {
            chrome: Default::default(),
            chrome_version: "c".into(),
            lib_dir: Default::default(),
            fingerprint: "f".into(),
            ffmpeg_build_id: "x".into(),
            extra_flags: vec![],
            renders: Default::default(),
            render_keys: Default::default(),
            lock: Default::default(),
            gpu_pick: None,
            raster: Default::default(),
        };
        let keys = |d: &Path| {
            let p = Project::load(d).unwrap();
            let preset = crate::encode::OutputPreset::from_project(&p.output, "default", p.fps_int()).unwrap();
            (0..p.scenes.len())
                .map(|i| {
                    let deps = crate::compile::scene_deps(&p, d, &p.scenes[i]).unwrap();
                    let v = crate::export::scene_key_inputs(&p, d, i, &deps, &env, &preset, "png").unwrap();
                    let ctx = crate::render::SceneCtx::new(&p, &p.scenes[i], &deps, 1.0, 1000, "png");
                    (crate::export::h(&v), v.get("timing").cloned(), crate::render::page_cfg(&ctx)["timing"].clone())
                })
                .collect::<Vec<_>>()
        };
        let before = keys(&d);
        assert!(before.iter().all(|k| k.1.is_none()), "no overrides: no key component");
        run(&d, "a", "title-in", "1.25", &base(&d), &CommitMeta::default()).unwrap();
        let after = keys(&d);
        assert_ne!(before[0].0, after[0].0, "the overridden scene re-keys");
        assert_eq!(before[1].0, after[1].0, "the other scene keeps its key");
        assert_eq!(after[0].1, Some(json!({ "title-in": 1.25 })));
        assert_eq!(after[0].2, json!({ "title-in": 1.25 }), "the page gets the same map as __MOSIO_CFG.timing");
        assert_eq!(after[1].2, json!({}));
    }
}
