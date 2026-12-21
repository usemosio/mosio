//! The steps: render a whole project, or the split render (plan, one part, assemble).

use super::cache;
use super::ctx::{CrError, CrResult, Ctx, log, now_epoch, round};
use super::probe::{TmpWatch, cgroup_peak, verify_output};
use super::project::{Source, fetch_project, import_composition, open_project};
use super::run::{Env, run_json};
use super::storage;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// What every step needs to know about its request.
pub struct Common<'a> {
    pub src: Source<'a>,
    pub video: Option<&'a str>,
    pub extra: &'a [String],
    pub progress: bool,
    /// Set: the archive is a HyperFrames composition site, imported at this frame rate first.
    pub fps: Option<u32>,
    pub cache_url: Option<&'a str>,
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn with_work<T>(ctx: &Ctx, f: impl FnOnce(&Path) -> CrResult<T>) -> CrResult<T> {
    let _ = std::fs::remove_dir_all(&ctx.work_dir);
    std::fs::create_dir_all(&ctx.work_dir)?;
    let out = f(&ctx.work_dir);
    let _ = std::fs::remove_dir_all(&ctx.work_dir);
    out
}

/// The workers the request named (`--workers N`); otherwise mosio's own default decides and nothing is passed.
fn workers_named(extra: &[String]) -> Vec<String> {
    let mut it = extra.iter();
    while let Some(a) = it.next() {
        if a == "--workers" {
            return it.next().cloned().into_iter().collect();
        }
        if let Some(v) = a.strip_prefix("--workers=") {
            return vec![v.to_string()];
        }
    }
    Vec::new()
}

fn opt_args(flag: &str, v: Option<&str>) -> Vec<String> {
    v.map(|v| vec![flag.to_string(), v.to_string()]).unwrap_or_default()
}

fn json_file(p: &Path) -> CrResult<Value> {
    Ok(serde_json::from_slice(&std::fs::read(p)?)?)
}

fn upload_and_hash(ctx: &Ctx, path: &Path, dest: &str) -> CrResult<String> {
    // the hash is computed while the upload runs: off the critical path
    std::thread::scope(|sc| {
        let h = sc.spawn(|| -> std::io::Result<String> {
            let mut f = std::fs::File::open(path)?;
            let (mut hasher, mut buf) = (Sha256::new(), vec![0u8; 1 << 22]);
            loop {
                let n = f.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
            }
            Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
        });
        let up = storage::upload(ctx, path, dest, "video/mp4");
        let sha = h.join().map_err(|_| CrError::fail("hashing the output panicked"))??;
        up.map(|()| sha)
    })
}

fn task_index() -> String {
    std::env::var("CLOUD_RUN_TASK_INDEX").unwrap_or_else(|_| "0".into())
}

fn put_sidecar(ctx: &Ctx, dest: &str, out: &Value) {
    if let Err(e) = storage::upload_bytes(ctx, out.to_string().as_bytes(), dest, "application/json") {
        log(&format!("sidecar not written: {e}"));
    }
}

