//! Revisions, edits and project files: the handlers that read or change what the project is made of.

use super::LocalEngine;
use super::files::{list_editable, read_editable};
use super::util::{Res, Run, bad, check_rev, p_opt, p_str, scrub};
use crate::studio_host::iface::{HandlerCtx, RpcError};
use crate::studio_host::proto::{self, SnapshotOptions};
use serde_json::{Value, json};
use std::path::Path;

impl LocalEngine {
    pub(super) fn dispatch_write(&self, m: &str, p: &Value, ctx: &HandlerCtx) -> Option<Res<Value>> {
        Some(match m {
            "revisions.log" => self.revisions_log(p),
            "revisions.diff" => self.revisions_diff(p, ctx),
            "revisions.commit" => self.revisions_commit(p, ctx),
            "revisions.rollback" => self.revisions_rollback(p, ctx),
            "edit.text" => self.edit_text(p, ctx),
            "edit.text_runs" => self.edit_text_runs(p),
            "edit.style" => self.edit_style(p, ctx),
            "edit.transform3d" => self.edit_transform3d(p, ctx),
            "files.list" => self.files_list(p),
            "files.read" => self.files_read(p),
            "files.write" => self.files_write(p, ctx),
            _ => return None,
        })
    }

    fn revisions_log(&self, p: &Value) -> Res<Value> {
        let dir = self.pdir(p)?;
        let mut a = vec!["log".to_string()];
        if let Some(t) = p_opt(p, "take") {
            a.push(format!("--take={t}"));
        }
        a.push("--".into());
        a.push(dir.display().to_string());
        let r = self.cli(a, Run::secs(60))?;
        Ok(proto::revisions_from_core_log(r.get("revisions").unwrap_or(&json!([])), r.get("head").and_then(Value::as_str)))
    }

    /// the log entry a write recorded, or `E_INTERNAL` when it is missing
    pub(super) fn log_entry(&self, project_id: &str, id: Option<&str>, what: &str) -> Res<Value> {
        let missing = || RpcError::new("E_INTERNAL", format!("{what} missing from log"));
        let id = id.ok_or_else(missing)?;
        let (entry, head) = self.o.core.revision_entry(&self.dir(project_id)?, id)?;
        let entry = entry.ok_or_else(missing)?;
        proto::revisions_from_core_log(&json!([entry]), head.as_deref()).as_array().and_then(|l| l.first()).cloned().ok_or_else(missing)
    }

    fn revisions_diff(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let dir = self.pdir(p)?;
        self.refuse_multi(&dir, "revisions.diff")?;
        let (from, to) = (p_str(p, "from")?, p_str(p, "to")?);
        check_rev(&from)?;
        check_rev(&to)?;
        let d = self.cli(vec!["diff".into(), dir.display().to_string(), from, to.clone()], Run::secs(120))?;
        let to_tree = self.revision_tree(&dir, Some(&to), &ctx.cancel)?;
        let proj = dir.display().to_string();
        let snap = proto::snapshot_from_manifest(
            &self.manifest(&to_tree)?,
            &SnapshotOptions { project_id: &proj, revision_id: Some(&to), dirty: None, seq: 0, asset_url: None },
        )?;
        // which scenes read which files, so a changed file maps onto scenes; without it the file -> scene mapping alone is used
        let reads: Option<Vec<(String, Vec<String>)>> =
            self.cli(vec!["check".into(), to_tree.display().to_string()], Run::secs(120)).ok().and_then(|c| {
                let deps = c.pointer("/reports/0/deps")?.as_array()?.clone();
                Some(
                    deps.iter()
                        .filter_map(|x| {
                            Some((
                                x.get("scene")?.as_str()?.to_string(),
                                x.get("reads")?.as_array()?.iter().filter_map(|s| s.as_str().map(str::to_string)).collect(),
                            ))
                        })
                        .collect(),
                )
            });
        Ok(proto::change_set_from_core_diff(&d, &snap, reads.as_deref()))
    }

