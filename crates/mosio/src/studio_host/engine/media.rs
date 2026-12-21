//! Videos, render jobs, named times and native media: mostly "run `mosio X` and return its JSON".

use super::Job;
use super::LocalEngine;
use super::files::resolve_import;
use super::read::is_media_asset;
use super::util::{Res, Run, bad, lock, p_i64, p_opt, p_str, scrub};
use crate::studio_host::iface::{HandlerCtx, RpcError};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

const IMPORT_MAX: u64 = 4 * 1024 * 1024 * 1024;

fn base_required(what: &str) -> RpcError {
    let mut e = bad(&format!("{what} needs base_tree or base_revision: read the project, then edit with its tokens"));
    e.fix = Some("send the tree token (or revision id) of the snapshot you read".into());
    e
}

fn has_base(ctx: &HandlerCtx) -> bool {
    ctx.base_tree.is_some() || ctx.base_revision.is_some()
}

impl LocalEngine {
    pub(super) fn dispatch_media(&self, m: &str, p: &Value, ctx: &HandlerCtx) -> Option<Res<Value>> {
        Some(match m {
            "videos.list" => self.pdir(p).and_then(|d| self.videos_cli(vec!["videos".into(), d.display().to_string(), "list".into()], ctx)),
            "videos.duplicate" => self.videos_duplicate(p, ctx),
            "videos.set_active" => self.videos_set_active(p, ctx),
            "render.plan" => self.render_plan(p, ctx),
            "render.start" => self.render_start(p, ctx),
            "render.get" | "render.cancel" | "media.cutout_get" | "media.cutout_cancel" => self.job_op(m, p),
            "times.list" => self.times_list(p, ctx),
            "times.set" => self.times_set(p, ctx),
            "media.capabilities" => self.media_cli(vec!["media".into(), "capabilities".into()], ctx),
            "media.manifest" => self.media_manifest(p),
            "media.assets" => self.media_assets(p, ctx),
            "media.probe" => self.pdir(p).and_then(|d| self.probe_memo(&d, &p_str(p, "path")?, ctx)),
            "media.filmstrip" | "media.still" | "media.frame" => self.media_image(m, p, ctx),
            "media.waveform" => self.media_waveform(p, ctx),
            "media.cues" => self.media_cues(p, ctx),
            "media.clips" => self.pdir(p).and_then(|d| self.media_cli(vec!["media".into(), "clips".into(), d.display().to_string()], ctx)),
            "media.edit" => self.media_edit(p, ctx),
            "media.import" => self.media_import(p, ctx),
            "media.cutout" => self.media_cutout(p, ctx),
            "media.plan" => {
                self.pdir(p).and_then(|d| self.cli(vec!["plan".into(), d.display().to_string()], Run::secs(300).cancel(&ctx.cancel)))
            }
            _ => return None,
        })
    }

    /// run a `mosio media ...` command; a Core result with ok:false becomes its typed error
    pub(super) fn media_cli(&self, args: Vec<String>, ctx: &HandlerCtx) -> Res<Value> {
        self.cli_ok(args, Run::secs(600).cancel(&ctx.cancel), "E_MEDIA")
    }

    /// `mosio videos ...`; a Core result with ok:false becomes its typed error, host paths are scrubbed
    fn videos_cli(&self, args: Vec<String>, ctx: &HandlerCtx) -> Res<Value> {
        let dir = PathBuf::from(args.get(1).cloned().unwrap_or_default());
        self.cli_ok(args, Run::secs(120).cancel(&ctx.cancel), "E_INTERNAL").map_err(|e| scrub(e, &dir))
    }

    fn videos_set_active(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let d = self.pdir(p)?.display().to_string();
        let mut a = vec!["videos".into(), d, "set-active".into()];
        if let Some(x) = p_opt(p, "expect").filter(|x| !x.is_empty()) {
            a.push(format!("--expect={x}"));
        }
        a.extend(["--".into(), p_str(p, "video_id")?]);
        self.videos_cli(a, ctx)
    }

