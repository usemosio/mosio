//! Direct MCP server (`mosio-agent mcp-direct`, started by `mosio mcp`): Mosio tools for an agent CLI (Claude Code,
//! Codex, Cursor, …) that works straight in a project directory on behalf of the user who started it.
//!
//! Differences from the Agent Host's tools ([`crate::tools`]), which serve Studio's embedded agent:
//! - there is no session workspace and no proposal: the person running the agent is the approver, so writes are
//!   direct revisions;
//! - every write is still one Core revision transaction: project lock, base-tree check, a snapshot of any
//!   uncommitted human work first, the write, then a commit bound to the tree that was written
//!   ([`crate::proposals::commit`], the same code `apply` uses);
//! - file access uses the same directory-fd rules as the Host's file tools ([`crate::authoring`], [`crate::fsat`],
//!   [`crate::snapshot::confine_rel`]): confined to the project, no symlinks or hard links, never `.mosio/`, `out/`
//!   or agent configuration.
//!
//! The transport is MCP over stdio (newline-delimited JSON-RPC 2.0), served by `rmcp` with one project and one Core
//! binary per process. The tool definitions live in the `mosio-tools` crate (shared with the cloud server); results use
//! the same shapes as [`crate::mcp::tool_result`] (JSON text, `structuredContent`, image content).
//!
//! Against the earlier hand-written loop the SDK differs only at the edges: a line that is not JSON is skipped, not
//! answered with -32700; an unknown method's -32601 message is the bare method name; after stdin closes, requests
//! still running get 5 s (was 30 s) to answer; `resultType` is sent only to clients of the 2026-07-28 revision.

use crate::authoring;
use crate::core::{self, Cancel, Core, ProjectLock, RevisionMode};
use crate::error::{
    AResult, AgentError, E_CANCELLED, E_INVALID_ARGUMENT, E_NOT_A_PROJECT, E_NOT_FOUND, E_REVISION_CONFLICT, E_UNSUPPORTED,
};
use crate::fsat;
use crate::mcp;
use crate::permission::valid_ident;
use crate::presence::Presence;
use crate::proposals;
use crate::tools::{self, Image, Jobs, MAX_IMAGE, Reply, schema};
use mosio_tools::ToolSpec;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const SESSION: &str = "direct";
const CORE_T: Duration = Duration::from_secs(300);
const LOCK_WAIT: Duration = Duration::from_secs(60);
/// Most individual stills returned as image content next to the contact sheet.
const MAX_STILL_IMAGES: usize = 6;

pub const INSTRUCTIONS: &str = "Mosio: deterministic video engine. You are working directly in the user's project directory; \
every write you make is recorded as a revision (history, diff and rollback are tools). Workflow: get_project, then \
create_project for a new video, write or edit scene files, check, inspect and stills to LOOK at \
the result (stills returns images), fix what inspect reports, then render. Read the mosio-engine skill if you have it.";

/// The registry pin in the kit's toolchain lock: item count and categories, quoted in the tool descriptions.
fn registry_facts() -> (String, String) {
    let lock: Value = serde_json::from_str(include_str!("../../../toolchain.lock.json")).unwrap_or(Value::Null);
    let r = &lock["registry"];
    let mut cats: Vec<(String, u64)> =
        r["categories"].as_object().map(|m| m.iter().map(|(k, v)| (k.clone(), v.as_u64().unwrap_or(0))).collect()).unwrap_or_default();
    cats.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let list = cats.iter().map(|(k, n)| format!("{k} ({n})")).collect::<Vec<_>>().join(", ");
    (r["items"].as_u64().unwrap_or(0).to_string(), list)
}

/// The tools of `mosio mcp` (definitions live in `mosio-tools`, shared with the cloud server).
pub fn registry() -> Vec<ToolSpec> {
    let (registry_items, registry_categories) = registry_facts();
    let create_project_schema = tools::find("create_project").map(|t| t.input_schema).unwrap_or_else(|| schema(json!({}), &[]));
    let extra = crate::notes_tools::defs()
        .into_iter()
        .map(|t| ToolSpec {
            name: t.name,
            title: t.title,
            description: t.description.into(),
            read_only: t.class == crate::permission::Class::Read,
            input_schema: t.input_schema,
        })
        .collect();
    mosio_tools::direct::direct_tools(&mosio_tools::direct::DirectContext {
        registry_items,
        registry_categories,
        create_project_schema,
        extra,
    })
}

pub fn tools_json() -> Vec<Value> {
    mosio_tools::wire_list(&registry())
}

pub struct Direct {
    project: PathBuf,
    /// Why this directory is not usable as a project (see [`check_root`]): the server then answers only `get_project`,
    /// with this reason, and touches nothing on disk.
    refused: Option<String>,
    core: Core,
    jobs: Jobs,
    /// Core and Chromium processes running at once (check, inspect, stills, plan, render, ...).
    core_slots: Arc<tokio::sync::Semaphore>,
    /// Kit scripts (node) running at once.
    node_slots: Arc<tokio::sync::Semaphore>,
}

/// Most Core processes this server runs at once.
const MAX_CORE_CALLS: usize = 2;
const NODE_TIMEOUT: Duration = Duration::from_secs(120);
const NODE_MAX_OUT: u64 = 4 * 1024 * 1024;

/// Refuse a project root that is not a deliberate one: `/`, the home directory (or a parent of it), a directory that
/// is neither a Mosio project (`mosio.json`) nor empty, and an empty directory unless the operator confirmed with
/// `--allow-new`. A tool call must never snapshot or rewrite a directory the user did not mean as a project.
#[expect(clippy::disallowed_methods, reason = "the project root is the directory the operator named on the command line")]
pub fn check_root(project: &Path, home: Option<&Path>, allow_new: bool) -> anyhow::Result<()> {
    anyhow::ensure!(
        project.parent().is_some(),
        "E_MCP_ROOT: refusing {} as a project: pass --project DIR with a Mosio project",
        project.display()
    );
    if let Some(h) = home {
        anyhow::ensure!(
            !h.starts_with(project),
            "E_MCP_ROOT: refusing {} as a project: it is your home directory (or contains it); start the agent in a project directory or pass --project DIR",
            project.display()
        );
    }
    if project.join("mosio.json").is_file() {
        return Ok(());
    }
    let others = std::fs::read_dir(project)?.filter_map(Result::ok).filter(|e| e.file_name() != ".mosio").count();
    anyhow::ensure!(
        others == 0,
        "E_NOT_A_PROJECT: {} is not a Mosio project (no mosio.json) and is not empty; start the agent in a project directory or pass --project DIR",
        project.display()
    );
    anyhow::ensure!(
        allow_new,
        "E_NOT_A_PROJECT: {} is empty and not a project yet; pass --allow-new to let the agent create one here",
        project.display()
    );
    Ok(())
}