    fn revisions_commit(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let dir = self.pdir(p)?;
        let msg = p_str(p, "message")?;
        let r = self.write_with_tree(&dir, ctx, || {
            self.cli(vec!["commit".into(), dir.display().to_string(), format!("--message={msg}")], Run::secs(300))
        })?;
        let mut info = self.log_entry(&p_str(p, "project_id")?, r.get("revision").and_then(Value::as_str), "committed revision")?;
        if r.get("created") == Some(&Value::Bool(true)) {
            self.emit(json!({"type": "revision.created", "project_id": dir.display().to_string(), "revision": info}));
        }
        if let Some(o) = info.as_object_mut() {
            o.insert("tree".into(), r.get("tree").cloned().unwrap_or(Value::Null));
        }
        Ok(info)
    }

    fn revisions_rollback(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let dir = self.pdir(p)?;
        let rev = p_str(p, "revision_id")?;
        check_rev(&rev)?;
        let r =
            self.write_with_tree(&dir, ctx, || self.cli(vec!["rollback".into(), dir.display().to_string(), rev.clone()], Run::secs(300)))?;
        // a rollback records a new revision; older Cores moved HEAD back to the restored revision itself
        let head = r.get("head").and_then(Value::as_str).or_else(|| r.get("restored").and_then(Value::as_str));
        let mut info = self.log_entry(&p_str(p, "project_id")?, head, "rolled-back revision")?;
        self.emit(json!({"type": "revision.head_moved", "project_id": dir.display().to_string(), "revision_id": info.get("id")}));
        if let Some(o) = info.as_object_mut() {
            o.insert("tree".into(), r.get("tree").cloned().unwrap_or(Value::Null));
        }
        Ok(info)
    }

    /// files, element and scenes of a Core edit, plus the post-write tree
    fn edit_result(&self, dir: &Path, element_id: &str, r: &Value) -> Res<Value> {
        let edited = r.get("edited").cloned().unwrap_or(Value::Null);
        let file = edited.get("file").and_then(Value::as_str).map(|f| rel_to(dir, f));
        let mut scenes: Vec<Value> = edited
            .get("scenes")
            .and_then(Value::as_array)
            .map_or_default(|a| a.iter().map(|s| Value::String(s.as_str().unwrap_or_default().to_string())).collect());
        if scenes.is_empty() {
            let m = self.manifest(dir)?;
            let id = m
                .get("scenes")
                .and_then(Value::as_array)
                .and_then(|s| s.iter().find(|x| x.get("src").and_then(Value::as_str) == file.as_deref()))
                .and_then(|s| s.get("id"))
                .cloned();
            scenes.extend(id);
        }
        Ok(
            json!({"files": file.into_iter().collect::<Vec<_>>(), "element_id": element_id, "affected_scenes": scenes, "tree": r.get("tree")}),
        )
    }

    /// one `mosio edit` under the write lock; the result is the edit document of the element
    fn element_edit(&self, p: &Value, ctx: &HandlerCtx, args: Vec<String>, element: &str) -> Res<Value> {
        let dir = self.pdir(p)?;
        let r = self.write_with_tree(&dir, ctx, || self.cli(args, Run::secs(120)))?;
        self.edit_result(&dir, element, &r)
    }

    fn edit_text(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let dir = self.pdir(p)?.display().to_string();
        let el = p_str(p, "element_id")?;
        let (text, runs) = (p.get("text").and_then(Value::as_str), p.get("runs"));
        if text.is_some() == runs.is_some_and(|r| !r.is_null()) {
            return Err(RpcError::new("E_EDIT_TEXT", "give either text or runs"));
        }
        // `--` ends option parsing: element ids and texts such as "-50% DISKON" are positionals
        let args = match (text, runs) {
            (Some(t), _) => vec!["edit".into(), dir, "text".into(), "--".into(), el.clone(), t.to_string()],
            (None, Some(r)) => vec!["edit".into(), dir, "text".into(), format!("--runs={r}"), "--".into(), el.clone()],
            _ => return Err(bad("give either text or runs")),
        };
        self.element_edit(p, ctx, args, &el)
    }

    fn edit_text_runs(&self, p: &Value) -> Res<Value> {
        let dir = self.pdir(p)?;
        let mut r = self.cli(vec!["text-runs".into(), dir.display().to_string(), "--".into(), p_str(p, "element_id")?], Run::secs(60))?;
        if let Some(o) = r.as_object_mut() {
            o.remove("ok");
        }
        Ok(r)
    }