/// Render the whole project and deliver the MP4. The result is the JSON the service and the job print.
pub fn render_job(ctx: &Ctx, env: &Env, c: &Common<'_>, output: Option<&str>) -> CrResult<Value> {
    let t0 = now_epoch();
    with_work(ctx, |base| {
        let mut project = fetch_project(ctx, base, &c.src, c.fps.is_some())?;
        let t0b = now_epoch();
        if let Some(fps) = c.fps {
            project = import_composition(ctx, env, base, &project, fps)?;
        }
        let t1 = now_epoch();
        let local = base.join("out.mp4");
        let mut args = vec!["render".to_string(), s(&project), "-o".into(), s(&local)];
        args.extend(opt_args("--video", c.video));
        let cache_dir = base.join("cache");
        let shared = c.cache_url.filter(|_| !c.extra.iter().any(|a| a == "--no-cache"));
        let pulled = shared.and_then(|url| pull_for_render(ctx, env, c, &project, url, &cache_dir));
        if pulled.is_some() {
            args.extend(["--cache-dir".into(), s(&cache_dir)]);
        }
        if c.progress {
            args.extend(["--progress".into(), "jsonl".into()]);
        }
        args.extend(c.extra.iter().cloned());
        let t1b = now_epoch();
        let watch = TmpWatch::start();
        let result = run_json(ctx, &args, env, c.progress);
        let tmp_peak = watch.finish();
        let result = result?;
        let t2 = now_epoch();
        if !local.is_file() {
            return Err(CrError::fail("render finished without an output file"));
        }
        let output = output.map_or_else(|| "/tmp/out/render.mp4".to_string(), |o| o.replace("{task}", &task_index()));
        let check = ctx.verify.then(|| verify_output(&local));
        let t2b = now_epoch();
        // the units this render made go to the shared cache while the video uploads; a failed store costs a later
        // re-render, never this one
        let mut rendered: Vec<String> = arr(&result, "segments")
            .iter()
            .filter(|u| u["status"].as_str() == Some("miss"))
            .filter_map(|u| u["key"].as_str().map(String::from))
            .collect();
        let audio_mixed = pulled.as_ref().and_then(|p| p.audio_missing.clone());
        rendered.extend(audio_mixed.iter().cloned());
        let (sha, pushed) = std::thread::scope(|sc| {
            let push = sc.spawn(|| match (shared, &pulled) {
                (Some(url), Some(_)) => match cache::push(ctx, url, &cache_dir, &rendered) {
                    Ok(n) => Some(n),
                    Err(e) => {
                        log(&format!("segment cache: not stored: {e}"));
                        None
                    }
                },
                _ => None,
            });
            let sha = upload_and_hash(ctx, &local, &output);
            (sha, push.join().unwrap_or(None))
        });
        let sha = sha?;
        let t3 = now_epoch();
        let cache_block = pulled.as_ref().map(|p| {
            let hits = arr(&result, "segments").iter().filter(|u| u["status"].as_str() == Some("hit")).count();
            json!({"units": p.units, "pulled": p.pulled, "hits": hits, "rendered": rendered.len() - usize::from(audio_mixed.is_some()),
                   "audio": if p.audio_missing.is_some() { "mixed" } else if p.has_audio { "cached" } else { "none" },
                   "stored": pushed, "plan_s": round(p.plan_s, 2), "pull_s": round(p.pull_s, 2)})
        });
        let n = ctx.next_render();
        let out = json!({
            "ok": true, "output": output,
            "instance": ctx.instance_block(n, t0, json!({"workers": workers_named(c.extra)})),
            "verify": check, "bytes": std::fs::metadata(&local)?.len(),
            // renders are bit-exact: equal hashes = identical output
            "sha256": sha,
            "timings_s": {"fetch": round(t0b - t0, 2), "import": round(t1 - t0b, 2), "cache": round(t1b - t1, 2), "render": round(t2 - t1b, 2),
                          "verify": round(t2b - t2, 2), "upload": round(t3 - t2b, 2), "total": round(t3 - t0, 2)},
            "cache": cache_block,
            "cgroup_memory_peak_bytes": cgroup_peak(), "tmp_peak_bytes": tmp_peak, "result": result,
        });
        if output.starts_with("gs://") && ctx.sidecar {
            put_sidecar(ctx, &format!("{output}.json"), &out); // <output>.json, for a harness
        }
        Ok(out)
    })
}

/// What the shared segment cache gave a whole render.
struct Pulled {
    units: usize,
    pulled: usize,
    plan_s: f64,
    pull_s: f64,
    has_audio: bool,
    /// the audio track's key when the shared cache did not have it: this render mixes it, and stores it after
    audio_missing: Option<String>,
}