    fn videos_duplicate(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let dir = self.pdir(p)?;
        if !has_base(ctx) {
            let mut e = RpcError::new(
                "E_BASE_REQUIRED",
                "videos.duplicate needs base_tree or base_revision: read the project, then edit with its tokens",
            );
            e.fix = Some("send the tree token (or revision id) of the snapshot you read".into());
            return Err(e);
        }
        self.write_with_tree(&dir, ctx, || {
            let core_tree = self.core_tree(&dir)?;
            self.verify_base(&dir, ctx)?;
            let mut a = vec!["videos".to_string(), dir.display().to_string(), "duplicate".into(), format!("--base-tree={core_tree}")];
            a.extend(ctx.base_revision.iter().map(|r| format!("--base-rev={r}")));
            if let Some(k) = ctx
                .idempotency_key
                .as_deref()
                .filter(|k| (8..=128).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b)))
            {
                a.push(format!("--idempotency-key={k}"));
            }
            a.extend(["--author=human:studio".into(), format!("--as={}", p_str(p, "new_id")?)]);
            if let Some(n) = p_opt(p, "name").filter(|n| !n.is_empty()) {
                a.push(format!("--name={n}"));
            }
            if let Some(r) = p_opt(p, "ratio").filter(|n| !n.is_empty()) {
                a.push(format!("--ratio={r}"));
            }
            if let Some(s) = p.get("size").filter(|s| s.is_object()) {
                a.push(format!("--size={}x{}", s["width"], s["height"]));
            }
            a.extend(["--".into(), p_str(p, "video_id")?]);
            let mut r = self.cli_ok(a, Run::secs(120).cancel(&ctx.cancel), "E_INTERNAL").map_err(|e| scrub(e, &dir))?;
            let rev = r.pointer("/revision/id").cloned().unwrap_or(Value::Null);
            if let Some(o) = r.as_object_mut() {
                o.insert("revision".into(), rev);
            }
            Ok(r)
        })
    }

    fn render_plan(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let dir = self.pdir(p)?;
        let mut a = vec!["plan".to_string(), dir.display().to_string(), format!("--preset={}", p_opt(p, "preset").unwrap_or("default"))];
        a.extend(p_opt(p, "video_id").map(|v| format!("--video={v}")));
        let r = self.cli(a, Run::secs(300).cancel(&ctx.cancel))?;
        let units: Vec<Value> = r.get("units").and_then(Value::as_array).into_iter().flatten().map(|u| {
            json!({"id": u["id"].as_str().unwrap_or_default(), "status": u["status"].as_str().unwrap_or_default(), "frames": u["frames"].as_f64().unwrap_or(0.0), "reason": u["reason"].as_str().unwrap_or_default()})
        }).collect();
        Ok(
            json!({"total_frames": r["total_frames"], "frames_to_render": r["frames_to_render"], "units": units, "opaque_scenes": r.get("opaque_scenes").cloned().unwrap_or(json!([]))}),
        )
    }

    fn new_job(&self, kind: Option<&str>, preset: Option<&str>) -> Arc<Job> {
        let id = format!("job-{}", super::util::rand_hex(4));
        let mut public =
            json!({"job_id": id, "state": "queued", "progress": null, "output": null, "revision_id": null, "error": null, "report": null});
        if let (Some(k), Some(o)) = (kind, public.as_object_mut()) {
            o.insert("kind".into(), k.into());
        }
        if let (Some(pr), Some(o)) = (preset, public.as_object_mut()) {
            o.insert("preset".into(), pr.into());
        }
        let job = Arc::new(Job { public: Arc::new(std::sync::Mutex::new(public)), cancel: Arc::new(AtomicBool::new(false)) });
        lock(&self.jobs).insert(id, job.clone());
        job
    }

    fn render_start(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let dir = self.pdir(p)?;
        let preset = p_opt(p, "preset").unwrap_or("default").to_string();
        let message = p_opt(p, "message").unwrap_or("render").to_string();
        let video = p_opt(p, "video_id").map(str::to_string);
        let job = self.new_job(None, Some(&preset));
        let Some(me) = self.me.upgrade() else { return Err(RpcError::new("E_INTERNAL", "engine closed")) };
        let (base_tree, base_rev, key) = (ctx.base_tree.clone(), ctx.base_revision.clone(), ctx.idempotency_key.clone());
        let (j2, d2, sid) = (job.clone(), dir, ctx.session_id.clone());
        std::thread::spawn(move || {
            let c = HandlerCtx {
                cancel: j2.cancel.clone(),
                base_revision: base_rev,
                base_tree,
                session_id: sid,
                last_seq: 0,
                idempotency_key: key,
            };
            me.render_run(&d2, &j2, &c, &preset, &message, video.as_deref());
        });
        let mut out = lock(&job.public).clone();
        self.emit(json!({"type": "render.progress", "job": out}));
        if let Some(o) = out.as_object_mut() {
            o.insert("tree".into(), ctx.base_tree.clone().map_or(Value::Null, Value::String));
        }
        Ok(out)
    }

    fn set_job(&self, job: &Job, event: &str, f: impl FnOnce(&mut Map<String, Value>)) -> Value {
        let mut g = lock(&job.public);
        if let Some(o) = g.as_object_mut() {
            f(o);
        }
        let v = g.clone();
        drop(g);
        self.emit(json!({"type": event, "job": v}));
        v
    }

    /// Render commits a revision and reads project files for its whole run: it is a mutation, exclusive with edits.
    fn render_run(&self, dir: &Path, job: &Job, ctx: &HandlerCtx, preset: &str, message: &str, video: Option<&str>) {
        let r = self.mutation(dir, ctx, || {
            self.set_job(job, "render.progress", |o| {
                o.insert("state".into(), "running".into());
            });
            let last = Arc::new(std::sync::Mutex::new(Instant::now() - std::time::Duration::from_secs(1)));
            let (jp, me) = (job.public.clone(), self.me.clone());
            let on_line: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(move |line: &str| {
                let Ok(ev) = serde_json::from_str::<Value>(line) else { return };
                let (Some(done), Some(total)) =
                    (ev["frames_done"].as_u64(), ev["frames_total"].as_u64().or(ev["frames_to_render"].as_u64()))
                else {
                    return;
                };
                if ev["event"] != "progress" {
                    return;
                }
                let mut g = lock(&jp);
                if let Some(o) = g.as_object_mut() {
                    o.insert("progress".into(), json!({"frames_done": done, "frames_total": total}));
                }
                let v = g.clone();
                drop(g);
                let mut l = lock(&last);
                if l.elapsed().as_millis() >= 100 {
                    *l = Instant::now();
                    if let Some(e) = me.upgrade() {
                        e.emit(json!({"type": "render.progress", "job": v}));
                    }
                }
            });
            let mut a = vec!["render".to_string(), dir.display().to_string(), format!("--preset={preset}"), format!("--message={message}")];
            a.extend(video.map(|v| format!("--video={v}")));
            a.push("--progress=jsonl".into());
            self.cli(a, Run { secs: 6 * 3600, cancel: Some(job.cancel.clone()), stderr: Some(on_line), input: None })
        });
        match r {
            Ok(r) => {
                let rev = r.get("revision").and_then(Value::as_str).map(str::to_string);
                let output = r.get("output").and_then(Value::as_str).map(PathBuf::from);
                let failed = r.get("ok") == Some(&Value::Bool(false));
                if let (Some(o), Some(rev)) = (&output, &rev) {
                    let vid = r.pointer("/video/id").and_then(Value::as_str).or(video).unwrap_or("main");
                    lock(&self.last_export).insert(format!("{}#{rev}#{vid}", dir.display()), o.clone());
                }
                let url = output.as_ref().map(|o| self.urls.file_url(o, None));
                self.set_job(job, "render.progress", |o| {
                    o.insert("state".into(), if failed { "failed" } else { "succeeded" }.into());
                    o.insert("output".into(), url.into());
                    o.insert("revision_id".into(), rev.into());
                    o.insert("report".into(), r);
                });
            }
            Err(e) => {
                let state = if e.code == "E_CANCELLED" { "cancelled" } else { "failed" };
                self.set_job(job, "render.progress", |o| {
                    o.insert("state".into(), state.into());
                    o.insert("error".into(), crate::studio_host::proto::rpc_error_json(&e));
                });
            }
        }
    }

    /// render.get / render.cancel / `media.cutout_get` / `media.cutout_cancel`
    fn job_op(&self, m: &str, p: &Value) -> Res<Value> {
        let id = p_str(p, "job_id")?;
        let job = lock(&self.jobs).get(&id).cloned().ok_or_else(|| RpcError::new("E_NOT_FOUND", format!("no job {id}")))?;
        if m.ends_with("cancel") {
            let state = lock(&job.public)["state"].as_str().unwrap_or_default().to_string();
            if state == "running" || state == "queued" {
                job.cancel.store(true, Ordering::Relaxed);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        Ok(lock(&job.public).clone())
    }

    fn times_list(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let dir = self.pdir(p)?;
        self.refuse_multi(&dir, "times.list")?;
        let mut a = vec!["scene".to_string(), "times".into(), dir.display().to_string()];
        a.extend(p_opt(p, "scene_id").map(|s| format!("--scene={s}")));
        let l = self.previews.get(&dir.to_string_lossy());
        let _g = lock(&l);
        let r = self.cli(a, Run::secs(300).cancel(&ctx.cancel)).map_err(|e| scrub(e, &dir))?;
        Ok(json!({"scenes": r.get("scenes"), "tree": r.get("tree"), "complete": r.get("complete")}))
    }

    fn times_set(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let dir = self.pdir(p)?;
        self.refuse_multi(&dir, "times.set")?;
        if !has_base(ctx) {
            return Err(base_required("times.set"));
        }
        let secs = match p.get("seconds").and_then(Value::as_f64) {
            Some(s) => format!("{s:.6}"),
            None => "reset".into(),
        };
        let op = vec!["time-point".into(), "--".into(), p_str(p, "scene_id")?, p_str(p, "label")?, secs];
        self.write_with_tree(&dir, ctx, || self.core_edit(&dir, op, ctx))
    }

    /// `mosio edit P <op>` with the Core's own tree token as the base (the Core's token is read first, then the client's
    /// base is checked, so an out-of-process write in between is seen by one of the two)
    fn core_edit(&self, dir: &Path, op: Vec<String>, ctx: &HandlerCtx) -> Res<Value> {
        let core_tree = self.core_tree(dir)?;
        self.verify_base(dir, ctx)?;
        let mut a = vec!["edit".to_string(), dir.display().to_string(), format!("--base-tree={core_tree}")];
        a.extend(ctx.base_revision.iter().map(|r| format!("--base-rev={r}")));
        a.push("--author=human:studio".into());
        a.extend(op);
        self.cli(a, Run::secs(120).cancel(&ctx.cancel)).map_err(|e| scrub(e, dir))
    }

    fn media_manifest(&self, p: &Value) -> Res<Value> {
        let dir = self.pdir(p)?;
        self.refuse_multi(&dir, "media.manifest")?;
        let mut m = self.manifest(&dir)?;
        if let Some(o) = m.as_object_mut() {
            o.remove("rate");
        }
        Ok(m)
    }

    /// a declared media asset -> absolute path; anything mosio.json `assets` does not declare is refused
    pub(super) fn media_path(&self, dir: &Path, rel: &str) -> Res<PathBuf> {
        let m = self.manifest(dir)?;
        if !m.get("assets").and_then(Value::as_array).is_some_and(|a| a.iter().any(|x| x.as_str() == Some(rel))) {
            let mut e = RpcError::new("E_UNDECLARED_ASSET", format!("{rel} is not a declared asset of this project"));
            e.fix = Some("declare it first (media.import, or add it to mosio.json assets)".into());
            return Err(e);
        }
        if Path::new(rel).components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
            return Err(RpcError::new("E_PATH", format!("{rel} escapes the project directory")));
        }
        Ok(dir.join(rel))
    }

    /// probe results keyed by (path, size, mtime): assets lists re-probe only what changed
    pub(super) fn probe_memo(&self, dir: &Path, rel: &str, ctx: &HandlerCtx) -> Res<Value> {
        let abs = self.media_path(dir, rel)?;
        let md = std::fs::metadata(&abs).ok();
        let stamp = md.as_ref().map_or((0, 0), |m| {
            (m.len(), m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos()))
        });
        let key = format!("{}|{}|{}", abs.display(), stamp.0, stamp.1);
        if let Some(hit) = lock(&self.probe_cache).get(&key) {
            return Ok(hit.clone());
        }
        let r = self.media_cli(vec!["media".into(), "probe".into(), abs.display().to_string()], ctx)?;
        let info = r.get("media").cloned().unwrap_or(r);
        let mut c = lock(&self.probe_cache);
        if c.len() > 512 {
            c.clear();
        }
        c.insert(key, info.clone());
        Ok(info)
    }

    fn media_assets(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let dir = self.pdir(p)?;
        self.refuse_multi(&dir, "media.assets")?;
        let m = self.manifest(&dir)?;
        let list = m.get("assets").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).filter(|a| is_media_asset(a));
        Ok(Value::Array(
            list.map(|a| match self.probe_memo(&dir, a, ctx) {
                Ok(info) => json!({"path": a, "info": info, "error": null, "proxy": null}),
                Err(e) => json!({"path": a, "info": null, "error": {"code": e.code, "message": e.message}, "proxy": null}),
            })
            .collect(),
        ))
    }

    /// media.filmstrip / media.still / media.frame: an image the bridge serves by URL with a TTL
    fn media_image(&self, m: &str, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let dir = self.pdir(p)?;
        let (prefix, file, mut a) = match m {
            "media.filmstrip" => {
                let abs = self.media_path(&dir, &p_str(p, "path")?)?;
                (
                    "mosio-film-",
                    "filmstrip.jpg",
                    vec![
                        "media".to_string(),
                        "filmstrip".into(),
                        abs.display().to_string(),
                        format!("--count={}", p_i64(p, "count")?),
                        format!("--height={}", p_i64(p, "height")?),
                    ],
                )
            }
            "media.still" => {
                let abs = self.media_path(&dir, &p_str(p, "path")?)?;
                let at = match p.get("frame").and_then(Value::as_i64) {
                    Some(f) => format!("--frame={f}"),
                    None => format!("--time={}", p.get("time").map_or(String::new(), std::string::ToString::to_string)),
                };
                let mut a = vec!["media".to_string(), "still".into(), abs.display().to_string(), at];
                a.extend(p.get("width").and_then(Value::as_i64).filter(|w| *w != 0).map(|w| format!("--width={w}")));
                ("mosio-still-", "still.png", a)
            }
            _ => (
                "mosio-mframe-",
                "frame.jpg",
                vec!["media".to_string(), "frame".into(), dir.display().to_string(), format!("--frame={}", p_i64(p, "frame")?)],
            ),
        };
        let l = self.previews.get(&dir.to_string_lossy());
        let _g = lock(&l);
        let out = self.tmp(prefix)?;
        let img = out.join(file);
        a.extend(["-o".into(), img.display().to_string()]);
        let mut r = self.media_cli(a, ctx)?;
        self.expire(&out);
        if let Some(o) = r.as_object_mut() {
            o.insert("url".into(), self.urls.file_url(&img, self.ttl()).into());
        }
        Ok(r)
    }

    fn media_waveform(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let dir = self.pdir(p)?;
        let abs = self.media_path(&dir, &p_str(p, "path")?)?;
        let l = self.previews.get(&dir.to_string_lossy());
        let _g = lock(&l);
        self.media_cli(
            vec![
                "media".into(),
                "waveform".into(),
                abs.display().to_string(),
                format!("--samples-per-pixel={}", p_i64(p, "samples_per_pixel")?),
            ],
            ctx,
        )
    }

    fn media_cues(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let dir = self.pdir(p)?;
        let abs = self.media_path(&dir, &p_str(p, "path")?)?;
        let r = self.media_cli(vec!["media".into(), "captions".into(), abs.display().to_string()], ctx)?;
        Ok(r.get("cues").cloned().unwrap_or(json!([])))
    }

    fn media_edit(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let dir = self.pdir(p)?;
        let edit = p.get("edit").cloned().unwrap_or(Value::Null);
        let op = edit.get("op").and_then(Value::as_str).unwrap_or_default();
        if matches!(op, "scene-move" | "scene-retime" | "scene-meta") {
            if !has_base(ctx) {
                return Err(base_required(&format!("media.edit {op}")));
            }
            return self.write_with_tree(&dir, ctx, || self.scene_edit(&dir, &edit, ctx));
        }
        let args = media_edit_args(&dir, &edit)?;
        self.write_with_tree(&dir, ctx, || self.media_cli(args, ctx))
    }

    /// `mosio edit P scene-move|scene-retime|scene-meta` (base protocol as `core_edit`)
    fn scene_edit(&self, dir: &Path, e: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let s = |k: &str| e.get(k).and_then(Value::as_str).map(str::to_string);
        let op = match e["op"].as_str().unwrap_or_default() {
            "scene-move" => vec!["scene-move".to_string(), format!("--index={}", e["index"])],
            "scene-meta" => {
                let mut v = vec!["scene-meta".to_string()];
                for k in ["title", "role"] {
                    if let Some(x) = e.get(k) {
                        v.push(format!("--{k}={}", x.as_str().unwrap_or("")));
                    }
                }
                v
            }
            _ => vec![
                "scene-retime".to_string(),
                format!(
                    "--duration={}",
                    e["duration"].as_i64().map_or_else(|| e["duration"].as_str().unwrap_or("").to_string(), |n| format!("{n}f"))
                ),
            ],
        };
        let mut full = op;
        full.extend(["--".into(), s("scene").unwrap_or_default()]);
        self.core_edit(dir, full, ctx)
    }

    fn media_import(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let dir = self.pdir(p)?;
        let file = resolve_import(&self.o.import_roots, &p_str(p, "source")?, self.o.import_max_bytes.unwrap_or(IMPORT_MAX))?;
        let mut a = vec!["media".to_string(), "import".into(), dir.display().to_string(), file.display().to_string()];
        a.extend(p_opt(p, "as").map(|x| format!("--as={x}")));
        self.write_with_tree(&dir, ctx, || self.media_cli(a, ctx))
    }

    fn media_cutout(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let dir = self.pdir(p)?;
        let path = p_str(p, "path")?;
        let src = self.media_path(&dir, &path)?;
        let stem = Path::new(&path).file_stem().map_or_default(|s| s.to_string_lossy().into_owned());
        let dest = p_opt(p, "as").map_or_else(|| format!("assets/cutouts/{stem}-cutout.webm"), str::to_string);
        let mut args = vec!["media".to_string(), "cutout".into(), src.display().to_string()];
        for k in ["model", "feather", "erode", "smooth"] {
            args.push(format!("--{k}={}", p.get(k).map_or(String::new(), |v| v.as_str().map_or_else(|| v.to_string(), str::to_string))));
        }
        args.push("--progress=jsonl".into());
        if let Some(c) = p.get("clamp").and_then(Value::as_array).filter(|c| c.len() == 2) {
            args.push(format!("--clamp={},{}", c[0], c[1]));
        }
        for (k, flag) in [("keep", "--keep"), ("drop", "--drop")] {
            args.extend(
                p.get(k)
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|b| format!("{flag}={}", b.as_str().map_or_else(|| b.to_string(), str::to_string))),
            );
        }
        if p.get("keep_all") == Some(&Value::Bool(true)) {
            args.push("--keep-all".into());
        }
        if p.get("decontaminate") == Some(&Value::Bool(false)) {
            args.push("--no-decontaminate".into());
        }
        if let Some(v) = p.get("skip_empty").filter(|v| !v.is_null()) {
            args.push(format!("--skip-empty={v}"));
        }
        let job = self.new_job(Some("media.cutout"), None);
        let Some(me) = self.me.upgrade() else { return Err(RpcError::new("E_INTERNAL", "engine closed")) };
        let c = HandlerCtx {
            cancel: job.cancel.clone(),
            base_revision: ctx.base_revision.clone(),
            base_tree: ctx.base_tree.clone(),
            session_id: ctx.session_id.clone(),
            last_seq: 0,
            idempotency_key: None,
        };
        let (j2, d2) = (job.clone(), dir);
        std::thread::spawn(move || me.cutout_run(&d2, &j2, &c, args, &dest));
        let mut out = lock(&job.public).clone();
        self.emit(json!({"type": "media.job", "job": out}));
        if let Some(o) = out.as_object_mut() {
            o.insert("tree".into(), ctx.base_tree.clone().map_or(Value::Null, Value::String));
        }
        Ok(out)
    }

    /// like render: the job owns the write lock for its whole run (it declares an asset and commits a revision)
    fn cutout_run(&self, dir: &Path, job: &Job, ctx: &HandlerCtx, args: Vec<String>, dest: &str) {
        let r = self.mutation(dir, ctx, || {
            self.set_job(job, "media.job", |o| {
                o.insert("state".into(), "running".into());
            });
            let out = self.tmp("mosio-cutout-")?;
            let file = out.join("cutout.webm");
            let (jp, me, last) =
                (job.public.clone(), self.me.clone(), Arc::new(std::sync::Mutex::new(Instant::now() - std::time::Duration::from_secs(1))));
            let on_line: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(move |line: &str| {
                let Ok(ev) = serde_json::from_str::<Value>(line) else { return };
                let (Some(d), Some(t)) = (ev["frames_done"].as_u64(), ev["frames_total"].as_u64()) else { return };
                let mut g = lock(&jp);
                if let Some(o) = g.as_object_mut() {
                    o.insert("progress".into(), json!({"frames_done": d, "frames_total": t}));
                }
                let v = g.clone();
                drop(g);
                let mut l = lock(&last);
                if l.elapsed().as_millis() >= 100 {
                    *l = Instant::now();
                    if let Some(e) = me.upgrade() {
                        e.emit(json!({"type": "media.job", "job": v}));
                    }
                }
            });
            let mut a = args;
            a.extend(["-o".into(), file.display().to_string()]);
            let res =
                self.cli(a, Run { secs: 6 * 3600, cancel: Some(job.cancel.clone()), stderr: Some(on_line), input: None }).and_then(|r| {
                    if r.get("ok") == Some(&Value::Bool(false)) {
                        return Err(RpcError::new(
                            r.get("code").and_then(Value::as_str).unwrap_or("E_CUTOUT_INFER"),
                            r.get("error").and_then(Value::as_str).unwrap_or("mosio media cutout failed"),
                        ));
                    }
                    let imp = self.cli_ok(
                        vec![
                            "media".into(),
                            "import".into(),
                            dir.display().to_string(),
                            file.display().to_string(),
                            format!("--as={dest}"),
                        ],
                        Run::secs(600).cancel(&job.cancel),
                        "E_MEDIA",
                    )?;
                    Ok((r, imp))
                });
            self.forget_tmp(&out);
            res
        });
        match r {
            Ok((report, imp)) => {
                let rev = imp.pointer("/revision/id").cloned().unwrap_or(Value::Null);
                self.set_job(job, "media.job", |o| {
                    o.insert("state".into(), "succeeded".into());
                    o.insert("output".into(), dest.into());
                    o.insert("revision_id".into(), rev);
                    let mut rep = report;
                    if let Some(m) = rep.as_object_mut() {
                        m.insert("output".into(), dest.into());
                    }
                    o.insert("report".into(), rep);
                });
            }
            Err(e) => {
                let e = scrub(e, dir);
                let state = if e.code == "E_CANCELLED" { "cancelled" } else { "failed" };
                self.set_job(job, "media.job", |o| {
                    o.insert("state".into(), state.into());
                    o.insert("error".into(), crate::studio_host::proto::rpc_error_json(&e));
                });
            }
        }
    }
}