/// Refuse to run a kit script or a Core output step over a project whose top-level entries are links: those tools
/// write by path, not by directory descriptor.
#[expect(clippy::disallowed_methods, reason = "lstat of the operator's project root entries, to refuse links")]
fn ensure_no_links(project: &Path, names: &[&str]) -> AResult<()> {
    #[cfg(unix)]
    let several_links = |m: &std::fs::Metadata, _: &Path| std::os::unix::fs::MetadataExt::nlink(m) > 1;
    // Windows: symlink_metadata reports junctions and symlinks as links; the link count needs an open handle
    #[cfg(windows)]
    let several_links =
        |_: &std::fs::Metadata, p: &Path| mosio_winfs::open_nofollow(p).and_then(|f| mosio_winfs::link_count(&f)).is_ok_and(|n| n > 1);
    for n in names {
        let p = project.join(n);
        if let Ok(m) = std::fs::symlink_metadata(&p)
            && (m.file_type().is_symlink() || (m.is_file() && several_links(&m, &p)))
        {
            return Err(AgentError::new(crate::error::E_PATH_DENIED, format!("{n} is a link; refusing to write through it"))
                .fix("replace the link with a real file or directory"));
        }
    }
    Ok(())
}

/// Fold an audiowaveform v2 document (interleaved L-min, L-max, R-min, R-max per bucket) into at most `buckets`
/// `[min, max]` pairs over both channels, in -1..1.
fn summarize_peaks(w: &Value, buckets: usize) -> Value {
    let data: Vec<i64> = w["data"].as_array().map(|d| d.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
    let n = data.len() / 4;
    let spp = w["samples_per_pixel"].as_u64().unwrap_or(1).max(1) as f64;
    let rate = w["sample_rate"].as_u64().unwrap_or(48_000).max(1) as f64;
    let group = n.div_ceil(buckets.max(1)).max(1);
    let q = |x: i64| (x as f64 / 32767.0 * 1000.0).round() / 1000.0;
    let peaks: Vec<Value> = data
        .chunks(4 * group)
        .map(|c| {
            let lo = c.chunks(4).flat_map(|b| [b[0], b[2]]).min().unwrap_or(0);
            let hi = c.chunks(4).flat_map(|b| [b[1], b[3]]).max().unwrap_or(0);
            json!([q(lo), q(hi)])
        })
        .collect();
    json!({ "ok": true, "peaks": peaks, "buckets": peaks.len(), "bucket_s": spp * group as f64 / rate,
        "duration_s": w["duration_us"].as_f64().map_or(0.0, |u| u / 1e6), "next": "media_silences for exact pauses" })
}

fn bad(m: impl Into<String>) -> AgentError {
    AgentError::new(E_INVALID_ARGUMENT, m)
}

fn out(v: Value) -> AResult<Reply> {
    Ok(Reply { result: v, images: vec![] })
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::to_string)
}

/// A registry item id as `registry_search` prints it: a bare name (`blueprint`, a scene id of the older pack) or
/// `@namespace/name`. Never an option, never a path step.
fn registry_id_ok(id: &str) -> bool {
    let rest = id.strip_prefix('@').unwrap_or(id);
    id.len() <= 140 && !rest.starts_with('-') && !rest.starts_with('/') && valid_ident(rest, 140)
}

fn wait_arg(a: &Value, default: u64) -> Duration {
    Duration::from_secs(a.get("wait_s").and_then(Value::as_u64).unwrap_or(default).min(600))
}

fn clean_msg(a: &Value, default: String) -> AResult<String> {
    let m = s(a, "message").unwrap_or(default);
    if m.len() > 200 || m.trim().is_empty() || m.contains('\n') {
        return Err(bad("message must be 1..200 characters on one line"));
    }
    Ok(m)
}

impl Direct {
    #[expect(clippy::disallowed_methods, reason = "the project directory is the one the operator named on the command line")]
    pub fn new(project: &Path, core: Core, allow_new: bool) -> anyhow::Result<Direct> {
        let project = std::fs::canonicalize(project).map_err(|e| anyhow::anyhow!("project directory {}: {e}", project.display()))?;
        anyhow::ensure!(project.is_dir(), "{} is not a directory", project.display());
        let home = std::env::var_os("HOME").map(PathBuf::from).or_else(std::env::home_dir).and_then(|h| std::fs::canonicalize(h).ok());
        // not a project: start anyway, so a client configured for every directory connects, and say why on get_project
        let refused = check_root(&project, home.as_deref(), allow_new).err().map(|e| {
            let why = e.to_string().replace(&format!(" {} ", project.display()), " the directory the agent started in ");
            eprintln!("mosio mcp: {why}; serving get_project only");
            why
        });
        Ok(Direct {
            project,
            refused,
            core,
            jobs: Jobs::default(),
            core_slots: Arc::new(tokio::sync::Semaphore::new(MAX_CORE_CALLS)),
            node_slots: Arc::new(tokio::sync::Semaphore::new(1)),
        })
    }

    /// A media file the agent named: project-relative, never a link, outside `.mosio`, `out` and agent configuration.
    /// Returns the absolute path for the Core.
    fn media_file(&self, a: &Value) -> AResult<String> {
        let rel = authoring::rel_arg(&self.project, a)?;
        if fsat::Root::open_agent(&self.project)?.file_len(&rel).is_none() {
            return Err(AgentError::new(E_NOT_FOUND, format!("no media file {rel}"))
                .fix("list_files shows what exists; footage usually lives in assets/"));
        }
        Ok(core::s(self.project.join(rel)))
    }

    fn rel(&self, v: Value) -> Value {
        tools::relativize(v, &[self.project.as_path()])
    }

    async fn core_run(&self, args: Vec<String>, t: Duration, cancel: &Cancel) -> AResult<Value> {
        let _slot = self.core_slots.acquire().await.map_err(|_| bad("the server is shutting down"))?;
        self.core.run(&args, t, cancel).await.map(|v| self.rel(v)).map_err(|e| tools::relativize_err(e, &[self.project.as_path()]))
    }

    /// `(tree token, uncommitted work)` as the Core sees it.
    async fn state(&self) -> AResult<(String, bool)> {
        if self.core.revision_mode(&self.project).await == RevisionMode::Handoff {
            let v = self.core.run(&["status".into(), core::s(&self.project)], Duration::from_secs(60), &Cancel::default()).await?;
            if let Some(t) = v.get("tree").and_then(Value::as_str) {
                let dirty = v.get("head_tree").and_then(Value::as_str) != Some(t);
                return Ok((t.to_string(), dirty));
            }
        }
        let t = self.core.tree_token(&self.project).await?;
        let dirty = core::head_tree(&self.project).as_deref() != Some(t.as_str());
        Ok((t, dirty))
    }