    fn edit_style(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let dir = self.pdir(p)?.display().to_string();
        let el = p_str(p, "element_id")?;
        let args = vec!["edit".into(), dir, "style".into(), "--".into(), el.clone(), p_str(p, "prop")?, p_str(p, "value")?];
        self.element_edit(p, ctx, args, &el)
    }

    fn edit_transform3d(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let dir = self.pdir(p)?.display().to_string();
        let obj = p_str(p, "object_id")?;
        let v = match p.get("value").and_then(Value::as_array) {
            Some(a) => a.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(","),
            None => "reset".into(),
        };
        let args = vec!["edit".into(), dir, "transform3d".into(), "--".into(), p_str(p, "scene_id")?, obj.clone(), p_str(p, "prop")?, v];
        self.element_edit(p, ctx, args, &obj)
    }

    fn files_list(&self, p: &Value) -> Res<Value> {
        let dir = self.pdir(p)?;
        let m = self.manifest(&dir)?;
        // project-wide: every scene document of the manifest, including pool scenes of a multi-video project
        let raw: Value = std::fs::read(dir.join("mosio.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
        let strs = |v: Option<&Value>, key: Option<&str>| -> Vec<String> {
            v.and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|x| {
                    match key {
                        Some(k) => x.get(k)?.as_str(),
                        None => x.as_str(),
                    }
                    .map(str::to_string)
                })
                .collect()
        };
        let scenes = strs(raw.get("scenes").or_else(|| m.get("scenes")), Some("src"));
        let files = list_editable(&dir, &scenes, &strs(m.get("shared"), None))?;
        Ok(json!({"files": files, "tree": self.tree_token(&dir)?}))
    }

    fn files_read(&self, p: &Value) -> Res<Value> {
        let dir = self.pdir(p)?;
        let path = p_str(p, "path")?;
        let (content, size) = read_editable(&dir, &path)?;
        Ok(json!({"path": path, "content": content, "size": size, "tree": self.tree_token(&dir)?}))
    }

    fn files_write(&self, p: &Value, ctx: &HandlerCtx) -> Res<Value> {
        let dir = self.pdir(p)?;
        let (path, content) = (p_str(p, "path")?, p_str(p, "content")?);
        // fail closed: a whole-file overwrite without a base would be a lost update waiting to happen
        if ctx.base_tree.is_none() {
            let mut e = bad("files.write needs base_tree: read the file, then write with the tree token of that read");
            e.fix = Some("send the tree token returned by files.read as base_tree".into());
            return Err(e);
        }
        let message = p_opt(p, "message").map_or_else(|| format!("Edit {path}"), str::to_string);
        // the Core verifies its own token under its project lock; ours was verified just before by `mutation`
        let r = self.write_with_tree(&dir, ctx, || {
            let core_tree = self.core_tree(&dir)?;
            self.verify_base(&dir, ctx)?;
            let a = vec![
                "edit".into(),
                dir.display().to_string(),
                format!("--base-tree={core_tree}"),
                "--author=human:studio".into(),
                "write-file".into(),
                format!("--message={message}"),
                "--".into(),
                path.clone(),
            ];
            self.cli(a, Run { secs: 300, input: Some(content), ..Run::default() }).map_err(|e| scrub(e, &dir))
        })?;
        let mut info = self.log_entry(&p_str(p, "project_id")?, r.get("revision").and_then(Value::as_str), "committed revision")?;
        if r.get("created") == Some(&Value::Bool(true)) {
            self.emit(json!({"type": "revision.created", "project_id": dir.display().to_string(), "revision": info}));
        }
        let tree = r.get("tree").cloned().unwrap_or(Value::Null);
        if let Some(o) = info.as_object_mut() {
            o.insert("tree".into(), tree.clone());
        }
        Ok(json!({"path": path, "changed": r.get("changed") == Some(&Value::Bool(true)), "revision": info, "tree": tree}))
    }
}

fn rel_to(dir: &Path, file: &str) -> String {
    let abs = if Path::new(file).is_absolute() { Path::new(file).to_path_buf() } else { dir.join(file) };
    abs.strip_prefix(dir).map_or_else(|_| file.to_string(), |r| r.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_files_are_reported_relative_to_the_project() {
        assert_eq!(rel_to(Path::new("/p"), "/p/scenes/a.html"), "scenes/a.html");
        assert_eq!(rel_to(Path::new("/p"), "scenes/a.html"), "scenes/a.html");
    }
}
