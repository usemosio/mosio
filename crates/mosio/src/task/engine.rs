//! `TASK=inspect` and `TASK=render`: the Mosio engine's own jobs, the behaviour of the old image's `mosio-inspect` and
//! `mosio-render` scripts. The engine's commands run in this process (`cli::run_argv`), not as scripts or children.
//!
//! Input: `<job>/project/` (the packed composition) and the environment the worker sends (`ENTRY`, `AT`, `WIDTH`, `HEIGHT`
//! for an inspection; `PROJECT`, `ENTRY`, `FPS`, `QUALITY`, `PROJECT_FORMAT`, `WORKERS` for a render).
//! Output: `result.json` always (`{ok:false, code, message}` on failure), plus `sheet.jpg` + `report.json` +
//! `inspect.log`, or `video.mp4` + `render.log`.
//!
//! `PROJECT_FORMAT=mosio` (or `ENTRY=mosio.json`): the project is a Mosio Core directory and is used as it is. Otherwise
//! it is a HyperFrames-style folder: its GSAP CDN link becomes the `vendor/gsap.min.js` the worker packed beside it (when
//! there is one), `import-hyperframes` makes a Mosio project of it, and for an inspection `ids --write` names its elements.

use super::analysis::{self, append};
use super::media::Fail;
use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

type Get<'a> = &'a dyn Fn(&str) -> Option<String>;

static ENTRY_OK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9._@ /-]+$").unwrap());
static AT_OK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9]{1,3}(\.[0-9]{1,3})?(,[0-9]{1,3}(\.[0-9]{1,3})?){0,8}$").unwrap());
static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([0-9.]+)").unwrap());
static GSAP_CDN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"https://cdn\.jsdelivr\.net/npm/gsap@[0-9.]+/dist/gsap(\.min)?\.js").unwrap());

fn bad<T>(message: &str) -> Result<T, Fail> {
    Err(Fail { code: "invalid_task", message: message.into() })
}

fn failed<T>(code: &'static str, message: &str) -> Result<T, Fail> {
    Err(Fail { code, message: message.into() })
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

/// Writes `result.json` (the ok document, or the failure) and returns the exit code: 0 or 1.
fn finish(out: &Path, result: Result<Value, Fail>) -> i32 {
    let (doc, code) = match result {
        Ok(v) => (v, 0),
        Err(f) => (json!({ "ok": false, "code": f.code, "message": f.message }), 1),
    };
    if let Err(e) = std::fs::write(out.join("result.json"), doc.to_string()) {
        eprintln!("mosio-task: result.json: {e}");
        return 1;
    }
    code
}

/// The project's format and entry, checked the way the scripts did. Returns whether it is a native Mosio project.
fn entry_of(get: Get<'_>, job: &Path) -> Result<(String, bool), Fail> {
    let entry = get("ENTRY").unwrap_or_default();
    if !ENTRY_OK.is_match(&entry) || entry.contains("..") {
        return bad("ENTRY tidak valid");
    }
    let format = get("PROJECT_FORMAT").unwrap_or_else(|| "hyperframes".into());
    if format != "mosio" && format != "hyperframes" {
        return bad("PROJECT_FORMAT tidak valid");
    }
    let native = format == "mosio" || entry == "mosio.json";
    if native && entry != "mosio.json" {
        return bad("Proyek Mosio memakai mosio.json");
    }
    if !job.join("project").join(&entry).is_file() {
        return bad("Komposisi tidak ditemukan");
    }
    Ok((entry, native))
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let (src, dst) = (e.path(), to.join(e.file_name()));
        let ft = e.file_type()?;
        if ft.is_dir() {
            copy_tree(&src, &dst)?;
        } else if ft.is_file() {
            std::fs::copy(&src, &dst)?;
        } // links are never followed or copied: the worker packs none
    }
    Ok(())
}

fn html_files(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() => html_files(&p, found),
            Ok(t) if t.is_file() && p.extension().is_some_and(|x| x == "html") => found.push(p),
            _ => {}
        }
    }
}

/// Runs an engine command in this process; its document or its error goes to the log.
fn engine(log: &Path, argv: &[&str]) -> Result<Value, String> {
    let argv: Vec<String> = argv.iter().map(|a| (*a).to_string()).collect();
    match crate::cli::run_argv(&argv) {
        Ok(v) => {
            append(log, &format!("mosio {}: {v}\n", argv[0]));
            Ok(v)
        }
        Err(e) => {
            append(log, &format!("mosio {}: {e:#}\n", argv[0]));
            Err(format!("{e:#}"))
        }
    }
}