    /// One write transaction: lock, base-tree check, snapshot of uncommitted work, `work`, commit of exactly what was
    /// written. `work` runs under the lock and must only change files below the project.
    async fn txn<T>(
        &self,
        message: &str,
        intent: &proposals::Intent,
        base: Option<&str>,
        work: impl FnOnce() -> AResult<T>,
    ) -> AResult<(T, String, String)> {
        let lock = ProjectLock::acquire(&self.project, LOCK_WAIT).await?;
        let mode = proposals::supported_mode(&self.core, &self.project).await?;
        let (t0, dirty) = self.state().await?;
        if let Some(b) = base
            && b != t0
        {
            return Err(AgentError::new(E_REVISION_CONFLICT, "the project changed since the tree you based this on")
                .fix("call get_project (or read the files again), then redo the change")
                .details(json!({ "tree": t0 })));
        }
        if dirty {
            // bound what a snapshot of uncommitted work may take in
            authoring::check_quota(&self.project, &authoring::Baseline::new(), &[])?;
            proposals::commit(&self.core, &self.project, "before agent edit (uncommitted changes)", &t0, &lock, mode).await?;
        }
        let r = work()?;
        let after = self.core.tree_token(&self.project).await?;
        let (rev, tree) = proposals::commit_with_intent(&self.core, &self.project, message, &after, &lock, mode, intent).await?;
        Ok((r, rev, tree))
    }

    /// Commit whatever is in the project now (after files were created by create_project).
    async fn commit_now(&self, message: &str) -> AResult<(String, String)> {
        let lock = ProjectLock::acquire(&self.project, LOCK_WAIT).await?;
        let mode = proposals::supported_mode(&self.core, &self.project).await?;
        let t = self.core.tree_token(&self.project).await?;
        proposals::commit(&self.core, &self.project, message, &t, &lock, mode).await
    }

    /// Whether this directory is a usable project (false: only `get_project` answers, with the reason).
    pub fn usable(&self) -> bool {
        self.refused.is_none()
    }