/// Before a whole render with a shared cache: plan it (no browser) to learn the key of every unit, and copy the entries the
/// cache holds for them into `cache_dir`. `None` when the project cannot be planned (a native-media or render-artifact
/// project): it then renders without the shared cache, as before.
fn pull_for_render(ctx: &Ctx, env: &Env, c: &Common<'_>, project: &Path, url: &str, cache_dir: &Path) -> Option<Pulled> {
    let t = Instant::now();
    let plan_file = cache_dir.with_extension("plan.json");
    let mut cmd = vec!["render".to_string(), s(project), "--plan".into(), "-o".into(), s(&plan_file)];
    cmd.extend(opt_args("--video", c.video));
    cmd.extend(c.extra.iter().cloned());
    let plan = match run_json(ctx, &cmd, env, false) {
        Ok(p) => p,
        Err(e) => {
            log(&format!("segment cache: not used, the project does not plan: {e}"));
            return None;
        }
    };
    let plan_s = t.elapsed().as_secs_f64();
    let keys = keys_of(arr(&plan, "units"));
    if let Err(e) = std::fs::create_dir_all(cache_dir) {
        log(&format!("segment cache: not used: {e}"));
        return None;
    }
    // the mixed and loudness-normalised audio track rides along: mixing it again costs seconds on every render
    let audio = plan["audio_key"].as_str().map(String::from);
    let all: Vec<String> = keys.iter().cloned().chain(audio.iter().cloned()).collect();
    let got = cache::pull(ctx, url, cache_dir, &all);
    let audio_missing = audio.clone().filter(|k| !cache_dir.join(cache::rel("ac", k)).is_file());
    let pulled = got - usize::from(audio.is_some() && audio_missing.is_none());
    let pull_s = t.elapsed().as_secs_f64() - plan_s;
    log(&format!("segment cache: {pulled} of {} units found ({plan_s:.2} s plan, {pull_s:.2} s pull)", keys.len()));
    Some(Pulled { units: keys.len(), pulled, plan_s, pull_s, has_audio: audio.is_some(), audio_missing })
}

// ---- split render: plan, part, assemble -------------------------------------------------------------------------------

/// `MOSIO_SPLIT_PREFIX` is a gs:// or https:// prefix, or a local directory (tests, `docker run` with a volume).
pub fn join_url(prefix: &str, name: &str) -> String {
    if storage::is_remote(prefix) { format!("{}/{name}", prefix.trim_end_matches('/')) } else { s(&Path::new(prefix).join(name)) }
}

fn fetch_file(ctx: &Ctx, url: &str, dest: &Path) -> CrResult<()> {
    if storage::is_remote(url) {
        storage::download(ctx, url, dest)
    } else if Path::new(url).is_file() {
        std::fs::copy(url, dest)?;
        Ok(())
    } else {
        Err(CrError::fail(format!("not found: {url}")))
    }
}

fn arr<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn keys_of(units: &[Value]) -> Vec<String> {
    units.iter().filter_map(|u| u["key"].as_str().map(String::from)).collect()
}

/// Plan the split and upload plan.json; the result tells the caller how many tasks to start.
pub fn plan_job(ctx: &Ctx, env: &Env, c: &Common<'_>, prefix: &str, parts: Option<u64>, max_frames: Option<u64>) -> CrResult<Value> {
    let t0 = Instant::now();
    with_work(ctx, |base| {
        let project = open_project(ctx, env, base, &c.src, c.fps)?;
        let local = base.join("plan.json");
        let mut cmd = vec!["render".to_string(), s(&project), "--plan".into(), "-o".into(), s(&local)];
        if let Some(p) = parts.filter(|p| *p > 0) {
            cmd.extend(["--parts".into(), p.to_string()]);
        }
        if let Some(m) = max_frames.filter(|m| *m > 0) {
            cmd.extend(["--max-frames".into(), m.to_string()]);
        }
        cmd.extend(opt_args("--video", c.video));
        let with_extra = |more: &[String]| [cmd.as_slice(), more, c.extra].concat();
        let mut res = run_json(ctx, &with_extra(&[]), env, false)?;
        if let Some(cache_url) = c.cache_url {
            // second pass against the shared cache: units it holds are marked `cached`, parts made only of them are skipped
            let dir = base.join("cache");
            let pulled = cache::pull(ctx, cache_url, &dir, &keys_of(arr(&res, "units")));
            res = run_json(ctx, &with_extra(&["--cache-dir".into(), s(&dir)]), env, false)?;
            let skipped = arr(&res, "parts").iter().filter(|p| p["cached"].as_bool() == Some(true)).count();
            log(&format!("segment cache: {pulled} of {} units found, {skipped} parts skipped", arr(&res, "units").len()));
        }
        let plan_url = join_url(prefix, "plan.json");
        storage::upload(ctx, &local, &plan_url, "application/json")?;
        let ps = arr(&res, "parts");
        Ok(json!({
            "ok": true, "plan": plan_url, "parts": ps.len(), "total_frames": res.get("total_frames"),
            "content_hash": res.get("content_hash"), "estimate": res.get("estimate"),
            "warnings": res.get("warnings").cloned().unwrap_or_else(|| json!([])), "cache": res.get("cache"),
            "parts_cached": ps.iter().filter(|p| p["cached"].as_bool() == Some(true)).map(|p| p["index"].clone()).collect::<Vec<_>>(),
            "timings_s": {"total": round(t0.elapsed().as_secs_f64(), 2)}, "result": res,
        }))
    })
}