/// An engine answer's code and message, cut to what a chat reply can carry, with this machine's paths left out.
fn reason(v: &Value) -> String {
    let code = v.get("code").and_then(Value::as_str).unwrap_or("E_UNKNOWN");
    let text = v.get("error").or_else(|| v.get("message")).and_then(Value::as_str).unwrap_or_default();
    short(&format!("{code}: {}", text.strip_prefix(&format!("{code}: ")).unwrap_or(text)))
}

fn short(text: &str) -> String {
    let words: Vec<&str> = text.split(' ').map(|w| if w.contains("/tmp/") || w.contains("gs://") { "<proyek>" } else { w }).collect();
    words.join(" ").chars().take(400).collect()
}

fn is_ok(v: &Value) -> bool {
    v.get("ok").and_then(Value::as_bool) != Some(false)
}

/// A copy of the packed project that the engine may write to, as a Mosio project: `<work>/project`.
fn open_project(job: &Path, work: &Path, entry: &str, native: bool, fps: u32, log: &Path, code: &'static str) -> Result<PathBuf, Fail> {
    let _ = std::fs::remove_dir_all(work);
    let project = work.join("project");
    let copy = |to: &Path| copy_tree(&job.join("project"), to).map_err(|e| Fail { code: "worker_error", message: format!("copy: {e}") });
    if native {
        copy(&project)?;
        return Ok(project);
    }
    let src = work.join("src");
    copy(&src)?;
    // the worker packs the GSAP bundle in vendor/: the CDN link becomes that copy (no network here)
    if src.join("vendor/gsap.min.js").is_file() {
        let mut files = Vec::new();
        html_files(&src, &mut files);
        for f in files {
            if let Ok(html) = std::fs::read_to_string(&f) {
                let new = GSAP_CDN.replace_all(&html, "vendor/gsap.min.js");
                if new != html {
                    let _ = std::fs::write(&f, new.as_bytes());
                }
            }
        }
    }
    // import-hyperframes reads index.html
    if entry != "index.html" {
        let _ = std::fs::copy(src.join(entry), src.join("index.html"));
    }
    match engine(log, &["import-hyperframes", &s(&src), &s(&project), "--fps", &fps.to_string()]) {
        Ok(v) if is_ok(&v) => Ok(project),
        _ => failed(code, "Komposisi tidak bisa dibuka mesin Mosio"),
    }
}

// ---- inspect --------------------------------------------------------------------------------------------------------

/// Stills that took longer than this leave out the beat checks (`mosio inspect`), which cost about as much again: the
/// worker stops an inspection at 4 minutes.
const REPORT_SKIPPED_AFTER: Duration = Duration::from_secs(90);

/// The beat checks stop at this point of the task, whatever they are doing: one WebGL scene replayed under SwiftShader
/// can take minutes, and the worker stops the whole inspection at 4 minutes. The sheet comes back either way; the
/// report then holds what was checked by then.
const REPORT_DEADLINE: Duration = Duration::from_secs(170);

/// The scenes of a Mosio project that show the film times of AT, in film order: the beat checks look at those, the
/// scenes the assistant asked about, not every scene of a long film. Inside a transition it is the incoming scene, as
/// a film anchor resolves; a time past the last frame is the last frame.
pub(super) fn scenes_at(project: &Path, at: &str) -> Vec<String> {
    let Ok(p) = crate::project::Project::load_checked(project) else { return Vec::new() };
    let fps = p.fps.num as f64 / p.fps.den.max(1) as f64;
    let spans = crate::scene_edit::spans(&p);
    let last = spans.iter().map(|(_, _, e)| *e).max().unwrap_or(0).saturating_sub(1);
    let mut ids: Vec<String> = Vec::new();
    for t in at.split(',').filter_map(|t| t.parse::<f64>().ok()) {
        let g = ((t * fps).round() as u64).min(last);
        if let Some((id, _, _)) = spans.iter().rev().find(|(_, s, e)| *s <= g && g < *e)
            && !ids.contains(id)
        {
            ids.push(id.clone());
        }
    }
    ids.sort_by_key(|id| spans.iter().position(|(s, _, _)| s == id));
    ids
}

/// Why a beat check gave no answer: it was stopped at the deadline (or the task was cancelled), or it failed.
pub(super) enum Unanswered {
    Stopped,
    Failed,
}