    pub async fn call(&self, name: &str, a: &Value, cancel: &Cancel) -> AResult<Reply> {
        if let Some(why) = &self.refused {
            let next = "start the agent CLI in a Mosio project directory (one with mosio.json) or an empty one, or pass `mosio mcp --project DIR`; \
                        `mosio init DIR` makes a project";
            return if name == "get_project" {
                out(json!({ "has_project": false, "usable": false, "reason": why, "next": next }))
            } else {
                Err(AgentError::new(E_NOT_A_PROJECT, format!("{name} needs a Mosio project: {why}")).fix(next))
            };
        }
        let p = &self.project;
        let d = core::s(p);
        match name {
            "get_project" => {
                let m = match tools::manifest(p, true) {
                    Ok(m) => m,
                    Err(e) if e.code == E_NOT_FOUND => {
                        return out(json!({ "has_project": false, "next": "create_project starts one in this directory" }));
                    }
                    Err(e) => return Err(e),
                };
                let (tree, dirty) = self.state().await?;
                out(json!({ "has_project": true, "manifest": m, "head_revision": core::head(p), "tree": tree, "uncommitted_changes": dirty,
                    "timeline": tools::timeline(&m), "next": "read the scene files, then check" }))
            }
            "create_project" => {
                if a.get("brief").is_none() {
                    return Err(bad("brief is required (what the video is for)"));
                }
                let r = authoring::create_project(p, a)?;
                let (rev, tree) = self.commit_now("create project").await?;
                let mut r = r;
                r["revision"] = json!(rev);
                r["tree"] = json!(tree);
                r["next"] = json!("write each scene with write_file / edit_file, then check, then stills");
                out(r)
            }
            "list_files" => out(authoring::list_files(p, a)?),
            "read_file" => {
                let mut r = authoring::read_file(p, false, a)?;
                r["next"] = json!("edit_file for a small change, write_file to replace it, then check");
                out(r)
            }
            "write_file" => {
                let rel = authoring::rel_arg(p, a)?;
                let content = a.get("content").and_then(Value::as_str).ok_or_else(|| bad("content is required (string)"))?;
                if content.len() > authoring::MAX_TEXT {
                    return Err(bad(format!("content is larger than {} MiB", authoring::MAX_TEXT >> 20)));
                }
                let message = clean_msg(a, format!("agent: write {rel}"))?;
                let intent = proposals::Intent::from_args(a)?;
                let existed = fsat::Root::open_agent(p)?.file_len(&rel).is_some();
                let ((), rev, tree) = self
                    .txn(&message, &intent, a.get("base_tree").and_then(Value::as_str), || {
                        authoring::exclusive(p, || crate::snapshot::write_into(p, &rel, content.as_bytes()))
                    })
                    .await?;
                out(json!({ "path": rel, "bytes": content.len(), "created": !existed, "revision": rev, "tree": tree, "next": "check" }))
            }
            "edit_file" => {
                let rel = authoring::rel_arg(p, a)?;
                let edits = a
                    .get("edits")
                    .and_then(Value::as_array)
                    .filter(|e| !e.is_empty() && e.len() <= 50)
                    .ok_or_else(|| bad("edits must be 1..50 items"))?
                    .clone();
                let message = clean_msg(a, format!("agent: edit {rel}"))?;
                let intent = proposals::Intent::from_args(a)?;
                let (len, rev, tree) = self
                    .txn(&message, &intent, a.get("base_tree").and_then(Value::as_str), || {
                        authoring::exclusive(p, || {
                            let text = authoring::edited_text(p, &rel, &edits)?;
                            crate::snapshot::write_into(p, &rel, text.as_bytes())?;
                            Ok(text.len())
                        })
                    })
                    .await?;
                out(
                    json!({ "path": rel, "bytes": len, "edits_applied": edits.len(), "revision": rev, "tree": tree, "next": "check, then stills" }),
                )
            }
            "ids" => self.core_run(vec!["ids".into(), d], CORE_T, cancel).await.and_then(out),
            "studio_focus" => {
                let mut args = vec!["focus".into(), d, "--json".into()];
                match a.get("stale_after_s") {
                    None | Some(Value::Null) => {}
                    Some(v) => {
                        let n = v.as_u64().filter(|n| (1..=86_400).contains(n));
                        let Some(n) = n else {
                            return Err(bad(format!(
                                "stale_after_s must be a whole number of seconds from 1 to 86400 (got {})",
                                v.to_string().chars().take(40).collect::<String>()
                            )));
                        };
                        args.extend(["--stale-after".into(), n.to_string()]);
                    }
                }
                self.core_run(args, Duration::from_secs(30), cancel).await.and_then(out)
            }
            "check" => {
                let mut v = self.core_run(vec!["check".into(), d], CORE_T, cancel).await?;
                let ok = v.get("ok") == Some(&Value::Bool(true));
                v["next"] = json!(if ok {
                    "inspect for visual problems, or stills to look at frames"
                } else {
                    "fix the errors (edit_file), then check again"
                });
                out(v)
            }
            "inspect" => {
                ensure_no_links(p, &["out"])?;
                let mut args = vec!["inspect".into(), d, "-o".into(), core::s(p.join("out/inspect"))];
                if let Some(sc) = tools::scene_arg(a)? {
                    args.extend(["--scene".into(), sc]);
                }
                if a.get("motion").and_then(Value::as_bool) == Some(true) {
                    args.push("--motion".into());
                }
                if a.get("crops").and_then(Value::as_bool) != Some(true) {
                    args.push("--no-crops".into());
                }
                let mut v = self.core_run(args, Duration::from_secs(900), cancel).await?;
                let images = if a.get("include_images").and_then(Value::as_bool) == Some(true) { self.images(&v, false) } else { vec![] };
                v["next"] =
                    json!("apply each finding's `fix` with edit_file (at = file:line), then inspect again; stills shows the frames");
                Ok(Reply { result: v, images })
            }
            "stills" => {
                ensure_no_links(p, &["out"])?;
                let at = s(a, "at").unwrap_or_else(|| "scene.start,scene.end".into());
                if at.is_empty() || !at.chars().all(|c| c.is_ascii_alphanumeric() || ".,_-".contains(c)) || at.starts_with('-') {
                    return Err(bad("at must be a comma list of anchors such as scene.start,1.5s,scene.end"));
                }
                let mut args = vec!["stills".into(), d, "--at".into(), at, "-o".into(), core::s(p.join("out/stills"))];
                if let Some(sc) = tools::scene_arg(a)? {
                    args.extend(["--scene".into(), sc]);
                }
                let mut v = self.core_run(args, Duration::from_secs(900), cancel).await?;
                let images = self.images(&v, a.get("images").and_then(Value::as_str) == Some("all"));
                v["next"] = json!("if something looks wrong run inspect for numbers and fixes; otherwise render");
                Ok(Reply { result: v, images })
            }
            "media_probe" => {
                let f = self.media_file(a)?;
                self.core_run(vec!["media".into(), "probe".into(), f], Duration::from_secs(120), cancel).await.and_then(out)
            }
            "media_silences" => {
                let f = self.media_file(a)?;
                let mut args = vec!["media".to_string(), "silences".into(), f];
                if let Some(v) = a.get("threshold_db").filter(|v| !v.is_null()) {
                    let x = v
                        .as_f64()
                        .filter(|x| (-90.0..=-1.0).contains(x))
                        .ok_or_else(|| bad("threshold_db must be a number from -90 to -1"))?;
                    args.push(format!("--threshold-db={x}"));
                }
                for (k, flag, max) in [("min_ms", "--min-ms", 600_000u64), ("pad_ms", "--pad-ms", 299_999)] {
                    if let Some(v) = a.get(k).filter(|v| !v.is_null()) {
                        let x = v
                            .as_u64()
                            .filter(|x| *x <= max)
                            .ok_or_else(|| bad(format!("{k} must be a whole number of milliseconds up to {max}")))?;
                        args.extend([flag.to_string(), x.to_string()]);
                    }
                }
                let mut v = self.core_run(args, Duration::from_secs(600), cancel).await?;
                v["next"] = json!("cut at the span times (edit_file), then media_stills at the cut points to check the join");
                out(v)
            }
            "media_waveform" => {
                let f = self.media_file(a)?;
                let buckets = match a.get("buckets").filter(|v| !v.is_null()) {
                    None => 200,
                    Some(v) => {
                        v.as_u64().filter(|n| (1..=1000).contains(n)).ok_or_else(|| bad("buckets must be a whole number from 1 to 1000"))?
                            as usize
                    }
                };
                let info = self.core_run(vec!["media".into(), "probe".into(), f.clone()], Duration::from_secs(120), cancel).await?;
                let dur_s = info["media"]["duration_us"].as_f64().map_or(0.0, |u| u / 1e6);
                // about `buckets` peaks to begin with; summarize_peaks folds the rest
                let spp = ((dur_s * 48_000.0 / buckets as f64).ceil() as u64).clamp(1, 48_000 * 600);
                let w = self
                    .core_run(
                        vec!["media".into(), "waveform".into(), f, "--samples-per-pixel".into(), spp.to_string()],
                        Duration::from_secs(600),
                        cancel,
                    )
                    .await?;
                out(summarize_peaks(&w, buckets))
            }
            "media_stills" => {
                ensure_no_links(p, &["out"])?;
                let f = self.media_file(a)?;
                let times: Vec<f64> = a
                    .get("times_s")
                    .and_then(Value::as_array)
                    .filter(|t| (1..=8).contains(&t.len()))
                    .and_then(|t| t.iter().map(|x| x.as_f64().filter(|x| (0.0..=86_400.0).contains(x))).collect())
                    .ok_or_else(|| bad("times_s must be 1..8 numbers of seconds between 0 and 86400"))?;
                let width = match a.get("width").filter(|v| !v.is_null()) {
                    None => 640,
                    Some(v) => v.as_u64().filter(|n| (64..=1920).contains(n)).ok_or_else(|| bad("width must be 64..1920"))?,
                };
                let stem: String = std::path::Path::new(&f)
                    .file_stem()
                    .map(|x| x.to_string_lossy().chars().filter(char::is_ascii_alphanumeric).take(24).collect())
                    .unwrap_or_default();
                let mut stills = Vec::new();
                for t in times {
                    let ms = (t * 1000.0).round() as u64;
                    let rel = format!("out/stills/media-{stem}-{ms}.png");
                    let args = vec![
                        "media".into(),
                        "still".into(),
                        f.clone(),
                        format!("--time={}", format_args!("{}.{:03}", ms / 1000, ms % 1000)),
                        "--width".into(),
                        width.to_string(),
                        "-o".into(),
                        core::s(p.join(&rel)),
                    ];
                    let mut v = self.core_run(args, Duration::from_secs(300), cancel).await?;
                    v["time_s"] = json!(ms as f64 / 1000.0);
                    stills.push(v);
                }
                let v = json!({ "ok": true, "stills": stills, "next": "cut or trim with the times you saw (edit_file), then media_stills again to check" });
                let images = if a.get("images").and_then(Value::as_bool) == Some(false) { vec![] } else { self.images(&v, true) };
                Ok(Reply { result: v, images })
            }
            "plan" => self.core_run(vec!["plan".into(), d], CORE_T, cancel).await.and_then(out),
            "render" => self.render(a).await,
            "job" => {
                let id = tools::arg_str(a, "job_id")?;
                if a.get("cancel").and_then(Value::as_bool) == Some(true) {
                    self.jobs.cancel_wait(id, SESSION, Duration::from_secs(10)).await?;
                }
                out(self.wait_job(id, wait_arg(a, 0), cancel).await?)
            }
            "history" => self.core_run(vec!["log".into(), d], CORE_T, cancel).await.and_then(out),
            "diff" => {
                let mut args = vec!["diff".into(), d];
                for k in ["from", "to"] {
                    if let Some(r) = s(a, k) {
                        if !valid_ident(&r, 64) || r.starts_with('-') {
                            return Err(bad("invalid revision id"));
                        }
                        args.push(r);
                    } else if k == "from" && a.get("to").is_some() {
                        return Err(bad("to needs from"));
                    }
                }
                self.core_run(args, CORE_T, cancel).await.and_then(out)
            }
            "rollback" => {
                let rev = tools::arg_str(a, "revision")?.to_string();
                if !valid_ident(&rev, 64) || rev.starts_with('-') {
                    return Err(bad("invalid revision id"));
                }
                let lock = ProjectLock::acquire(p, LOCK_WAIT).await?;
                let mode = proposals::supported_mode(&self.core, p).await?;
                let (t0, _) = self.state().await?;
                if let Some(b) = a.get("base_tree").and_then(Value::as_str)
                    && b != t0
                {
                    return Err(AgentError::new(E_REVISION_CONFLICT, "the project changed since the tree you based this on")
                        .fix("call get_project, then redo the rollback"));
                }
                let v = proposals::rollback(&self.core, p, &rev, &t0, &lock, mode).await?;
                let mut v = self.rel(v);
                v["next"] = json!("check, then stills");
                out(v)
            }
            "primitives_list" => self.node("prim.mjs", &["list", "--json"], None).await.and_then(out),
            "primitives_install" => {
                let ids: Vec<String> = a
                    .get("ids")
                    .and_then(Value::as_array)
                    .map(|v| v.iter().filter_map(Value::as_str).map(str::to_string).collect())
                    .unwrap_or_default();
                if ids.iter().any(|i| !valid_ident(i, 64) || i.starts_with('-')) {
                    return Err(bad("invalid primitive id"));
                }
                let message = clean_msg(a, "agent: install primitives".into())?;
                let intent = proposals::Intent::from_args(a)?;
                ensure_no_links(p, &["shared", "assets", "mosio.json"])?;
                let proj = d.clone();
                let work = {
                    // the script runs synchronously under the lock held by `txn`
                    let ids = ids.clone();
                    let me = self;
                    move || {
                        me.node_blocking(
                            "prim.mjs",
                            &["install".to_string(), proj, ids.join(",")].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>(),
                            None,
                        )
                    }
                };
                let (v, rev, tree) = self.txn(&message, &intent, None, work).await?;
                let mut v = self.rel(v);
                v["revision"] = json!(rev);
                v["tree"] = json!(tree);
                v["next"] = json!("use the primitives from scene scripts (skill reference kit-primitives), then check");
                out(v)
            }
            "registry_search" => {
                let q = tools::arg_str(a, "query")?;
                let mut args = vec!["registry".to_string(), "search".into()];
                if let Some(c) = s(a, "category") {
                    if !valid_ident(&c, 40) || c.starts_with('-') {
                        return Err(bad("invalid category"));
                    }
                    args.extend(["--category".into(), c]);
                }
                for (k, flag, max) in [("type", "--type", 8), ("ratio", "--ratio", 8), ("ns", "--ns", 33)] {
                    if let Some(x) = s(a, k) {
                        if x.len() > max || x.starts_with('-') || !x.chars().all(|c| c.is_ascii_alphanumeric() || "@:-".contains(c)) {
                            return Err(bad(format!("invalid {k}")));
                        }
                        args.extend([flag.into(), x]);
                    }
                }
                for k in ["limit", "page"] {
                    if let Some(n) = a.get(k).and_then(Value::as_u64) {
                        args.extend([format!("--{k}"), n.to_string()]);
                    }
                }
                // after `--`, so a query that starts with a dash is words, not an option
                args.extend(["--".into(), q.to_string()]);
                self.core_run(args, CORE_T, cancel).await.and_then(out)
            }
            "registry_get" | "registry_show" => {
                let id = tools::arg_str(a, "id")?;
                if !registry_id_ok(id) {
                    return Err(bad("invalid registry item id"));
                }
                let mut args = vec!["registry".to_string(), name.trim_start_matches("registry_").into(), id.to_string()];
                if name == "registry_get" {
                    args.push("--json".into());
                }
                self.core_run(args, CORE_T, cancel).await.and_then(out)
            }
            "registry_add" => {
                let id = tools::arg_str(a, "id")?;
                // the ids registry_search prints (`@mosio/blueprint`), and bare names (`blueprint`: @mosio, then the older pack)
                if !registry_id_ok(id) {
                    return Err(
                        bad("invalid registry item id").fix("use an id exactly as registry_search printed it, e.g. @mosio/blueprint")
                    );
                }
                let mut args = vec!["registry".to_string(), "add".into(), id.to_string(), "--to".into(), d.clone(), "--no-commit".into()];
                if let Some(sid) = s(a, "scene_id") {
                    if !valid_ident(&sid, 64) || sid.starts_with('-') {
                        return Err(bad("invalid scene_id"));
                    }
                    args.extend(["--as".into(), sid]);
                }
                if let Some(du) = s(a, "duration") {
                    if du.is_empty() || !du.chars().all(|c| c.is_ascii_digit() || "./sf".contains(c)) {
                        return Err(bad("duration is frames (90) or seconds (3s)"));
                    }
                    args.extend(["--duration".into(), du]);
                }
                if let Some(vars) = a.get("variables").and_then(Value::as_object) {
                    if vars.len() > 64 {
                        return Err(bad("more than 64 variables"));
                    }
                    for (k, v) in vars {
                        let val = match v {
                            Value::String(x) => x.clone(),
                            Value::Number(n) => n.to_string(),
                            Value::Bool(b) => b.to_string(),
                            Value::Array(_) | Value::Object(_) => v.to_string(),
                            Value::Null => return Err(bad("variable values are not null")),
                        };
                        args.extend(["--var".into(), format!("{k}={val}")]);
                    }
                }
                if let Some(bg) = s(a, "background") {
                    if bg.starts_with('-') || bg.len() > 200 {
                        return Err(bad("invalid background"));
                    }
                    args.extend(["--background".into(), bg]);
                }
                if a.get("use_demo").and_then(Value::as_bool) == Some(false) {
                    args.push("--no-demo".into());
                }
                let message = clean_msg(a, format!("agent: registry add {id}"))?;
                let intent = proposals::Intent::from_args(a)?;
                ensure_no_links(p, &["scenes", "assets", "mosio.json"])?;
                // lock, snapshot uncommitted work, run the Core's add (files only), commit exactly what it wrote
                let lock = ProjectLock::acquire(p, LOCK_WAIT).await?;
                let mode = proposals::supported_mode(&self.core, p).await?;
                let (t0, dirty) = self.state().await?;
                if let Some(b) = a.get("base_tree").and_then(Value::as_str)
                    && b != t0
                {
                    return Err(AgentError::new(E_REVISION_CONFLICT, "the project changed since the tree you based this on")
                        .fix("call get_project, then redo the change"));
                }
                if dirty {
                    authoring::check_quota(p, &authoring::Baseline::new(), &[])?;
                    proposals::commit(&self.core, p, "before agent edit (uncommitted changes)", &t0, &lock, mode).await?;
                }
                let mut v = self.core_run(args, Duration::from_secs(120), cancel).await?;
                let after = self.core.tree_token(p).await?;
                let (rev, tree) = proposals::commit_with_intent(&self.core, p, &message, &after, &lock, mode, &intent).await?;
                v["revision"] = json!(rev);
                v["tree"] = json!(tree);
                v["next"] = json!("check, then inspect and stills; the scene fills the frame, its length is in `frames`");
                out(v)
            }
            n if crate::notes_tools::is_notes_tool(n) => {
                // the person running the agent is the approver, so note writes are direct (each one is a revision)
                let o = crate::notes_tools::call(&self.core, p, n, a, &crate::notes_tools::agent_author(SESSION), cancel).await?;
                Ok(Reply { result: o.result, images: o.images })
            }
            _ => Err(AgentError::new(E_NOT_FOUND, format!("unknown tool {name}"))),
        }
    }

