//! Previews, stills, inspection, historical revision trees, footage proxies and the project change watcher.

use super::LocalEngine;
use super::files::scene_seed;
use super::util::{Res, Run, bad, check_rev, hex, lock, p_i64, p_opt, p_str, rand_hex};
use crate::studio_host::iface::{HandlerCtx, RpcError};
use crate::studio_host::proto::{self, SnapshotOptions};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const MAX_REV_TREES: usize = 6;
const PROXY_CACHE_MAX: usize = 16;
const THUMB_MAX_WIDTH: f64 = 960.0;

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "JS number semantics of the Node host: floats saturate and are range-checked; timings and ids fit"
)]
fn even(n: f64) -> u32 {
    ((n / 2.0).round() * 2.0).max(2.0) as u32
}

impl LocalEngine {
    pub(super) fn dispatch_preview(&self, m: &str, p: &Value, ctx: &HandlerCtx) -> Option<Res<Value>> {
        Some(match m {
            "preview.live" => self.preview_live(p, ctx),
            "preview.frame" => self.preview_frame(p, ctx),
            "preview.stills" => self.preview_stills(p, ctx),
            "preview.board" => self.preview_board(p, ctx),
            "preview.media" => self.preview_media(p, ctx),
            "inspection.run" => self.inspection_run(p, ctx),
            _ => return None,
        })
    }

    /// revision id parameter: null or absent = the working tree
    fn rev_param(p: &Value) -> Res<Option<String>> {
        match p.get("revision_id").and_then(Value::as_str) {
            Some(r) => check_rev(r).map(|()| Some(r.to_string())),
            None => Ok(None),
        }
    }

    /// Working tree of a revision. Only `None` means the live working tree; any id (HEAD included) is materialised from the
    /// revision store, because the working tree may be dirty. Single-flight per (dir, rev), the most recent six are kept.
    pub(super) fn revision_tree(&self, dir: &Path, rev: Option<&str>, cancel: &Arc<AtomicBool>) -> Res<PathBuf> {
        let Some(rev) = rev else { return Ok(dir.to_path_buf()) };
        check_rev(rev)?;
        let key = format!("{}#{rev}", dir.display());
        let l = self.previews.get(&format!("tree:{key}"));
        let _g = lock(&l);
        if let Some(hit) = lock(&self.rev_trees).iter().find(|(k, _)| *k == key).map(|(_, t)| t.clone()).filter(|t| t.is_dir()) {
            return Ok(hit);
        }
        let tmp = self.tmp("mosio-rev-")?;
        let made =
            copy_project(dir, &tmp).map_err(|e| RpcError::new("E_INTERNAL", format!("cannot copy the project: {e}"))).and_then(|()| {
                std::fs::create_dir_all(tmp.join(".mosio/cache")).map_err(|e| RpcError::new("E_INTERNAL", e.to_string()))?;
                self.cli(vec!["rollback".into(), tmp.display().to_string(), rev.into()], Run::secs(120).cancel(cancel))
            });
        if let Err(e) = made {
            self.forget_tmp(&tmp);
            return Err(e);
        }
        let mut trees = lock(&self.rev_trees);
        trees.retain(|(k, _)| *k != key);
        trees.push((key, tmp.clone()));
        while trees.len() > MAX_REV_TREES {
            let (_, old) = trees.remove(0);
            self.forget_tmp(&old);
        }
        Ok(tmp)
    }