/// `mosio <argv>` in a hardened child (its own process group, and on Linux it dies with this process even when this
/// process is killed), killed with its Chrome when `deadline` passes or the task is cancelled. Outside the task image
/// (tests run another executable) it runs in this process.
fn engine_until(log: &Path, argv: &[&str], deadline: Instant) -> Result<Value, Unanswered> {
    use std::io::Read;
    let exe = std::env::current_exe().ok().filter(|e| e.file_stem().is_some_and(|n| n == "mosio"));
    let Some(exe) = exe else { return engine(log, argv).map_err(|_| Unanswered::Failed) };
    let mut cmd = std::process::Command::new(exe);
    cmd.args(argv).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    crate::lifecycle::harden(&mut cmd);
    let mut child = cmd.spawn().map_err(|_| Unanswered::Failed)?;
    let mut stdout = child.stdout.take().ok_or(Unanswered::Failed)?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline && !crate::lifecycle::global().is_cancelled() => {
                std::thread::sleep(Duration::from_millis(200));
            }
            _ => {
                kill_group(&mut child);
                append(log, &format!("mosio {}: stopped at the task's {} s deadline\n", argv[0], REPORT_DEADLINE.as_secs()));
                return Err(Unanswered::Stopped);
            }
        }
    }
    let v: Option<Value> = serde_json::from_slice(&reader.join().unwrap_or_default()).ok();
    append(log, &format!("mosio {}: {}\n", argv[0], v.as_ref().map_or_else(|| "no answer".to_string(), Value::to_string)));
    v.ok_or(Unanswered::Failed)
}