/// Render one part and upload `part-N.<ext>` with its two sidecars. A task past the last part has nothing to do.
pub fn part_job(ctx: &Ctx, env: &Env, c: &Common<'_>, prefix: &str, index: usize) -> CrResult<Value> {
    let t0 = Instant::now();
    with_work(ctx, |base| {
        let plan_file = base.join("plan.json");
        fetch_file(ctx, &join_url(prefix, "plan.json"), &plan_file)?;
        let plan = json_file(&plan_file)?;
        let n = arr(&plan, "parts").len();
        if index >= n {
            log(&format!("task {index}: the plan has {n} parts, nothing to do"));
            return Ok(json!({"ok": true, "index": index, "idle": true, "parts": n}));
        }
        let entry = &plan["parts"][index];
        if c.cache_url.is_some() && entry["cached"].as_bool() == Some(true) {
            log(&format!("task {index}: every segment of this part is in the cache, nothing to render"));
            return Ok(json!({"ok": true, "index": index, "parts": n, "skipped": "cached"}));
        }
        let project = open_project(ctx, env, base, &c.src, c.fps)?;
        let t1 = t0.elapsed().as_secs_f64();
        let container = plan["container"].as_str().unwrap_or("mp4");
        let part = base.join(format!("part-{index}.{container}"));
        let mut cmd = vec![
            "render".to_string(),
            s(&project),
            "--part".into(),
            index.to_string(),
            "--plan".into(),
            s(&plan_file),
            "-o".into(),
            s(&part),
        ];
        let cache_dir = base.join("cache");
        if let Some(cache_url) = c.cache_url {
            let keys: Vec<String> = arr(entry, "keys").iter().filter_map(|k| k.as_str().map(String::from)).collect();
            cache::pull(ctx, cache_url, &cache_dir, &keys);
            cmd.extend(["--cache-dir".into(), s(&cache_dir)]);
        }
        cmd.extend(opt_args("--video", c.video));
        if c.progress {
            cmd.extend(["--progress".into(), "jsonl".into()]);
        }
        cmd.extend(c.extra.iter().cloned());
        let watch = TmpWatch::start();
        let res = run_json(ctx, &cmd, env, c.progress);
        let tmp_peak = watch.finish();
        let res = res?;
        let t2 = t0.elapsed().as_secs_f64();
        let mut stored = Value::Null;
        if let Some(cache_url) = c.cache_url {
            // the segments this part rendered (its units that the plan did not find in the cache) go to the shared cache; the
            // assembler reads them from there, so the part video itself is not uploaded
            let (first, end) = (entry["first_unit"].as_u64().unwrap_or(0) as usize, entry["end_unit"].as_u64().unwrap_or(0) as usize);
            let units = arr(&plan, "units");
            let fresh: Vec<String> = units
                .get(first..end.min(units.len()))
                .unwrap_or(&[])
                .iter()
                .filter(|u| u["cached"].as_bool() != Some(true))
                .filter_map(|u| u["key"].as_str().map(String::from))
                .collect();
            stored = json!(cache::push(ctx, cache_url, &cache_dir, &fresh)?);
        } else {
            let stem = part.with_extension("");
            let sides = [
                (part.clone(), "video/mp4"),
                (PathBuf::from(format!("{}.part.json", s(&stem))), "application/json"),
                (PathBuf::from(format!("{}.frames.json", s(&stem))), "application/json"),
            ];
            for (f, ctype) in sides {
                let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                storage::upload(ctx, &f, &join_url(prefix, &name), ctype)?;
            }
        }
        let t3 = t0.elapsed().as_secs_f64();
        Ok(json!({
            "ok": true, "index": index, "parts": n, "segments_stored": stored, "frames": entry["frames"],
            "bytes": std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0),
            "timings_s": {"fetch": round(t1, 2), "render": round(t2 - t1, 2), "upload": round(t3 - t2, 2), "total": round(t3, 2)},
            "cgroup_memory_peak_bytes": cgroup_peak(), "tmp_peak_bytes": tmp_peak, "result": res,
        }))
    })
}

