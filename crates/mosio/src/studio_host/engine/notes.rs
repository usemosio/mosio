//! Review notes (`mosio notes ...`): the Core owns the document, the capture and the revision each write records.

use super::LocalEngine;
use super::files::read_capture;
use super::util::{Res, Run, bad, lock, p_i64, p_opt, p_str, scrub};
use crate::studio_host::iface::{HandlerCtx, RpcError};
use serde_json::{Value, json};
use std::path::Path;

const CAPTURE_SECS: u64 = 180;

impl LocalEngine {
    pub(super) fn dispatch_notes(&self, m: &str, p: &Value, ctx: &HandlerCtx) -> Option<Res<Value>> {
        let dir = match self.pdir(p) {
            Ok(d) => d,
            Err(e) => return Some(Err(e)),
        };
        let d = dir.display().to_string();
        let id = || p_str(p, "id");
        Some(match m {
            "notes.list" => self.notes_list(&dir, p),
            "notes.get" => id().and_then(|id| self.notes_get(&dir, &id)),
            "notes.add" => self.notes_add(&dir, p, ctx),
            "notes.reply" => id().and_then(|id| {
                self.note_write(&dir, ctx, vec!["notes".into(), "reply".into(), d, id, format!("--text={}", p_str(p, "text")?)])
            }),
            "notes.resolve" => id().and_then(|id| {
                let mut a = vec![
                    "notes".into(),
                    "resolve".into(),
                    d,
                    id,
                    format!("--revision={}", p_str(p, "revision_id")?),
                    format!("--status={}", p_str(p, "status")?),
                ];
                if let Some(t) = p_opt(p, "text").filter(|t| !t.is_empty()) {
                    a.push(format!("--text={t}"));
                }
                self.note_write(&dir, ctx, a)
            }),
            "notes.reopen" | "notes.delete" => {
                id().and_then(|id| self.note_write(&dir, ctx, vec!["notes".into(), m.trim_start_matches("notes.").into(), d, id]))
            }
            "notes.restore" => {
                let note = p.get("note").cloned().unwrap_or(Value::Null);
                self.note_write(&dir, ctx, vec!["notes".into(), "restore".into(), d, format!("--note={note}")])
                    .inspect(|r| self.queue_if_pending(&dir, r))
            }
            _ => return None,
        })
    }

    /// `mosio notes ...` read: a Core result with ok:false becomes its typed error, host paths are scrubbed
    fn note_cli(&self, dir: &Path, args: Vec<String>, r: Run) -> Res<Value> {
        self.cli_ok(args, r, "E_NOTES").map_err(|e| scrub(e, dir))
    }

    fn queue_if_pending(&self, dir: &Path, r: &Value) {
        if r.get("capture").and_then(Value::as_str) == Some("pending")
            && let Some(id) = r.pointer("/note/id").and_then(Value::as_str)
        {
            self.queue_capture(dir, id);
        }
    }

    fn notes_list(&self, dir: &Path, p: &Value) -> Res<Value> {
        let status = p_str(p, "status")?;
        let r = self.note_cli(
            dir,
            vec!["notes".into(), "list".into(), dir.display().to_string(), format!("--status={status}"), "--full".into()],
            Run::secs(120),
        )?;
        self.queue_pending(dir, &r);
        Ok(json!({"counts": r.get("counts"), "notes": r.get("notes")}))
    }

    /// queue the capture of every note a restart left pending
    fn queue_pending(&self, dir: &Path, r: &Value) {
        for n in r.get("notes").and_then(Value::as_array).into_iter().flatten() {
            if n.get("capture_status").and_then(Value::as_str) == Some("pending")
                && let Some(id) = n.get("id").and_then(Value::as_str)
            {
                self.queue_capture(dir, id);
            }
        }
    }