    /// Image content for the contact sheet (and the first stills), read below the project without following links.
    fn images(&self, v: &Value, stills: bool) -> Vec<Image> {
        let Ok(root) = fsat::Root::open(&self.project) else { return vec![] };
        let sheet = v.get("contact_sheet").and_then(Value::as_str).into_iter();
        let each = v
            .get("stills")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|s| s.get("image").and_then(Value::as_str))
            .take(if stills { MAX_STILL_IMAGES } else { 0 });
        sheet
            .chain(each)
            .filter_map(|p| {
                let rel = p.strip_prefix(&format!("{}/", core::s(&self.project))).unwrap_or(p);
                let mime = tools::image_mime(rel)?;
                Some(Image { mime, data: root.read(rel, MAX_IMAGE).ok()? })
            })
            .collect()
    }

    async fn render(&self, a: &Value) -> AResult<Reply> {
        let preset = s(a, "preset").unwrap_or_else(|| "default".into());
        if !valid_ident(&preset, 64) || preset.starts_with('-') {
            return Err(bad("invalid preset"));
        }
        // a time range (`mosio render --start/--end`): seconds, finite and not negative
        let mut range = Vec::new();
        for (k, flag) in [("start_s", "--start"), ("end_s", "--end")] {
            if let Some(v) = a.get(k).filter(|v| !v.is_null()) {
                let x = v
                    .as_f64()
                    .filter(|x| x.is_finite() && *x >= 0.0)
                    .ok_or_else(|| bad(format!("{k} must be a number of seconds >= 0")))?;
                range.extend([flag.to_string(), x.to_string()]);
            }
        }
        let (id, cancel) = self.jobs.start(SESSION, "render")?;
        let mut args = vec!["render".into(), core::s(&self.project), "--preset".into(), preset, "-m".into(), "render via mosio mcp".into()];
        args.extend(range);
        let (core, jobs, jid, root) = (self.core.clone(), self.jobs.clone(), id.clone(), self.project.clone());
        let slots = self.core_slots.clone();
        tokio::spawn(async move {
            let _slot = slots.acquire_owned().await;
            let r = core.run(&args, Duration::from_secs(3600), &cancel).await;
            let roots = [root.as_path()];
            jobs.finish(&jid, r.map(|v| tools::relativize(v, &roots)).map_err(|e| tools::relativize_err(e, &roots)));
        });
        out(self.wait_job(&id, wait_arg(a, 45), &Cancel::default()).await?)
    }

    async fn wait_job(&self, id: &str, max: Duration, cancel: &Cancel) -> AResult<Value> {
        let t0 = std::time::Instant::now();
        let mut j = self.jobs.get(id, SESSION)?;
        while j.status == "running" && t0.elapsed() < max && !cancel.is_cancelled() {
            tokio::time::sleep(Duration::from_millis(200)).await;
            j = self.jobs.get(id, SESSION)?;
        }
        let mut v = serde_json::to_value(&j)?;
        if let Some(o) = v.as_object_mut() {
            o.remove("session_id");
            let output = j
                .result
                .as_ref()
                .and_then(|r| ["output", "out", "path", "file"].iter().find_map(|k| r.get(k).and_then(Value::as_str)))
                .map(str::to_string);
            o.insert("output".into(), json!(output));
            o.insert(
                "next".into(),
                json!(match j.status.as_str() {
                    "running" => "still rendering: call job with this job_id (wait_s up to 600) or cancel=true",
                    "completed" => "tell the user where the video is (output); stills or inspect for a last look",
                    _ => "read `error`, fix the project (check, inspect), then render again",
                }),
            );
        }
        Ok(v)
    }

    // -------------------------------------------------------------------------------- kit scripts (node)

    async fn node(&self, script: &str, args: &[&str], stdin: Option<Vec<u8>>) -> AResult<Value> {
        self.node_async(script, args.iter().map(|s| s.to_string()).collect(), stdin).await
    }

    async fn node_async(&self, script: &str, args: Vec<String>, stdin: Option<Vec<u8>>) -> AResult<Value> {
        let script = script.to_string();
        let project = self.project.clone();
        let _slot = self.node_slots.acquire().await.map_err(|_| bad("the server is shutting down"))?;
        tokio::task::spawn_blocking(move || run_node(&script, &args, stdin.as_deref(), &project))
            .await
            .map_err(|e| AgentError::new(crate::error::E_CORE, format!("node task: {e}")))?
    }

    /// Runs inside `txn` (project lock held): moves this task's work off the async worker while the script runs.
    fn node_blocking(&self, script: &str, args: &[String], stdin: Option<&[u8]>) -> AResult<Value> {
        tokio::task::block_in_place(|| run_node(script, args, stdin, &self.project))
    }
}