/// Kill a hardened child and everything in its process group (its Chrome), then reap it.
fn kill_group(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        let pid = i32::try_from(child.id()).unwrap_or(0);
        if pid > 0 {
            // SAFETY: kill(2) on our own child's process group; no memory is touched
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// The beat checks of the scenes in `scenes`, one `mosio inspect --scene` each, until `deadline`: their findings, once
/// each (the project-wide ones come back with every scene). A scene whose checks did not finish is a finding of its
/// own, so a report without findings means every scene asked about was checked.
fn beat_checks(log: &Path, project: &Path, scenes: &[String], out: &Path, deadline: Instant) -> Value {
    let mut findings: Vec<Value> = Vec::new();
    for id in scenes {
        let answer = if Instant::now() >= deadline {
            append(log, &format!("mosio inspect: scene {id} skipped, past the deadline\n"));
            Err(Unanswered::Stopped)
        } else {
            let dir = out.join(id);
            engine_until(log, &["inspect", &s(project), "--scene", id, "--direct", "-o", &s(&dir)], deadline)
        };
        match answer {
            // a finished inspection has a findings list (even when it says ok: false); an error document has none
            Ok(v) if v["findings"].is_array() => {
                for f in v["findings"].as_array().cloned().unwrap_or_default() {
                    if !findings.contains(&f) {
                        findings.push(f);
                    }
                }
            }
            Ok(_) => findings.push(unchecked(id, &Unanswered::Failed)),
            Err(why) => findings.push(unchecked(id, &why)),
        }
    }
    json!({ "findings": findings })
}

/// The finding for a scene whose beat checks gave no answer: what was not checked, and how to check it.
pub(super) fn unchecked(scene: &str, why: &Unanswered) -> Value {
    let detail = match why {
        Unanswered::Stopped => format!("the beat checks of scene {scene} did not finish in time, so it was not checked"),
        Unanswered::Failed => format!("the beat checks of scene {scene} failed, so it was not checked"),
    };
    json!({ "code": "W_SCENE_UNCHECKED", "severity": "warning", "scene": scene, "detail": detail,
            "fix": format!("inspect fewer moments of scene {scene} at a time, or run `mosio inspect --scene {scene}`") })
}

/// The `--at` of `mosio stills` for the task's AT, which counts seconds of the whole film. An import has one scene, so
/// scene seconds are film seconds (1,4.5 -> 1s,4.5s). A Mosio project has many: a bare `54.8s` means that second of
/// every scene, clamped to each scene's last frame, so one moment became a still of every scene and each scene was
/// replayed to its end (minutes for a long project). `@54.8s` is that moment of the film only, in the scene showing it.
/// `film` is the Mosio project's `(last frame, fps)`: a time that rounds past the last frame (9.99 s of a 10 s film at
/// 30 fps is frame 300 of 0..=299) becomes the last frame `@299`, so every time asked for still gets its still.
pub(crate) fn stills_anchors(at: &str, film: Option<(u64, f64)>) -> String {
    let Some((last, fps)) = film else { return NUMBER.replace_all(at, "${1}s").into_owned() };
    at.split(',')
        .map(|t| match t.parse::<f64>() {
            Ok(s) if (s * fps).round() as u64 > last => format!("@{last}"),
            _ => format!("@{t}s"),
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// A Mosio project's last frame of the film and its frame rate (none when it does not load: `stills` says why).
fn film_of(project: &Path) -> Option<(u64, f64)> {
    let p = crate::project::Project::load_checked(project).ok()?;
    let end = crate::scene_edit::spans(&p).iter().map(|(_, _, e)| *e).max()?;
    Some((end.checked_sub(1)?, p.fps.num as f64 / p.fps.den.max(1) as f64))
}

pub fn inspect(get: Get<'_>, job: &Path, out: &Path, work: &Path) -> i32 {
    finish(out, run_inspect(get, job, out, &work.join("mosio-inspect")))
}

fn run_inspect(get: Get<'_>, job: &Path, out: &Path, work: &Path) -> Result<Value, Fail> {
    let log = out.join("inspect.log");
    let (entry, native) = entry_of(get, job)?;
    let at = get("AT").unwrap_or_default();
    if !AT_OK.is_match(&at) {
        return bad("AT tidak valid");
    }
    let size_ok = |k: &str| get(k).is_some_and(|v| (3..=4).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_digit()));
    if !size_ok("WIDTH") || !size_ok("HEIGHT") {
        return bad("Ukuran tidak valid");
    }
    let started = Instant::now();
    let project = open_project(job, work, &entry, native, 30, &log, "inspect_failed")?;

    let anchors = stills_anchors(&at, if native { film_of(&project).or(Some((u64::MAX, 30.0))) } else { None });
    let stills = work.join("stills");
    // straight to each still: a scene replayed from frame 0 costs every frame before the still, which in a heavy WebGL
    // scene under SwiftShader is seconds a frame (a 12 s 3D video ran out of its 4 minutes before its second still); a
    // scene that uses the clock, rAF, timers or RNG after load is replayed anyway, so its stills are the rendered ones
    match engine(&log, &["stills", &s(&project), "--at", &anchors, "--direct", "-o", &s(&stills)]) {
        Ok(v) if is_ok(&v) => {}
        // the engine's own reason (E_SCENE_SCRIPT_ERROR: gsap is not defined, E_UNDECLARED_READ ...) goes to the
        // assistant: without it the still fails with nothing to fix
        Ok(v) => return failed("inspect_failed", &format!("Foto diam tidak bisa diambil: {}", reason(&v))),
        Err(e) => return failed("inspect_failed", &format!("Foto diam tidak bisa diambil: {}", short(&e))),
    }
    let sheet = stills.join("contact-sheet.png");
    if std::fs::metadata(&sheet).map_or(true, |m| m.len() == 0) {
        return failed("inspect_failed", "Contact sheet tidak terbentuk");
    }
    // big enough to read, small enough for a conversation: longest side 1280 px
    let jpg = out.join("sheet.jpg");
    let scaled = analysis::ffmpeg(
        &[
            "-v",
            "error",
            "-y",
            "-i",
            &s(&sheet),
            "-vf",
            "scale=w='min(1280,iw)':h='min(1280,ih)':force_original_aspect_ratio=decrease",
            "-q:v",
            "4",
            &s(&jpg),
        ],
        &log,
    );
    if !scaled.ok {
        return failed("inspect_failed", "Contact sheet tidak bisa diperkecil");
    }

    // findings are not failures: a command that finds something (or fails) leaves its part of the report empty
    if !native {
        // ids on the visible elements, so inspect can check every text (an imported composition has none)
        let _ = engine(&log, &["ids", &s(&project), "--write"]);
    }
    let check = engine(&log, &["check", &s(&project)]).unwrap_or(Value::Null);
    // the beat checks take about as long as the stills did: after slow stills they are skipped, so the sheet still comes
    // back inside the worker's limit instead of nothing at all (the report is a convenience, the sheet is the answer)
    // A Mosio project's checks cover the scenes showing the times asked for, and all of them stop at REPORT_DEADLINE
    let deadline = started + REPORT_DEADLINE;
    let inspected = if native {
        // after slow stills the deadline is already past: every scene asked about is reported unchecked
        let deadline = if started.elapsed() < REPORT_SKIPPED_AFTER { deadline } else { started };
        beat_checks(&log, &project, &scenes_at(&project, &at), &work.join("inspect"), deadline)
    } else if started.elapsed() < REPORT_SKIPPED_AFTER {
        engine_until(&log, &["inspect", &s(&project), "--direct", "-o", &s(&work.join("inspect"))], deadline).unwrap_or(Value::Null)
    } else {
        append(&log, &format!("mosio inspect: skipped, the stills took {:.0} s\n", started.elapsed().as_secs_f64()));
        Value::Null
    };
    let report = report(&check, &inspected, &at);
    let report_bytes = report.to_string();
    std::fs::write(out.join("report.json"), &report_bytes).map_err(|e| Fail { code: "worker_error", message: e.to_string() })?;
    let sheet_bytes = std::fs::metadata(&jpg).map_or(0, |m| m.len());
    Ok(json!({
        "ok": true,
        "sheetBytes": sheet_bytes,
        "reportBytes": report_bytes.len(),
        "wallSeconds": round3(started.elapsed().as_secs_f64()),
    }))
}

fn area_of(code: &str) -> &'static str {
    let c = code.to_uppercase();
    if ["SCRIPT", "CONSOLE", "RUNTIME", "NONDETERMIN"].iter().any(|k| c.contains(k)) {
        "runtime"
    } else if c.contains("CONTRAST") {
        "contrast"
    } else if ["MOTION", "JUMP", "POP", "HOLD", "DEAD", "OVERSHOOT", "BLUR", "POINTER"].iter().any(|k| c.contains(k)) {
        "motion"
    } else {
        "layout"
    }
}

/// A value as the report prints it: text, at most 500 characters; nothing for null.
fn text(v: &Value) -> String {
    let t = match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    t.chars().take(500).collect()
}

fn first_truthy<'a>(v: &'a Value, keys: &[&str]) -> &'a Value {
    keys.iter().map(|k| &v[*k]).find(|x| !matches!(x, Value::Null) && x.as_str() != Some("")).unwrap_or(&Value::Null)
}

/// `{lint|runtime|layout|motion|contrast: {findings: [...]}}`, the shape the API reads from `hyperframes check --json`.
pub(super) fn report(check: &Value, inspect: &Value, at: &str) -> Value {
    let mut areas: std::collections::BTreeMap<&str, Vec<Value>> =
        ["lint", "runtime", "layout", "motion", "contrast"].into_iter().map(|a| (a, Vec::new())).collect();
    for r in check["reports"].as_array().map_or(&[][..], Vec::as_slice) {
        for (severity, key) in [("error", "errors"), ("warning", "warnings")] {
            for e in r[key].as_array().map_or(&[][..], Vec::as_slice) {
                let e = if e.is_object() { e.clone() } else { json!({ "message": text(e) }) };
                areas.entry("lint").or_default().push(json!({
                    "severity": severity,
                    "code": if e["code"].is_null() { json!("check") } else { e["code"].clone() },
                    "message": text(first_truthy(&e, &["message", "detail"])),
                    "selector": first_truthy(&e, &["selector", "element"]),
                    "fixHint": first_truthy(&e, &["fix", "hint"]),
                }));
            }
        }
    }
    for f in inspect["findings"].as_array().map_or(&[][..], Vec::as_slice) {
        if !f.is_object() {
            continue;
        }
        let sev = f["severity"].as_str().unwrap_or("info");
        let code = f["code"].as_str().unwrap_or("inspect");
        let mut item = json!({
            "severity": if sev == "error" || sev == "warning" { sev } else { "info" },
            "code": code,
            "message": text(first_truthy(f, &["detail", "message"])),
            "fixHint": f["fix"].clone(),
        });
        if let Some(sample) = f["samples"][0].as_str() {
            item["selector"] = json!(sample.split(':').next().unwrap_or(""));
        }
        if f["time_s"].is_number() {
            item["time"] = f["time_s"].clone();
        }
        areas.entry(area_of(code)).or_default().push(item);
    }
    let mut report: serde_json::Map<String, Value> = areas.into_iter().map(|(k, v)| (k.to_string(), json!({ "findings": v }))).collect();
    report.insert("at".into(), json!(at.split(',').filter_map(|x| x.parse::<f64>().ok()).collect::<Vec<_>>()));
    report.insert("engine".into(), json!("mosio"));
    Value::Object(report)
}

// ---- render ---------------------------------------------------------------------------------------------------------

pub fn render(get: Get<'_>, job: &Path, out: &Path, work: &Path) -> i32 {
    finish(out, run_render(get, job, out, &work.join("mosio-job")))
}

fn cpu_seconds() -> Value {
    std::fs::read_to_string("/sys/fs/cgroup/cpu.stat")
        .ok()
        .and_then(|t| t.lines().find_map(|l| l.strip_prefix("usage_usec ")?.trim().parse::<f64>().ok()))
        .map_or(Value::Null, |u| json!(round3(u / 1e6)))
}

fn run_render(get: Get<'_>, job: &Path, out: &Path, work: &Path) -> Result<Value, Fail> {
    let log = out.join("render.log");
    let workers = get("WORKERS");
    if workers.as_deref().is_some_and(|w| !(1..=2).contains(&w.len()) || !w.bytes().all(|b| b.is_ascii_digit())) {
        return bad("WORKERS tidak valid");
    }
    if get("PROJECT").as_deref() != Some("1") {
        return bad("Hanya proyek yang bisa dirender");
    }
    let (entry, native) = entry_of(get, job)?;
    if !native && entry != "index.html" {
        return bad("Mesin Mosio merender index.html");
    }
    let fps = match get("FPS").as_deref().unwrap_or("30") {
        f @ ("24" | "30" | "60") => f.parse::<u32>().unwrap_or(30),
        _ => return bad("FPS tidak valid"),
    };
    let quality = get("QUALITY").unwrap_or_else(|| "looks".into());
    if quality != "looks" && quality != "draft" {
        return bad("QUALITY tidak valid");
    }
    // draft: the engine's built-in `draft` preset (half width and height, quick encode)
    let preset = if quality == "draft" { "draft" } else { "default" };

    let started = Instant::now();
    let project = open_project(job, work, &entry, native, fps, &log, "render_failed")?;
    let video = out.join("video.mp4");
    let fail = |m: &str| failed("render_failed", m);
    let checked = engine(&log, &["check", &s(&project)]);
    if !checked.as_ref().is_ok_and(is_ok) {
        return fail("Mesin Mosio menolak komposisi (mosio check)");
    }
    let mut args = vec!["render".to_string(), s(&project), "-o".into(), s(&video), "--preset".into(), preset.into(), "--no-cache".into()];
    if let Some(w) = &workers {
        args.extend(["--workers".into(), w.clone()]);
    }
    let argv: Vec<&str> = args.iter().map(String::as_str).collect();
    let rendered = engine(&log, &argv);
    let wall = started.elapsed().as_secs_f64();
    if !rendered.as_ref().is_ok_and(is_ok) || std::fs::metadata(&video).map_or(true, |m| m.len() == 0) {
        return fail("Mesin Mosio gagal merender");
    }

    let bytes = std::fs::metadata(&video).map_or(0, |m| m.len());
    let sha = {
        let mut f = std::fs::File::open(&video).map_err(|e| Fail { code: "worker_error", message: e.to_string() })?;
        let mut h = Sha256::new();
        std::io::copy(&mut f, &mut h).map_err(|e| Fail { code: "worker_error", message: e.to_string() })?;
        h.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>()
    };
    let duration = crate::childenv::command("ffprobe")
        .args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"])
        .arg(&video)
        .output()
        .ok()
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<f64>().ok());
    let Some(duration) = duration else { return fail("Durasi video tidak terbaca") };
    // flashes: not measured here; null means "not measured" to the API
    Ok(json!({
        "ok": true,
        "sha256": sha,
        "bytes": bytes,
        "durationSeconds": duration,
        "captureMode": "mosio",
        "wallSeconds": round3(wall),
        "cpuSeconds": cpu_seconds(),
        "flashes": null,
    }))
}

#[cfg(test)]
mod reason_tests {
    use super::*;

    #[test]
    fn an_engine_refusal_keeps_its_code_and_words_without_local_paths() {
        let v = serde_json::json!({"ok": false, "code": "E_SCENE_SCRIPT_ERROR", "error": "E_SCENE_SCRIPT_ERROR: scene 'a': ReferenceError: gsap is not defined at /tmp/mosio-work/x"});
        assert_eq!(reason(&v), "E_SCENE_SCRIPT_ERROR: scene 'a': ReferenceError: gsap is not defined at <proyek>");
    }
}