    fn notes_get(&self, dir: &Path, id: &str) -> Res<Value> {
        let r = self.note_cli(dir, vec!["notes".into(), "show".into(), dir.display().to_string(), id.into()], Run::secs(120))?;
        let capture_url = r.pointer("/note/capture/path").and_then(Value::as_str).and_then(|path| {
            // a capture that is missing or not a plain PNG is simply not shown
            let bytes = read_capture(dir, path).ok()?;
            let out = self.tmp("mosio-note-").ok()?;
            let file = out.join("capture.png");
            std::fs::write(&file, bytes).ok()?;
            self.expire(&out);
            Some(self.urls.file_url(&file, self.ttl()))
        });
        let proj = r.get("project").cloned().unwrap_or(Value::Null);
        Ok(json!({
            "note": r.get("note"), "source": r.get("source").cloned().unwrap_or(Value::Null),
            "changed_since_note": proj.get("changed_since_note") == Some(&Value::Bool(true)),
            "head": proj.get("head").cloned().unwrap_or(Value::Null), "capture_url": capture_url,
        }))
    }

    fn notes_add(&self, dir: &Path, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        // the region is drawn on the frame of the tree the person looked at: a base is required so a different video is never captured
        if ctx.base_tree.is_none() && ctx.base_revision.is_none() {
            let mut e = bad("notes.add needs base_tree or base_revision: the state of the video the region was drawn on");
            e.fix = Some("send the tree token of your last snapshot as base_tree (the SDK does)".into());
            return Err(e);
        }
        let mut a = vec!["notes".into(), "add".into(), dir.display().to_string(), format!("--frame={}", p_i64(p, "frame")?)];
        if let Some(n) = p.get("end_frame").and_then(Value::as_i64) {
            a.push(format!("--end-frame={n}"));
        }
        if let Some(s) = p.get("shape").filter(|s| !s.is_null()) {
            a.push(format!("--shape={s}"));
        }
        a.push(format!("--text={}", p_str(p, "text")?));
        for (k, flag) in [("label", "label"), ("kind", "kind")] {
            if let Some(v) = p_opt(p, k).filter(|v| !v.is_empty()) {
                a.push(format!("--{flag}={v}"));
            }
        }
        if let Some(d) = p.get("drawings").and_then(Value::as_array).filter(|d| !d.is_empty()) {
            a.push(format!("--drawings={}", Value::Array(d.clone())));
        }
        a.push(if p.get("wait_capture") == Some(&Value::Bool(true)) { "--wait-capture" } else { "--defer-capture" }.into());
        let r = self.note_write(dir, ctx, a)?;
        self.queue_if_pending(dir, &r);
        Ok(r)
    }

    /// One transaction under the write lock (client base checked first), the Core applying it under its own project lock
    /// against the Core's token read right after, as `human:studio`. The result carries the revision and the post-write tree.
    fn note_write(&self, dir: &Path, ctx: &HandlerCtx, args: Vec<String>) -> Res<Value> {
        let r = self.write_with_tree(dir, ctx, || {
            let core_tree = self.core_tree(dir)?;
            let mut it = args.into_iter();
            let (cmd, sub) = (it.next().unwrap_or_default(), it.next().unwrap_or_default());
            let mut full = vec![cmd, sub, format!("--base-tree={core_tree}"), "--author=human:studio".into()];
            full.extend(it);
            self.note_cli(dir, full, Run::secs(300).cancel(&ctx.cancel))
        })?;
        let info =
            self.log_entry(&dir.display().to_string(), r.get("revision").and_then(Value::as_str), "the revision a note write recorded")?;
        self.emit(json!({"type": "revision.created", "project_id": dir.display().to_string(), "revision": info}));
        self.emit(json!({"type": "revision.head_moved", "project_id": dir.display().to_string(), "revision_id": info.get("id")}));
        let mut rev = info;
        if let Some(o) = rev.as_object_mut() {
            o.insert("tree".into(), r.get("tree").cloned().unwrap_or(Value::Null));
        }
        let mut out = json!({"note": r.get("note"), "revision": rev, "tree": r.get("tree")});
        if let (Some(c), Some(o)) = (r.get("capture").and_then(Value::as_str), out.as_object_mut()) {
            o.insert("capture".into(), c.into());
        }
        Ok(out)
    }