/// The Mosio kit (scripts, primitives, skills): `$MOSIO_KIT`, else the checkout the binary was built in
/// (found by walking up from the executable), else `<prefix>/share/mosio` of an installed binary.
#[expect(
    clippy::disallowed_methods,
    reason = "the kit location is chosen by the operator (env) or is the directory the binary was installed from"
)]
pub fn kit_root() -> AResult<PathBuf> {
    let ok = |p: &Path| p.join("scripts/prim.mjs").is_file() && p.join("primitives").is_dir();
    let mut cands: Vec<PathBuf> = Vec::new();
    cands.extend(std::env::var_os("MOSIO_KIT").map(PathBuf::from));
    if let Ok(exe) = std::env::current_exe().and_then(std::fs::canonicalize) {
        cands.extend(exe.ancestors().skip(1).map(Path::to_path_buf));
        if let Some(prefix) = exe.parent().and_then(Path::parent) {
            cands.push(prefix.join("share/mosio"));
        }
    }
    cands.into_iter().find(|c| ok(c)).ok_or_else(|| {
        AgentError::new(E_UNSUPPORTED, "the Mosio kit (scripts and primitives) was not found next to this binary")
            .fix("set MOSIO_KIT to a Mosio checkout (the directory with scripts/prim.mjs)")
    })
}

#[expect(clippy::disallowed_methods, reason = "the node binary is chosen by the operator (env), never by the project")]
fn node_bin() -> PathBuf {
    if let Some(p) = std::env::var_os("MOSIO_NODE") {
        return PathBuf::from(p);
    }
    if let Some(h) = std::env::var_os("MOSIO_HOME") {
        let p = PathBuf::from(h).join("node/bin/node");
        if p.is_file() {
            return p;
        }
    }
    PathBuf::from("node")
}