    fn preview_live(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let dir = self.pdir(p)?;
        let scene = p_str(p, "scene_id")?;
        let rev = Self::rev_param(p)?;
        let tree = self.revision_tree(&dir, rev.as_deref(), &ctx.cancel)?;
        let mut m = self.manifest(&tree)?;
        let mut video: Option<String> = None;
        if m.get("videos").is_some_and(|v| !v.is_null()) {
            // the active video is recorded in the live project, not in a revision's copy: pick it there, resolve in the tree
            let v = match p_opt(p, "video_id") {
                Some(v) => v.to_string(),
                None => self.resolve_video(&dir, None)?.pointer("/video/id").and_then(Value::as_str).unwrap_or("main").to_string(),
            };
            let resolved = self.resolve_video(&tree, Some(&v))?;
            let mut vm = proto::normalize_manifest(resolved.get("manifest").unwrap_or(&Value::Null))?;
            if let (Some(o), Some(vs)) = (vm.as_object_mut(), m.get("videos")) {
                o.insert("videos".into(), vs.clone());
            }
            m = vm;
            video = Some(v);
        }
        let s = m
            .get("scenes")
            .and_then(Value::as_array)
            .and_then(|a| a.iter().find(|x| x["id"] == scene.as_str()))
            .cloned()
            .ok_or_else(|| RpcError::new("E_UNKNOWN_SCENE", scene.clone()))?;
        self.urls.preview_origin(&tree)?;
        let origin = self.urls.document_origin(&tree)?;
        let nonce = rand_hex(16);
        let vq = video.as_deref().map_or(String::new(), |v| format!("&mosio_video={}", enc(v)));
        let src = s["src"].as_str().unwrap_or_default();
        Ok(json!({
            "scene_id": scene,
            "url": format!("{origin}/{src}?mosio_nonce={nonce}&mosio_scene={}{vq}", enc(&scene)),
            "origin": origin,
            "config": {"fps": m["fps"], "seed": scene_seed(m.get("seed").and_then(Value::as_u64).unwrap_or(0), &scene), "timeout_ms": self.timeout_ms()},
            "revision_id": rev,
        }))
    }

    fn preview_frame(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let (scene, frame) = (p_str(p, "scene_id")?, p_i64(p, "frame")?);
        let r = self.shots(&self.pdir(p)?, &[(scene.clone(), vec![frame])], Self::rev_param(p)?.as_deref(), None, ctx)?;
        r["stills"].get(0).cloned().ok_or_else(|| RpcError::new("E_PREVIEW_UNAVAILABLE", format!("no still for {scene}@{frame}")))
    }