    /// Take the pending capture of a note in the background. Captures of one project run one at a time; the slow part (a
    /// browser) runs outside the write lock, only the short attach takes it. A failed capture marks the note `failed`.
    pub(super) fn queue_capture(&self, dir: &Path, id: &str) {
        let key = format!("{}\0{id}", dir.display());
        if !lock(&self.capturing).insert(key.clone()) {
            return;
        }
        let Some(me) = self.me.upgrade() else { return };
        let (dir, id) = (dir.to_path_buf(), id.to_string());
        std::thread::spawn(move || {
            let l = me.captures.get(&dir.to_string_lossy());
            let _g = lock(&l);
            me.run_capture(&dir, &id);
            lock(&me.capturing).remove(&key);
        });
    }

    fn run_capture(&self, dir: &Path, id: &str) {
        let stage = self.tmp("mosio-cap-").ok();
        let first = stage.as_ref().ok_or_else(|| RpcError::new("E_INTERNAL", "no temp dir")).and_then(|s| {
            self.note_cli(
                dir,
                vec!["notes".into(), "capture".into(), dir.display().to_string(), id.into(), format!("--stage={}", s.display())],
                Run::secs(CAPTURE_SECS),
            )
        });
        let args = match (&first, &stage) {
            (Ok(_), Some(s)) => vec![format!("--attach={}", s.display())],
            (Err(e), _) => vec![format!("--fail={}", fail_text(&scrub(e.clone(), dir).message))],
            _ => vec!["--fail=no stage".into()],
        };
        let done = self
            .attach_capture(dir, id, &args)
            .or_else(|e| self.attach_capture(dir, id, &[format!("--fail={}", fail_text(&scrub(e, dir).message))]));
        if let Ok(r) = done {
            let ok = r.get("capture").and_then(Value::as_str) == Some("attached");
            self.emit(json!({"type": "notes.capture", "project_id": dir.display().to_string(), "note_id": id, "capture": if ok { "attached" } else { "failed" }, "note": r.get("note")}));
        }
        // not even the failure could be written: the note stays pending and is queued again at the next notes.list
        if let Some(s) = stage {
            self.forget_tmp(&s);
        }
    }

    /// The short attach, under the write lock, with the Core's own tree token as the base; one retry on a conflict. The
    /// alias old -> new is recorded only when the Core's token after the attach is still the one the attach reported.
    fn attach_capture(&self, dir: &Path, id: &str, args: &[String]) -> Res<Value> {
        let l = self.writes.get(&dir.to_string_lossy());
        let _g = lock(&l);
        for attempt in 0..2 {
            let base = self.core_tree(dir)?;
            let before = self.tree_token(dir)?;
            let mut a = vec!["notes".into(), "capture".into(), dir.display().to_string(), id.into(), format!("--base-tree={base}")];
            a.extend(args.iter().cloned());
            match self.note_cli(dir, a, Run::secs(120)) {
                Ok(out) => {
                    let after = self.tree_token(dir)?;
                    if before != after && out.get("tree").and_then(Value::as_str) == Some(self.core_tree(dir)?.as_str()) {
                        let mut al = lock(&self.tree_alias);
                        if al.len() > 512 {
                            al.clear();
                        }
                        al.insert(before, after);
                    }
                    return Ok(out);
                }
                Err(e) if attempt == 0 && e.code == "E_REVISION_CONFLICT" => {}
                Err(e) => return Err(e),
            }
        }
        Err(RpcError::new("E_REVISION_CONFLICT", "the capture could not be attached"))
    }

    /// queue the capture of every note a restart left pending
    pub(super) fn recover_pending(&self, dir: &Path) {
        if let Ok(r) = self.note_cli(dir, vec!["notes".into(), "list".into(), dir.display().to_string(), "--full".into()], Run::secs(120)) {
            self.queue_pending(dir, &r);
        }
    }
}

fn fail_text(s: &str) -> String {
    s.chars().take(400).collect()
}