fn run_node(script: &str, args: &[String], stdin: Option<&[u8]>, project: &Path) -> AResult<Value> {
    use std::io::{Read, Write};
    let kit = kit_root()?;
    let mut cmd = std::process::Command::new(node_bin());
    cmd.arg(kit.join("scripts").join(script))
        .args(args)
        .current_dir(&kit)
        .stdin(if stdin.is_some() { std::process::Stdio::piped() } else { std::process::Stdio::null() })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let no_node = |e: std::io::Error| {
        AgentError::new(E_UNSUPPORTED, format!("cannot run node: {e}"))
            .fix("install Node 22 or newer, or set MOSIO_NODE (scripts/bootstrap-node.sh installs one)")
    };
    let mut child = cmd.spawn().map_err(no_node)?;
    if let (Some(b), Some(mut i)) = (stdin, child.stdin.take()) {
        let b = b.to_vec();
        std::thread::spawn(move || {
            let _ = i.write_all(&b);
        });
    }
    // bounded output, bounded time: a hung or noisy script is killed, never waited on forever
    let reader = |r: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(r) = r {
                let _ = r.take(NODE_MAX_OUT).read_to_end(&mut buf);
            }
            buf
        })
    };
    let (so, se) = (
        reader(child.stdout.take().map(|r| Box::new(r) as Box<dyn Read + Send>)),
        reader(child.stderr.take().map(|r| Box::new(r) as Box<dyn Read + Send>)),
    );
    let t0 = std::time::Instant::now();
    let status = loop {
        match child.try_wait().map_err(no_node)? {
            Some(st) => break st,
            None if t0.elapsed() > NODE_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(AgentError::new(crate::error::E_TIMEOUT, format!("{script} exceeded {} s", NODE_TIMEOUT.as_secs())).retryable());
            }
            None => std::thread::sleep(Duration::from_millis(25)),
        }
    };
    let o = std::process::Output { status, stdout: so.join().unwrap_or_default(), stderr: se.join().unwrap_or_default() };
    let roots = [project, kit.as_path()];
    let text = String::from_utf8_lossy(&o.stdout);
    if !o.status.success() {
        let err = String::from_utf8_lossy(&o.stderr);
        let v: Option<Value> = serde_json::from_str(err.trim()).ok();
        let m = v
            .as_ref()
            .and_then(|v| v.get("message").and_then(Value::as_str))
            .map(str::to_string)
            .unwrap_or_else(|| crate::redact::text(&err.chars().take(600).collect::<String>()));
        let code = v.as_ref().and_then(|v| v.get("error").and_then(Value::as_str)).unwrap_or("E_KIT");
        let e = AgentError::new(crate::error::E_CORE, format!("{code}: {m}"));
        return Err(tools::relativize_err(e, &roots));
    }
    let v: Value = serde_json::from_str(text.trim()).unwrap_or_else(|_| json!({ "ok": true, "output": text.trim() }));
    // lists come back as arrays; MCP structured content is an object
    let v = if v.is_array() { json!({ "items": v }) } else { v };
    Ok(tools::relativize(v, &roots))
}

// ------------------------------------------------------------------------------------------------ MCP over stdio

/// Largest `arguments` object a tool call may carry.
const MAX_ARGS: usize = 512 * 1024;

/// The MCP server handler (`rmcp`): one project, one Core binary, answers on stdio. Everything a tool does is in
/// [`Direct::call`]; this type only maps the protocol onto it.
#[derive(Clone)]
struct DirectMcp {
    direct: Arc<Direct>,
    presence: Arc<Presence>,
    tools: Arc<Vec<rmcp::model::Tool>>,
}

impl rmcp::ServerHandler for DirectMcp {
    fn get_info(&self) -> rmcp::model::ServerConfig {
        // `listChanged: false` is spelled out (as the hand-written server did); the builder would omit it
        let capabilities = serde_json::from_value(json!({ "tools": { "listChanged": false } })).unwrap_or_default();
        rmcp::model::InitializeResult::new(capabilities)
            .with_server_info(rmcp::model::Implementation::new("mosio", mosio_telemetry::release_version!()))
            .with_instructions(INSTRUCTIONS)
    }