    fn preview_stills(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let frames: Vec<i64> = p.get("frames").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_i64).collect();
        self.shots(&self.pdir(p)?, &[(p_str(p, "scene_id")?, frames)], Self::rev_param(p)?.as_deref(), None, ctx)
    }

    fn preview_board(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let shots: Vec<(String, Vec<i64>)> = p
            .get("shots")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|s| {
                Some((s.get("scene_id")?.as_str()?.to_string(), s.get("frames")?.as_array()?.iter().filter_map(Value::as_i64).collect()))
            })
            .collect();
        let r = self.shots(&self.pdir(p)?, &shots, Self::rev_param(p)?.as_deref(), p_opt(p, "request_id"), ctx)?;
        Ok(json!({"stills": r["stills"]}))
    }

    /// One Core run for several scenes (`mosio preview --at SCENE=F,F --progress jsonl`): each still is emitted as a
    /// `preview.still` event the moment its scene finishes. A single scene keeps the plain one-scene call.
    #[expect(
        clippy::cast_precision_loss,
        reason = "JS number semantics of the Node host: floats saturate and are range-checked; timings and ids fit"
    )]
    fn shots(&self, dir: &Path, shots: &[(String, Vec<i64>)], rev: Option<&str>, request_id: Option<&str>, ctx: &HandlerCtx) -> Res<Value> {
        let tree = self.revision_tree(dir, rev, &ctx.cancel)?;
        let l = self.previews.get(&tree.to_string_lossy());
        let _g = lock(&l);
        if ctx.cancel.load(Ordering::Relaxed) {
            return Err(RpcError::new("E_CANCELLED", "cancelled while queued"));
        }
        let out = self.tmp("mosio-stills-")?;
        let t0 = Instant::now();
        let m = self.manifest(&tree)?;
        self.expire(&out);
        let (w, h) = (m["width"].as_f64().unwrap_or(0.0), m["height"].as_f64().unwrap_or(0.0));
        let join = |f: &[i64]| f.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
        let mut a = vec!["preview".to_string(), tree.display().to_string()];
        match shots {
            [one] => a.extend(["--scene".into(), one.0.clone(), "--frames".into(), join(&one.1)]),
            many => a.extend(many.iter().flat_map(|(s, f)| ["--at".to_string(), format!("{s}={}", join(f))])),
        }
        a.extend(["-o".into(), out.display().to_string(), "--timeout-ms".into(), self.timeout_ms().to_string()]);
        let total: usize = shots.iter().map(|s| s.1.len()).sum();
        let streamed = Arc::new(std::sync::Mutex::new(std::collections::HashSet::new()));
        let stderr: Option<super::super::core::LineHook> = if shots.len() == 1 {
            None
        } else {
            a.extend(["--progress".into(), "jsonl".into()]);
            let (me, streamed, dirs, rid, rev_s) =
                (self.me.clone(), streamed, dir.display().to_string(), request_id.map(str::to_string), rev.map(str::to_string));
            Some(Arc::new(move |line: &str| {
                let Ok(ev) = serde_json::from_str::<Value>(line) else { return };
                let (Some("still"), Some(raw), Some(me)) = (ev["event"].as_str(), ev.get("still"), me.upgrade()) else { return };
                let done = {
                    let mut s = lock(&streamed);
                    s.insert(format!("{}@{}", raw["scene"], raw["frame"]));
                    s.len()
                };
                let still = me.still_doc(raw, rev_s.as_deref(), w, h, t0.elapsed().as_millis() as f64);
                me.emit(
                    json!({"type": "preview.still", "project_id": dirs, "request_id": rid, "still": still, "done": done, "total": total}),
                );
            }))
        };
        let r = self.cli(a, Run { secs: 900, cancel: Some(ctx.cancel.clone()), stderr, input: None })?;
        let elapsed = t0.elapsed().as_millis() as f64;
        let stills: Vec<Value> =
            r.get("stills").and_then(Value::as_array).into_iter().flatten().map(|s| self.still_doc(s, rev, w, h, elapsed)).collect();
        let sheet = r.get("contact_sheet").and_then(Value::as_str).map(|c| self.urls.file_url(Path::new(c), self.ttl()));
        Ok(json!({"stills": stills, "contact_sheet_url": sheet}))
    }

    /// one `PreviewFrame`: the lossless PNG by URL plus the Studio's transport thumbnail when ffmpeg can make it
    fn still_doc(&self, s: &Value, rev: Option<&str>, w: f64, h: f64, elapsed: f64) -> Value {
        let image = s["image"].as_str().unwrap_or_default();
        let boxes: Vec<Value> = s
            .get("boxes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|b| b["id"].is_string())
            .filter_map(|b| proto::box_from_core(b).ok())
            .collect();
        let mut doc = json!({
            "scene_id": s["scene"].as_str().unwrap_or_default(), "frame": s["frame"], "revision_id": rev,
            "image_url": self.urls.file_url(Path::new(image), self.ttl()), "width": w, "height": h,
            "boxes": boxes, "exact": true, "renderer_fingerprint": null, "elapsed_ms": elapsed,
        });
        if let (Some(t), Some(o)) = (self.thumbnail(Path::new(image), w, h), doc.as_object_mut()) {
            o.insert("thumbnail".into(), t);
        }
        doc
    }

    /// `<name>.png` -> `<name>.thumb.jpg` (JPEG, capped width, content-addressed URL); None when ffmpeg is missing or fails
    fn thumbnail(&self, png: &Path, src_w: f64, src_h: f64) -> Option<Value> {
        if src_w <= 0.0 {
            return None;
        }
        let width = even(THUMB_MAX_WIDTH.min(src_w));
        let height = even(src_h * f64::from(width) / src_w);
        let file = png.with_extension("thumb.jpg");
        let ok = run_ffmpeg(png, &file, width, height);
        let bytes = if ok { std::fs::read(&file).ok() } else { None };
        let Some(bytes) = bytes else {
            let _ = std::fs::remove_file(&file);
            return None;
        };
        let hash = hex(&Sha256::digest(&bytes))[..32].to_string();
        Some(
            json!({"url": self.urls.stable_file_url(&file, &hash, "jpg", self.ttl()), "mime": "image/jpeg", "width": width, "height": height, "bytes": bytes.len()}),
        )
    }

    fn preview_media(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let dir = self.pdir(p)?;
        if p_str(p, "role")? == "proxy" {
            return self.footage_proxy(&dir, p, ctx);
        }
        let head = self.head(&dir)?;
        let vid = self.export_video(&dir, p_opt(p, "video_id"))?;
        let out = lock(&self.last_export)
            .get(&format!("{}#{}#{vid}", dir.display(), head.clone().unwrap_or_default()))
            .cloned()
            .filter(|o| o.exists());
        let Some(out) = out else {
            let mut e = RpcError::new("E_NOT_FOUND", format!("no export of video '{vid}' for HEAD yet"));
            e.fix = Some("run render.start first (with this video_id)".into());
            return Err(e);
        };
        let m = self.manifest(&dir)?;
        let proj = dir.display().to_string();
        let snap = proto::snapshot_from_manifest(
            &m,
            &SnapshotOptions { project_id: &proj, revision_id: head.as_deref(), dirty: None, seq: 0, asset_url: None },
        )?;
        let info = if m.get("videos").is_some_and(|v| !v.is_null()) {
            self.cli(vec!["videos".into(), proj, "list".into()], Run::secs(60))
                .ok()
                .and_then(|l| l["videos"].as_array()?.iter().find(|v| v["id"] == vid.as_str()).cloned())
        } else {
            None
        };
        let (rate, frames) = match &info {
            Some(v) => (proto::video_rate(v), v["frames"].clone()),
            None => (snap["composition"]["rate"].clone(), snap["composition"]["total_frames"].clone()),
        };
        let name = out.to_string_lossy().to_string();
        let mime = if name.ends_with(".mp4") {
            "video/mp4"
        } else if name.ends_with(".webm") {
            "video/webm"
        } else {
            "video/quicktime"
        };
        let has_audio = m.get("audio").and_then(Value::as_array).is_some_and(|a| !a.is_empty());
        Ok(
            json!({"role": "export", "url": self.urls.file_url(&out, None), "mime": mime, "rate": rate, "total_frames": frames, "revision_id": head, "has_audio": has_audio}),
        )
    }

    /// the video an export belongs to: the given id, else what a Core call without --video uses
    fn export_video(&self, dir: &Path, video: Option<&str>) -> Res<String> {
        if let Some(v) = video {
            return Ok(v.to_string());
        }
        let raw = std::fs::read_to_string(dir.join("mosio.json")).unwrap_or_default();
        if !raw.contains("\"videos\"") {
            return Ok("main".into());
        }
        let l = self.cli(vec!["videos".into(), dir.display().to_string(), "list".into()], Run::secs(60)).ok();
        Ok(l.and_then(|l| l["selected"].as_str().map(str::to_string)).unwrap_or_else(|| "main".into()))
    }

    /// one 540p proxy per (asset content, project); it lives until the asset changes, the cache is full or the bridge closes
    fn footage_proxy(&self, dir: &Path, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let Some(path) = p_opt(p, "path") else { return Err(bad("a proxy is per footage asset: pass `path` (a declared asset)")) };
        let abs = self.media_path(dir, path)?;
        let info = self.probe_memo(dir, path, ctx)?;
        if info.get("video").is_none_or(Value::is_null) {
            return Err(RpcError::new("E_UNSUPPORTED", format!("{path} has no video stream to proxy")));
        }
        let md = std::fs::metadata(&abs).map_err(|e| RpcError::new("E_NOT_FOUND", e.to_string()))?;
        let mt = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
        let key = format!("{}\0{path}\0{}:{mt}", dir.display(), md.len());
        let reply = |file: &Path| {
            json!({"role": "proxy", "url": self.urls.file_url(file, None), "mime": "video/mp4", "rate": info["video"].get("avg_frame_rate").cloned().unwrap_or(json!({"num": 30, "den": 1})),
                   "total_frames": info["video"].get("frames").and_then(Value::as_u64).unwrap_or(0), "revision_id": null, "has_audio": info.get("audio").is_some_and(|a| !a.is_null())})
        };
        let have = || lock(&self.proxies).iter().find(|(k, f)| *k == key && f.exists()).map(|(_, f)| f.clone());
        if let Some(f) = have() {
            return Ok(reply(&f));
        }
        let l = self.previews.get(&dir.to_string_lossy());
        let _g = lock(&l);
        if let Some(f) = have() {
            return Ok(reply(&f));
        }
        let out = self.tmp("mosio-proxy-")?;
        let file = out.join("proxy.mp4");
        self.media_cli(
            vec!["media".into(), "proxy".into(), abs.display().to_string(), "--height=540".into(), "-o".into(), file.display().to_string()],
            ctx,
        )?;
        let prefix = format!("{}\0{path}\0", dir.display());
        let mut pr = lock(&self.proxies);
        pr.retain(|(k, f)| {
            let stale = k.starts_with(&prefix) && *k != key;
            if stale {
                f.parent().inspect(|d| self.forget_tmp(d));
            }
            !stale
        });
        pr.push((key, file.clone()));
        while pr.len() > PROXY_CACHE_MAX {
            let (_, f) = pr.remove(0);
            f.parent().inspect(|d| self.forget_tmp(d));
        }
        Ok(reply(&file))
    }

    fn inspection_run(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let dir = self.pdir(p)?;
        let l = self.previews.get(&dir.to_string_lossy());
        let _g = lock(&l);
        let out = self.tmp("mosio-inspect-")?;
        let mut a = vec!["inspect".to_string(), dir.display().to_string()];
        if let Some(s) = p_opt(p, "scene_id") {
            a.extend(["--scene".into(), s.into()]);
        }
        a.extend(["-o".into(), out.display().to_string()]);
        let r = self.cli(a, Run::secs(900).cancel(&ctx.cancel))?;
        self.expire(&out);
        let url = |v: &Value| v.as_str().map(|s| self.urls.file_url(Path::new(s), self.ttl()));
        let findings: Vec<Value> = r
            .get("findings")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|f| {
                let mut x = proto::finding_from_core(f);
                if let Some(img) = x.get("evidence_image").and_then(url) {
                    x["evidence_image"] = img.into();
                }
                x
            })
            .collect();
        let stills: Vec<Value> = r
            .get("stills")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|s| {
                let boxes: Vec<Value> = s
                    .get("boxes")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter(|b| b["id"].is_string())
                    .filter_map(|b| proto::box_from_core(b).ok())
                    .collect();
                json!({"scene_id": s["scene"].as_str().unwrap_or_default(), "frame": s["frame"], "image": url(&s["image"]), "boxes": boxes})
            })
            .collect();
        Ok(json!({
            "ok": r["ok"] == true, "errors": r["errors"].as_u64().unwrap_or(0), "warnings": r["warnings"].as_u64().unwrap_or(0),
            "findings": findings, "stills": stills, "contact_sheet": url(&r["contact_sheet"]),
        }))
    }

    /// Watch the project folder for edits: a polling thread (no inotify crate), one `project.changed` event per burst of
    /// writes. `.mosio`, `out`, `node_modules` and temp files are never looked at.
    pub(super) fn watch_dir(&self, dir: &Path) {
        let Some(me) = self.me.upgrade() else { return };
        let dir = dir.to_path_buf();
        let dir_c = dir.clone();
        let stop = self.stop.clone();
        std::thread::spawn(move || {
            let mut prev = scan(&dir);
            let mut pending: Vec<String> = Vec::new();
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(150));
                let now = scan(&dir);
                let changed: Vec<String> = now
                    .iter()
                    .filter(|(k, v)| prev.get(*k) != Some(v))
                    .map(|(k, _)| k.clone())
                    .chain(prev.keys().filter(|k| !now.contains_key(*k)).cloned())
                    .collect();
                if changed.is_empty() && !pending.is_empty() {
                    pending.sort();
                    pending.dedup();
                    me.emit(json!({"type": "project.changed", "project_id": dir.display().to_string(), "files": std::mem::take(&mut pending), "revision_id": null}));
                }
                pending.extend(changed);
                prev = now;
            }
        });
        self.recover_pending(&dir_c);
    }
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

