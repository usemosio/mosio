//! Read-only handlers: project list, snapshot, check, timeline, assets, and the one-video resolution they share.

use super::LocalEngine;
use super::util::{Res, Run, bad, check_rev, p_opt, p_str};
use crate::studio_host::iface::{HandlerCtx, RpcError};
use crate::studio_host::proto::{self, SnapshotOptions};
use serde_json::{Value, json};
use std::path::Path;

const MEDIA_EXT: &[&str] = &["mp4", "mov", "webm", "mkv", "m4a", "wav", "mp3", "png", "jpg", "jpeg", "webp"];
const HOST_MEDIA_EXT: &[&str] = &["wav", "mp3", "ogg", "m4a", "flac", "mp4", "webm", "mov"];

pub(super) fn ext_in(path: &str, list: &[&str]) -> bool {
    path.rsplit('.').next().is_some_and(|e| list.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

pub(super) fn is_media_asset(path: &str) -> bool {
    ext_in(path, MEDIA_EXT)
}

impl LocalEngine {
    pub(super) fn project_list(&self) -> Res<Value> {
        let mut out = Vec::new();
        for d in &self.dirs {
            out.push(json!({"project_id": d.display().to_string(), "name": self.manifest(d)?.get("name").cloned().unwrap_or(Value::Null)}));
        }
        Ok(Value::Array(out))
    }

    /// `mosio videos P resolve`: the list plus one video (explicit, else the active one) as a plain manifest
    pub(super) fn resolve_video(&self, dir: &Path, video: Option<&str>) -> Res<Value> {
        let mut a = vec!["videos".to_string(), dir.display().to_string(), "resolve".into()];
        if let Some(v) = video {
            a.push(format!("--video={v}"));
        }
        self.cli(a, Run::secs(60))
    }

    /// a resolved video as the runtime's manifest (it keeps the full manifest's `videos` block)
    fn video_manifest(full: &Value, resolved: &Value) -> Res<Value> {
        let mut m = proto::normalize_manifest(resolved)?;
        if let (Some(o), Some(v)) = (m.as_object_mut(), full.get("videos")) {
            o.insert("videos".into(), v.clone());
        }
        Ok(m)
    }

    /// The snapshot of one video. A project without a `videos` block never asks the Core.
    pub(super) fn snapshot(&self, project_id: &str, seq: u64, video: Option<&str>) -> Res<Value> {
        let dir = self.dir(project_id)?;
        let m = self.manifest(&dir)?;
        // the Core call and the hashing of the tree run side by side, as in the Node host
        let (head, tree) = std::thread::scope(|s| {
            let tree = s.spawn(|| self.tree_token(&dir));
            let head = self.head(&dir);
            (head, tree.join().unwrap_or_else(|_| Err(RpcError::new("E_INTERNAL", "tree token task failed"))))
        });
        let (head, tree) = (head?, tree?);
        let origin = self.urls.preview_origin(&dir)?;
        let has_videos = m.get("videos").is_some_and(|v| !v.is_null());
        let resolved = if has_videos {
            match self.resolve_video(&dir, video) {
                Ok(r) => Some(r),
                Err(e) if video.is_some() => return Err(e),
                Err(_) => None,
            }
        } else {
            None
        };
        let vm = match &resolved {
            Some(r) => Self::video_manifest(&m, r.get("manifest").unwrap_or(&Value::Null))?,
            None => m,
        };
        let audio: Vec<String> = vm
            .get("audio")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|a| a.get("src").and_then(Value::as_str).map(str::to_string))
            .collect();
        let (urls, dir_c) = (self.urls.clone(), dir.clone());
        let asset_url = move |p: &str| -> Option<String> {
            Some(if audio.iter().any(|a| a == p) || ext_in(p, HOST_MEDIA_EXT) {
                urls.media_url(&dir_c, p)
            } else {
                format!("{origin}/{p}")
            })
        };
        let proj = dir.display().to_string();
        let opts = SnapshotOptions { project_id: &proj, revision_id: head.as_deref(), dirty: None, seq, asset_url: Some(&asset_url) };
        let mut snap = proto::snapshot_from_manifest(&vm, &opts)?;
        if let Some(o) = snap.as_object_mut() {
            o.insert("tree".into(), tree.into());
            if let Some(r) = &resolved {
                o.insert("videos".into(), r.get("videos").cloned().unwrap_or(Value::Null));
                o.insert("active_video".into(), r.get("active").cloned().unwrap_or(Value::Null));
                o.insert("video_id".into(), r.pointer("/video/id").cloned().unwrap_or(Value::Null));
            }
        }
        Ok(snap)
    }

    /// A read-only snapshot of revision `rev` (`mosio show`): HEAD and the working tree are not touched.
    fn snapshot_at(&self, project_id: &str, rev: &str, seq: u64, video: Option<&str>) -> Res<Value> {
        check_rev(rev)?;
        if video.is_some() {
            let mut e = RpcError::new("E_VIDEO_UNSUPPORTED", "a snapshot of an older revision describes the primary video only");
            e.fix = Some("omit video_id".into());
            return Err(e);
        }
        let dir = self.dir(project_id)?;
        let r =
            self.cli(vec!["show".into(), dir.display().to_string(), rev.into()], Run::secs(60)).map_err(|e| super::util::scrub(e, &dir))?;
        let m = proto::normalize_manifest(r.get("manifest").unwrap_or(&Value::Null))?;
        let id = r.pointer("/revision/id").and_then(Value::as_str).map(str::to_string);
        let proj = dir.display().to_string();
        let opts = SnapshotOptions { project_id: &proj, revision_id: id.as_deref(), dirty: None, seq, asset_url: None };
        Ok(proto::snapshot_from_manifest(&m, &opts)?)
    }

    pub(super) fn project_snapshot(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let id = p_str(p, "project_id")?;
        match p.get("revision_id").and_then(Value::as_str) {
            Some(rev) => self.snapshot_at(&id, rev, ctx.last_seq, p_opt(p, "video_id")),
            None => self.snapshot(&id, ctx.last_seq, p_opt(p, "video_id")),
        }
    }

    pub(super) fn project_check(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let dir = self.pdir(p)?;
        let r = self.cli(vec!["check".into(), dir.display().to_string()], Run::secs(120).cancel(&ctx.cancel))?;
        let rep = r.pointer("/reports/0").cloned().unwrap_or(Value::Null);
        let mut findings = Vec::new();
        for (key, sev) in [("errors", "error"), ("warnings", "warning")] {
            for e in rep.get(key).and_then(Value::as_array).into_iter().flatten() {
                let mut e = e.clone();
                if let Some(o) = e.as_object_mut() {
                    o.insert("severity".into(), sev.into());
                    o.insert("detail".into(), o.get("message").cloned().unwrap_or(Value::Null));
                }
                findings.push(proto::finding_from_core(&e));
            }
        }
        Ok(json!({"ok": r.get("ok") == Some(&Value::Bool(true)), "findings": findings}))
    }

    pub(super) fn timeline_get(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let s = self.snapshot(&p_str(p, "project_id")?, ctx.last_seq, p_opt(p, "video_id"))?;
        Ok(proto::derive_timeline(&s))
    }

    pub(super) fn assets_list(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let s = self.snapshot(&p_str(p, "project_id")?, ctx.last_seq, None)?;
        s.get("assets").cloned().ok_or_else(|| bad("snapshot has no assets"))
    }
}