/// Download every part, join them, mix the audio once, deliver the MP4.
pub fn assemble_job(ctx: &Ctx, env: &Env, c: &Common<'_>, prefix: &str, output: Option<&str>) -> CrResult<Value> {
    let t0 = Instant::now();
    with_work(ctx, |base| {
        let plan_file = base.join("plan.json");
        fetch_file(ctx, &join_url(prefix, "plan.json"), &plan_file)?;
        let plan = json_file(&plan_file)?;
        let project = open_project(ctx, env, base, &c.src, c.fps)?;
        let cache_dir = base.join("cache");
        if let Some(cache_url) = c.cache_url {
            let units = arr(&plan, "units");
            let pulled = cache::pull(ctx, cache_url, &cache_dir, &keys_of(units));
            log(&format!("segment cache: {pulled} of {} units read", units.len()));
        }
        let container = plan["container"].as_str().unwrap_or("mp4").to_string();
        let mut files = Vec::new();
        'parts: for i in 0..arr(&plan, "parts").len() {
            for ext in [container.as_str(), "part.json", "frames.json"] {
                let dest = base.join(format!("part-{i}.{ext}"));
                if let Err(e) = fetch_file(ctx, &join_url(prefix, &format!("part-{i}.{ext}")), &dest) {
                    if c.cache_url.is_some() {
                        continue 'parts; // with a cache a part may be only there; mosio says which units are missing
                    }
                    return Err(CrError::fail(format!("part {i} is missing ({ext}): {e}")));
                }
            }
            files.push(s(&base.join(format!("part-{i}.{container}"))));
        }
        let t1 = t0.elapsed().as_secs_f64();
        let local = base.join(format!("out.{container}"));
        let mut cmd = vec!["render-assemble".to_string(), s(&project), "--plan".into(), s(&plan_file), "-o".into(), s(&local)];
        if c.cache_url.is_some() {
            cmd.extend(["--cache-dir".into(), s(&cache_dir)]);
        }
        cmd.extend(opt_args("--video", c.video));
        cmd.extend(files.iter().cloned());
        let res = run_json(ctx, &cmd, env, false)?;
        let t2 = t0.elapsed().as_secs_f64();
        let out_url = output.unwrap_or("/tmp/out/render.mp4");
        let check = ctx.verify.then(|| verify_output(&local));
        let sha = upload_and_hash(ctx, &local, out_url)?;
        let t3 = t0.elapsed().as_secs_f64();
        Ok(json!({
            "ok": true, "output": out_url, "bytes": std::fs::metadata(&local)?.len(), "parts": files.len(), "verify": check, "sha256": sha,
            "timings_s": {"fetch": round(t1, 2), "assemble": round(t2 - t1, 2), "upload": round(t3 - t2, 2), "total": round(t3, 2)},
            "result": res,
        }))
    })
}

/// Add the instance block every split step reports.
pub fn stamp(ctx: &Ctx, out: &mut Value, begin: f64, kind: &str) {
    let n = ctx.next_render();
    out["instance"] = ctx.instance_block(n, begin, json!({"kind": kind}));
}