fn run_ffmpeg(png: &Path, out: &Path, w: u32, h: u32) -> bool {
    let vf = format!("scale={w}:{h}:flags=lanczos:out_color_matrix=bt601:out_range=pc,format=yuvj420p");
    let Ok(mut c) = crate::childenv::command("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i"])
        .arg(png)
        .args(["-vf", &vf, "-q:v", "4", "-frames:v", "1", "-fflags", "+bitexact", "-flags:v", "+bitexact", "-map_metadata", "-1"])
        .arg(out)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let t = Instant::now();
    loop {
        match c.try_wait() {
            Ok(Some(s)) => return s.success(),
            Ok(None) if t.elapsed() < Duration::from_secs(30) => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = c.kill();
                let _ = c.wait();
                return false;
            }
        }
    }
}

/// every watched file with its (mtime, size); bounded
fn scan(dir: &Path) -> HashMap<String, (u128, u64)> {
    let mut out = HashMap::new();
    scan_into(dir, "", &mut out);
    out
}

fn scan_into(root: &Path, rel: &str, out: &mut HashMap<String, (u128, u64)>) {
    let Ok(rd) = std::fs::read_dir(root.join(rel)) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name == ".mosio"
            || name == "out"
            || name == "node_modules"
            || name.starts_with(".tmp")
            || name.ends_with('~')
            || name.ends_with(".swp")
            || name.ends_with(".tmp")
            || out.len() > 20_000
        {
            continue;
        }
        let r = if rel.is_empty() { name } else { format!("{rel}/{name}") };
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() {
            scan_into(root, &r, out);
        } else if let Ok(md) = e.metadata() {
            let mt = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
            out.insert(r, (mt, md.len()));
        }
    }
}