    /// The initialize-based revisions only (2024-11-05 … 2025-11-25): a stdio client always initializes.
    fn supported_protocol_versions(&self) -> std::borrow::Cow<'static, [rmcp::model::ProtocolVersion]> {
        std::borrow::Cow::Borrowed(rmcp::model::ProtocolVersion::known_up_to(&rmcp::model::ProtocolVersion::LATEST_WITH_INITIALIZE))
    }

    async fn initialize(
        &self,
        request: rmcp::model::InitializeRequestParams,
        ctx: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::InitializeResult, rmcp::ErrorData> {
        // presence for Studio: `.mosio/agents/<pid>.json`, written once the client has said who it is
        self.presence.connect(&serde_json::to_value(&request.client_info).unwrap_or(Value::Null));
        ctx.peer.set_peer_info(request.clone());
        self.negotiate_initialize(&request)
    }

    async fn list_tools(
        &self,
        _req: Option<rmcp::model::PaginatedRequestParams>,
        _ctx: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::ListToolsResult, rmcp::ErrorData> {
        // Mosio Cloud's tools are the `mosio-cloud` server's (`mosio mcp install` adds it), not listed here
        Ok(rmcp::model::ListToolsResult::with_all_items(self.tools.as_ref().clone()))
    }

    fn get_tool(&self, name: &str) -> Option<rmcp::model::Tool> {
        self.tools.iter().find(|t| t.name == name).cloned()
    }

    async fn call_tool(
        &self,
        req: rmcp::model::CallToolRequestParams,
        ctx: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::CallToolResponse, rmcp::ErrorData> {
        let name = req.name.to_string();
        // the review-notes tools also answer to their earlier names (notes_list, ...) for one release; outside a project
        // every call reaches Direct::call, which explains
        if self.direct.usable() && !self.tools.iter().any(|t| t.name == name.as_str()) && !crate::notes_tools::is_notes_tool(&name) {
            return Err(rmcp::ErrorData::invalid_params(format!("unknown tool {name}"), None));
        }
        self.presence.tool(&name);
        let args = Value::Object(req.arguments.unwrap_or_default());
        let cancel = Cancel::default();
        let r = if serde_json::to_vec(&args).map(|b| b.len()).unwrap_or(usize::MAX) > MAX_ARGS {
            Err(bad("arguments larger than 512 KiB"))
        } else {
            // rmcp cancels `ctx.ct` when the client sends notifications/cancelled or goes away
            tokio::select! {
                r = self.direct.call(&name, &args, &cancel) => r,
                () = ctx.ct.cancelled() => {
                    cancel.cancel();
                    Err(AgentError::new(E_CANCELLED, "cancelled"))
                }
            }
        };
        Ok(mcp::tool_result(r).into())
    }
}

/// Serve MCP on stdin/stdout until the client goes away.
pub async fn serve_stdio(project: &Path, core: Core, allow_new: bool) -> anyhow::Result<()> {
    use rmcp::ServiceExt;
    let direct = Arc::new(Direct::new(project, core, allow_new)?);
    // outside a project only get_project is listed (it says why), and no presence file is written
    let tools: Vec<rmcp::model::Tool> =
        registry().iter().filter(|t| direct.usable() || t.name == "get_project").filter_map(|t| t.to_rmcp().ok()).collect();
    let presence = Arc::new(if direct.usable() { Presence::new(project) } else { Presence::disabled() });
    let heartbeat = presence.spawn_heartbeat();
    let _stop = crate::presence::StopOnDrop(presence.clone());
    let handler = DirectMcp { direct: direct.clone(), presence, tools: Arc::new(tools) };
    let running = match handler.serve(rmcp::transport::stdio()).await {
        Ok(r) => r,
        // stdin closed before the client said anything: nothing to serve, a clean exit (as before)
        Err(
            rmcp::service::ServerInitializeError::ExpectedInitializeRequest(None)
            | rmcp::service::ServerInitializeError::ConnectionClosed(_),
        ) => {
            heartbeat.abort();
            return Ok(());
        }
        Err(e) => {
            heartbeat.abort();
            return Err(anyhow::anyhow!("MCP handshake failed: {e}"));
        }
    };
    let quit = running.waiting().await;
    heartbeat.abort();
    // a render started by this server must not outlive it
    direct.jobs.cancel_session(SESSION);
    tokio::time::sleep(Duration::from_millis(500)).await;
    quit.map(|_| ()).map_err(|e| anyhow::anyhow!("MCP server stopped: {e}"))
}

#[cfg(test)]
mod tests {
    #![expect(clippy::disallowed_methods, reason = "tests build fixtures in temp dirs")]
    use super::*;

    #[test]
    fn registry_is_well_formed() {
        let t = registry();
        let mut names: Vec<_> = t.iter().map(|t| t.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), t.len());
        for t in &t {
            assert_eq!(t.input_schema["type"], "object", "{}", t.name);
            assert!(t.description.len() > 40, "{} needs an agent-facing description", t.name);
        }
        for must in [
            "create_project",
            "list_files",
            "read_file",
            "write_file",
            "edit_file",
            "check",
            "inspect",
            "stills",
            "render",
            "plan",
            "diff",
            "rollback",
            "primitives_list",
            "primitives_install",
            "registry_search",
            "registry_get",
            "registry_show",
            "registry_add",
            "list_review_notes",
            "studio_focus",
            "get_review_note",
            "reply_review_note",
            "resolve_review_note",
            "media_probe",
            "media_silences",
            "media_waveform",
            "media_stills",
        ] {
            assert!(names.contains(&must), "missing tool {must}");
        }
    }

    #[test]
    fn registry_ids_as_search_prints_them() {
        for ok in ["@mosio/blueprint", "@mosio/rgb-glitch-text", "blueprint", "font-caveat", "@gfonts/font-inter", "glitch_text_01"] {
            assert!(registry_id_ok(ok), "{ok}");
        }
        for bad in ["", "-x", "@-x", "@/x", "@mosio/../x", "a b", "@mosio/x;rm", &"a".repeat(141)] {
            assert!(!registry_id_ok(bad), "{bad}");
        }
    }

    #[test]
    fn waveform_summary_is_bounded() {
        // 10 buckets, [Lmin, Lmax, Rmin, Rmax] each; fold to at most 4
        let data: Vec<i64> = (0..10).flat_map(|i| [-(i * 100), i * 100, -(i * 50), i * 50]).collect();
        let w = json!({ "data": data, "samples_per_pixel": 4800, "sample_rate": 48000, "duration_us": 1_000_000 });
        let s = summarize_peaks(&w, 4);
        let peaks = s["peaks"].as_array().unwrap();
        assert!(peaks.len() <= 4 && !peaks.is_empty(), "{s}");
        assert_eq!(s["bucket_s"], 0.3);
        assert_eq!(peaks[peaks.len() - 1], json!([-0.027, 0.027]));
        assert_eq!(summarize_peaks(&json!({}), 10)["peaks"], json!([]));
    }

    #[cfg(unix)] // plants a symlink or FIFO
    #[test]
    fn media_paths_stay_inside_the_project() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("mosio.json"), "{}").unwrap();
        std::fs::create_dir_all(t.path().join("assets")).unwrap();
        std::fs::write(t.path().join("assets/a.wav"), b"x").unwrap();
        std::os::unix::fs::symlink("/etc/passwd", t.path().join("assets/link.wav")).unwrap();
        let d = Direct::new(t.path(), Core::discover(None, None), true).unwrap();
        assert!(d.media_file(&json!({ "path": "assets/a.wav" })).unwrap().ends_with("/assets/a.wav"));
        for bad in ["/etc/passwd", "../x.wav", "assets/../../x.wav", "assets/link.wav", "assets/none.wav", ".mosio/x", "out/x.mp4"] {
            assert!(d.media_file(&json!({ "path": bad })).is_err(), "{bad}");
        }
    }

    #[test]
    fn project_roots_must_be_deliberate() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("p");
        std::fs::create_dir_all(&root).unwrap();
        let home = t.path().join("home");
        std::fs::create_dir_all(home.join("sub")).unwrap();
        // /, and the home directory or a parent of it
        assert!(check_root(Path::new("/"), None, true).is_err());
        assert!(check_root(&home, Some(&home), true).is_err());
        assert!(check_root(t.path(), Some(&home), true).is_err(), "a parent of home");
        // not a project and not empty
        std::fs::write(root.join("notes.txt"), "x").unwrap();
        assert!(check_root(&root, Some(&home), true).is_err());
        // a project
        std::fs::write(root.join("mosio.json"), "{}").unwrap();
        assert!(check_root(&root, Some(&home), false).is_ok());
        // an empty directory needs the explicit flag; `.mosio` alone still counts as empty
        let empty = home.join("sub");
        assert!(check_root(&empty, Some(&home), false).is_err());
        assert!(check_root(&empty, Some(&home), true).is_ok());
        std::fs::create_dir_all(empty.join(".mosio")).unwrap();
        assert!(check_root(&empty, Some(&home), true).is_ok());
    }

    #[cfg(unix)] // plants a symlink or FIFO
    #[test]
    fn linked_entries_are_refused_before_scripts_run() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(t.path().join("real")).unwrap();
        std::os::unix::fs::symlink(t.path().join("real"), t.path().join("shared")).unwrap();
        assert!(ensure_no_links(t.path(), &["shared"]).is_err());
        assert!(ensure_no_links(t.path(), &["assets", "scenes"]).is_ok());
        std::fs::write(t.path().join("a"), "x").unwrap();
        std::fs::hard_link(t.path().join("a"), t.path().join("mosio.json")).unwrap();
        assert!(ensure_no_links(t.path(), &["mosio.json"]).is_err());
    }

    #[test]
    fn stills_images_are_read_below_the_project() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("mosio.json"), "{}").unwrap();
        std::fs::create_dir_all(t.path().join("out/stills")).unwrap();
        std::fs::write(t.path().join("out/stills/c.png"), b"\x89PNG").unwrap();
        let d = Direct::new(t.path(), Core::discover(None, None), true).unwrap();
        let abs = format!("{}/out/stills/c.png", d.project.display());
        let imgs = d.images(&json!({ "contact_sheet": abs, "stills": [{ "image": "/etc/passwd" }] }), true);
        assert_eq!(imgs.len(), 1);
        assert_eq!(imgs[0].mime, "image/png");
    }
}