/// argv for `mosio media edit P <op>`: options as `--k=v` BEFORE `--`, user-supplied ids and texts after it, so a value
/// starting with "-" is never read as a flag
fn media_edit_args(dir: &Path, e: &Value) -> Res<Vec<String>> {
    let mut opts: Vec<String> = Vec::new();
    let mut pos: Vec<String> = Vec::new();
    let st = |k: &str| e.get(k).map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_string));
    let mut flag = |k: &str, v: Option<String>| {
        if let Some(v) = v {
            opts.push(format!("--{k}={v}"));
        }
    };
    let op = e.get("op").and_then(Value::as_str).unwrap_or_default();
    let clip = st("clip");
    match op {
        "trim" => {
            pos.extend(clip);
            flag("head", Some(st("head").unwrap_or("0".into())));
            flag("tail", Some(st("tail").unwrap_or("0".into())));
        }
        "split" => {
            pos.extend(clip);
            flag("at", st("at"));
            flag("new-id", st("new_id"));
        }
        "slip" => {
            pos.extend(clip);
            flag("by", st("by"));
        }
        "move" => {
            pos.extend(clip);
            flag("to", st("to"));
        }
        "speed" => {
            pos.extend(clip);
            pos.extend(st("speed"));
            if e.get("keep_source_range") == Some(&Value::Bool(true)) {
                opts.push("--keep-source-range".into());
            }
        }
        "freeze" => {
            pos.extend(clip);
            flag("at", st("at"));
            flag("frames", st("frames"));
        }
        "crop" => {
            pos.extend(clip);
            for k in ["left", "top", "right", "bottom"] {
                flag(k, Some(e["crop"].get(k).map_or("0".into(), std::string::ToString::to_string)));
            }
        }
        "fit" => {
            pos.extend(clip);
            pos.extend(st("fit"));
        }
        "transform" => {
            pos.extend(clip);
            for k in ["x", "y", "scale", "rotation"] {
                flag(k, e["transform"].get(k).map(std::string::ToString::to_string));
            }
        }
        "opacity" => {
            pos.extend(clip);
            pos.extend(st("opacity"));
        }
        "gain" => {
            pos.extend(clip);
            pos.extend(st("db"));
        }
        "fade" => {
            pos.extend(clip);
            flag("in", st("fade_in"));
            flag("out", st("fade_out"));
        }
        "mute" | "unmute" => pos.extend(clip),
        "transition" => {
            pos.extend(clip);
            pos.extend(st("kind"));
            flag("frames", st("frames"));
        }
        "track" => {
            pos.extend(st("track"));
            flag("gain-db", st("gain_db"));
            flag("mute", st("mute"));
            flag("solo", st("solo"));
        }
        "caption-text" => {
            pos.extend(st("captions"));
            pos.extend(st("index"));
            pos.extend(st("text"));
        }
        _ => return Err(RpcError::new("E_INTERNAL", "scene ops go through `mosio edit`, not `mosio media edit`")),
    }
    let mut a = vec!["media".to_string(), "edit".into(), dir.display().to_string(), op.to_string()];
    a.extend(opts);
    a.push("--".into());
    a.extend(pos);
    Ok(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_edit_puts_options_before_the_separator() {
        let a = media_edit_args(Path::new("/p"), &json!({"op": "trim", "clip": "-a", "head": 3})).unwrap();
        assert_eq!(a, ["media", "edit", "/p", "trim", "--head=3", "--tail=0", "--", "-a"]);
    }

    #[test]
    fn scene_ops_are_not_media_edits() {
        assert_eq!(media_edit_args(Path::new("/p"), &json!({"op": "scene-move"})).unwrap_err().code, "E_INTERNAL");
    }
}