/// copy the project's sources and the revision store (log, revs, CAS); skip outputs and the render action cache; links are not copied
fn copy_project(src: &Path, dst: &Path) -> std::io::Result<()> {
    fn go(src: &Path, dst: &Path, rel: &Path) -> std::io::Result<()> {
        for e in std::fs::read_dir(src.join(rel))? {
            let e = e?;
            let r = rel.join(e.file_name());
            let top = r.components().next().map_or_default(|c| c.as_os_str().to_string_lossy().into_owned());
            if top == "out"
                || r.strip_prefix(".mosio/cache").is_ok_and(|rest| rest.components().next().is_some() && !rest.starts_with("cas"))
            {
                continue;
            }
            let t = e.file_type()?;
            if t.is_dir() {
                std::fs::create_dir_all(dst.join(&r))?;
                go(src, dst, &r)?;
            } else if t.is_file() {
                std::fs::copy(e.path(), dst.join(&r))?;
            }
        }
        Ok(())
    }
    go(src, dst, Path::new(""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnail_sizes_are_even() {
        assert_eq!(even(961.0), 962);
        assert_eq!(even(1.0), 2);
    }

    #[test]
    fn url_encoding_keeps_unreserved_characters() {
        assert_eq!(enc("a b/c"), "a%20b%2Fc");
        assert_eq!(enc("scene-1_x"), "scene-1_x");
    }

    #[test]
    fn copy_skips_outputs_and_the_render_cache() {
        let s = tempfile::tempdir().unwrap();
        let d = tempfile::tempdir().unwrap();
        for f in ["mosio.json", "out/a.mp4", ".mosio/cache/x", ".mosio/cache/cas/y", "scenes/a.html"] {
            std::fs::create_dir_all(s.path().join(f).parent().unwrap()).unwrap();
            std::fs::write(s.path().join(f), "x").unwrap();
        }
        copy_project(s.path(), d.path()).unwrap();
        assert!(d.path().join("scenes/a.html").is_file() && d.path().join(".mosio/cache/cas/y").is_file());
        assert!(!d.path().join("out").exists() && !d.path().join(".mosio/cache/x").exists());
    }

    #[test]
    fn scan_ignores_the_revision_store() {
        let s = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(s.path().join(".mosio")).unwrap();
        std::fs::write(s.path().join(".mosio/a"), "x").unwrap();
        std::fs::write(s.path().join("mosio.json"), "{}").unwrap();
        assert_eq!(scan(s.path()).keys().collect::<Vec<_>>(), ["mosio.json"]);
    }
}
