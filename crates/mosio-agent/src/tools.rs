//! Project Tool Registry: Mosio capabilities as versioned tool contracts (`mosio.tool.<name>/1`).
//!
//! Every tool maps to an existing Core command, to host state or to a confined workspace file operation
//! ([`crate::authoring`]); nothing here renders, parses scenes or keeps a second project model. Tools act on the
//! session workspace by default; `target: "project"` reads the real project. The only tools that change the real
//! project are `apply_project_patch` and `render_export` with target project, and both are gated by the permission
//! engine. Results never carry host paths: files are named relative to the tree they belong to, and images come
//! back as MCP image content.
//!
//! Capabilities owned by other components (SDK/Player, Native Media, 3D) are declared as integrations with status
//! `unavailable` until their implementations land; they are reported by `get_capabilities`, never faked.

use crate::artifacts;
use crate::authoring;
use crate::context::VisualContext;
use crate::core::{self, Cancel, Core};
use crate::error::{AResult, AgentError, E_CANCELLED, E_INVALID_ARGUMENT, E_NOT_FOUND, E_UNSUPPORTED};
use crate::fsat;
use crate::permission::{Class, valid_ident};
use crate::proposals::{self, EditOp};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const TOOL_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize)]
pub struct ToolDef {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub class: Class,
    pub core_command: Option<&'static str>,
    pub input_schema: Value,
    pub timeout_s: u64,
}

impl ToolDef {
    pub fn contract(&self) -> String {
        format!("mosio.tool.{}/{TOOL_VERSION}", self.name)
    }
    pub fn mcp(&self) -> Value {
        let ro = self.class == Class::Read;
        json!({
            "name": self.name,
            "title": self.title,
            "description": format!("{} [contract {}]", self.description, self.contract()),
            "inputSchema": self.input_schema,
            "annotations": {
                "title": self.title,
                "readOnlyHint": ro,
                "destructiveHint": self.class == Class::WriteProject,
                "idempotentHint": ro,
                "openWorldHint": false
            }
        })
    }
}

pub(crate) use mosio_tools::{model_prop, prompt_prop, schema};

/// `target` of a read-only tool.
fn target() -> Value {
    json!({ "type": "string", "enum": ["workspace", "project"], "description": "workspace (default): your session's working copy, including edits not yet approved; project: the real project as the human has it (this tool only reads it)" })
}

fn include_boxes() -> Value {
    json!({ "type": "boolean", "description": "include per-element geometry of every still (large; default false)" })
}

pub fn registry() -> Vec<ToolDef> {
    use Class::*;
    let t = || target();
    let mut tools = vec![
        ToolDef {
            name: "get_capabilities",
            title: "Mosio capabilities",
            description: "Tool contracts and integration status (SDK/Player, Native Media, 3D).",
            class: Read,
            core_command: None,
            input_schema: schema(json!({}), &[]),
            timeout_s: 5,
        },
        ToolDef {
            name: "get_project",
            title: "Get project",
            description: "Project manifest (mosio.json), size, fps, scenes, head revision and whether the working tree has uncommitted changes.",
            class: Read,
            core_command: None,
            input_schema: schema(json!({ "target": t() }), &[]),
            timeout_s: 10,
        },
        ToolDef {
            name: "inspect_project",
            title: "Check project",
            description: "Lint and dependency scan without rendering (mosio check).",
            class: Read,
            core_command: Some("check"),
            input_schema: schema(json!({ "target": t() }), &[]),
            timeout_s: 60,
        },
        ToolDef {
            name: "list_assets",
            title: "List assets",
            description: "Declared assets and libraries with file sizes and presence.",
            class: Read,
            core_command: None,
            input_schema: schema(json!({ "target": t() }), &[]),
            timeout_s: 10,
        },
        ToolDef {
            name: "inspect_scene",
            title: "Inspect scene",
            description: "Semantic element ids of a scene and text elements missing an id (mosio ids).",
            class: Read,
            core_command: Some("ids"),
            input_schema: schema(json!({ "scene": {"type":"string"}, "target": t() }), &["scene"]),
            timeout_s: 60,
        },
        ToolDef {
            name: "get_timeline",
            title: "Get timeline",
            description: "Scene start/end frames (transitions overlap), audio tracks, fps and total duration, computed from mosio.json.",
            class: Read,
            core_command: None,
            input_schema: schema(json!({ "target": t() }), &[]),
            timeout_s: 10,
        },
        ToolDef {
            name: "get_frame",
            title: "Get frame",
            description: "Render one scene-local frame (0 ≤ frame < the scene's frames) and return it as an image (mosio preview --frames). Element boxes only with include_boxes.",
            class: Read,
            core_command: Some("preview"),
            input_schema: schema(
                json!({ "scene": {"type":"string"}, "frame": {"type":"integer","minimum":0}, "include_boxes": include_boxes(), "target": t() }),
                &["scene", "frame"],
            ),
            timeout_s: 180,
        },
        ToolDef {
            name: "render_preview",
            title: "Render preview",
            description: "Stills at the scene beats (or given scene-local frames) plus a contact sheet, returned as an image (mosio preview). Still paths are workspace-relative; element boxes only with include_boxes.",
            class: Read,
            core_command: Some("preview"),
            input_schema: schema(
                json!({ "scene": {"type":"string"}, "frames": {"type":"array","items":{"type":"integer","minimum":0},"maxItems":24}, "include_boxes": include_boxes(), "target": t() }),
                &[],
            ),
            timeout_s: 300,
        },
        ToolDef {
            name: "inspect_frame",
            title: "Visual QA",
            description: "Visual QA findings at the scene beats: overflow, off-canvas, covered text, contrast, font fallback, script errors, determinism (mosio inspect); the contact sheet comes back as an image. The Core inspects beats, not arbitrary frames: use get_frame to look at a given frame.",
            class: Read,
            core_command: Some("inspect"),
            input_schema: schema(json!({ "scene": {"type":"string"}, "include_boxes": include_boxes(), "target": t() }), &[]),
            timeout_s: 300,
        },
        ToolDef {
            name: "plan_render",
            title: "Plan render",
            description: "Which render units are reused or re-rendered and why (mosio plan).",
            class: Read,
            core_command: Some("plan"),
            input_schema: schema(json!({ "target": t() }), &[]),
            timeout_s: 120,
        },
        ToolDef {
            name: "list_revisions",
            title: "Revision log",
            description: "Revision history (mosio log).",
            class: Read,
            core_command: Some("log"),
            input_schema: schema(json!({ "target": t() }), &[]),
            timeout_s: 30,
        },
        ToolDef {
            name: "compare_revisions",
            title: "Compare revisions",
            description: "Semantic diff by element id between two revisions (mosio diff).",
            class: Read,
            core_command: Some("diff"),
            input_schema: schema(json!({ "from": {"type":"string"}, "to": {"type":"string"}, "target": t() }), &["from", "to"]),
            timeout_s: 60,
        },
        ToolDef {
            name: "get_context",
            title: "Studio context",
            description: "What the user is looking at: current frame and timecode, selected element, annotations, time range, attachments.",
            class: Read,
            core_command: None,
            input_schema: schema(json!({}), &[]),
            timeout_s: 5,
        },
        ToolDef {
            name: "list_proposals",
            title: "List proposals",
            description: "Revision proposals of this session: id, title, status, digest and changed files (no diffs).",
            class: Read,
            core_command: None,
            input_schema: schema(json!({}), &[]),
            timeout_s: 5,
        },
        ToolDef {
            name: "list_artifacts",
            title: "List artifacts",
            description: "Planning artifacts of this session: id, kind, title, status and latest version (get_artifact has the data).",
            class: Read,
            core_command: None,
            input_schema: schema(json!({}), &[]),
            timeout_s: 5,
        },
        ToolDef {
            name: "get_artifact",
            title: "Get artifact",
            description: "One artifact with its full version history.",
            class: Read,
            core_command: None,
            input_schema: schema(json!({ "id": {"type":"string"} }), &["id"]),
            timeout_s: 5,
        },
        ToolDef {
            name: "get_job",
            title: "Render job status",
            description: "Status and result of a render_export job. The output path is relative to the rendered tree (workspace or project).",
            class: Read,
            core_command: None,
            input_schema: schema(json!({ "job_id": {"type":"string"} }), &["job_id"]),
            timeout_s: 5,
        },
        ToolDef {
            name: "propose_project_patch",
            title: "Propose change",
            description: "Apply structured edits by semantic id to the workspace and record them, with every other workspace change (files written with write_file / edit_file / create_project), as a revision proposal for the human to approve. ops: [{op:'text',id,text} | {op:'style',id,prop,value} | {op:'asset',asset,file}] (may be empty). Returns the proposal id, its digest and the changed files; the semantic diff only with include_diff. Never changes the real project.",
            class: WriteWorkspace,
            core_command: Some("edit"),
            input_schema: schema(
                json!({
                    "title": {"type":"string","maxLength":200}, "rationale": {"type":"string","maxLength":4000},
                    "prompt": prompt_prop(), "model": model_prop(),
                    "include_diff": {"type":"boolean","description":"also return the semantic diff and changed lines (large; default false)"},
                    "ops": {"type":"array","maxItems":50,"items":{"type":"object","properties":{"op":{"enum":["text","style","asset"]},"id":{"type":"string"},"text":{"type":"string"},"prop":{"type":"string"},"value":{"type":"string"},"asset":{"type":"string"},"file":{"type":"string"}},"required":["op"]}}
                }),
                &["title"],
            ),
            timeout_s: 300,
        },
        ToolDef {
            name: "create_revision",
            title: "Checkpoint workspace",
            description: "Snapshot the session workspace as a Core revision (a checkpoint the agent can compare against). Does not touch the real project.",
            class: WriteWorkspace,
            core_command: Some("commit"),
            input_schema: schema(
                json!({ "message": {"type":"string","maxLength":200}, "prompt": prompt_prop(), "model": model_prop() }),
                &["message"],
            ),
            timeout_s: 60,
        },
        ToolDef {
            name: "apply_project_patch",
            title: "Apply proposal",
            description: "Ask the human to approve applying a proposal to the real project. Refused on conflicts with human changes.",
            class: WriteProject,
            core_command: Some("commit"),
            input_schema: schema(json!({ "proposal_id": {"type":"string"} }), &["proposal_id"]),
            timeout_s: 300,
        },
        ToolDef {
            name: "create_artifact",
            title: "Create artifact",
            description: "Create a typed planning artifact for the human to review: brief, creative_direction, script, storyboard, reference_analysis, styleframes, asset_plan, scene_alternatives, revision_proposal, render_report.",
            class: WriteWorkspace,
            core_command: None,
            input_schema: schema(
                json!({ "kind": {"enum": artifacts::KINDS}, "title": {"type":"string","maxLength":200}, "data": artifacts::data_schema_any() }),
                &["kind", "title", "data"],
            ),
            timeout_s: 5,
        },
        ToolDef {
            name: "update_artifact",
            title: "Update artifact",
            description: "New version of an artifact. base_version must be the latest version (the human may have edited it). data has the shape of the artifact's kind.",
            class: WriteWorkspace,
            core_command: None,
            input_schema: schema(
                json!({ "id": {"type":"string"}, "base_version": {"type":"integer","minimum":1}, "data": artifacts::data_schema_any(), "note": {"type":"string","maxLength":500} }),
                &["id", "base_version", "data"],
            ),
            timeout_s: 5,
        },
        ToolDef {
            name: "render_export",
            title: "Render export",
            description: "Incremental render + export (mosio render) as a background job; returns a job id. target project records a revision in the real project and needs approval.",
            class: Render,
            core_command: Some("render"),
            input_schema: schema(
                json!({ "preset": {"type":"string","maxLength":64}, "target": { "type": "string", "enum": ["workspace", "project"],
                    "description": "workspace (default): render your working copy; project: render the real project, which records a revision there and needs the human's approval" } }),
                &[],
            ),
            timeout_s: 3600,
        },
        ToolDef {
            name: "cancel_render",
            title: "Cancel render",
            description: "Cancel a running render_export job and return its final state (cancelled, or completed/failed if it had already ended).",
            class: Read,
            core_command: None,
            input_schema: schema(json!({ "job_id": {"type":"string"} }), &["job_id"]),
            timeout_s: 5,
        },
        ToolDef {
            name: "create_project",
            title: "Create project",
            description: "Start a new project in an empty workspace from a brief: writes mosio.json, shared/base.css and one HTML stub per scene (starter title_cards: a centred title per scene; blank: an empty stage). Nothing reaches the real project until the human approves a proposal (propose_project_patch).",
            class: WriteWorkspace,
            core_command: None,
            input_schema: schema(
                json!({
                    "name": {"type":"string","minLength":1,"maxLength":64},
                    "brief": {"type":"string","minLength":1,"maxLength":4000,"description":"what the video is for; reuse it as the proposal rationale"},
                    "starter": {"enum": authoring::STARTERS, "description":"scene stub style (default title_cards): title_cards a centred title per scene, blank an empty stage. Not a registry recipe"},
                    "recipe": {"enum": authoring::STARTERS, "description":"deprecated: the earlier name of starter"},
                    "width": {"type":"integer","minimum":16,"maximum":8192,"description":"even; default 1920"},
                    "height": {"type":"integer","minimum":16,"maximum":8192,"description":"even; default 1080"},
                    "fps": {"type":"integer","minimum":1,"maximum":120,"description":"default 30"},
                    "scenes": {"type":"array","minItems":1,"maxItems":20,"items":{"type":"object","properties":{
                        "id":{"type":"string","pattern":"^[a-z0-9][a-z0-9-]{0,31}$"},"frames":{"type":"integer","minimum":1,"maximum":36000},"title":{"type":"string","maxLength":200}},
                        "required":["id","frames"],"additionalProperties":false},"description":"in order; default one 5 s scene 'main'"},
                    "transition_frames": {"type":"integer","minimum":0,"maximum":120,"description":"crossfade between consecutive scenes (total = Σ frames − transitions)"}
                }),
                &["name", "brief"],
            ),
            timeout_s: 10,
        },
        ToolDef {
            name: "list_files",
            title: "List files",
            description: "Files of the project tree with sizes (no .mosio/ or out/).",
            class: Read,
            core_command: None,
            input_schema: schema(json!({ "prefix": {"type":"string","description":"directory, e.g. scenes"}, "target": t() }), &[]),
            timeout_s: 10,
        },
        ToolDef {
            name: "read_file",
            title: "Read file",
            description: "Read a UTF-8 text file (scene HTML, CSS, JS, JSON) of the workspace or the real project; at most 2 MiB.",
            class: Read,
            core_command: None,
            input_schema: schema(
                json!({ "path": {"type":"string"}, "offset_line": {"type":"integer","minimum":1}, "limit_lines": {"type":"integer","minimum":1}, "target": t() }),
                &["path"],
            ),
            timeout_s: 10,
        },
        ToolDef {
            name: "write_file",
            title: "Write file",
            description: "Create or replace a text file in your workspace (scenes/*.html, shared/*.css, mosio.json, …). Becomes part of your next proposal; never writes the real project, .mosio/, out/ or agent configuration.",
            class: WriteWorkspace,
            core_command: None,
            input_schema: schema(
                json!({ "path": {"type":"string"}, "content": {"type":"string","maxLength":500000,"description":"the whole file; a call's arguments are limited to 512 KiB, so change large files with edit_file"} }),
                &["path", "content"],
            ),
            timeout_s: 10,
        },
        ToolDef {
            name: "edit_file",
            title: "Edit file",
            description: "Exact-text replacements in a workspace file. Each old_text must occur exactly once (after the previous edits); nothing is written unless every edit applies. Becomes part of your next proposal.",
            class: WriteWorkspace,
            core_command: None,
            input_schema: schema(
                json!({ "path": {"type":"string"}, "edits": {"type":"array","minItems":1,"maxItems":50,"items":{"type":"object","properties":{
                    "old_text":{"type":"string","minLength":1},"new_text":{"type":"string"}},"required":["old_text","new_text"],"additionalProperties":false}} }),
                &["path", "edits"],
            ),
            timeout_s: 10,
        },
    ];
    tools.extend(crate::notes_tools::defs());
    tools
}

pub const MAX_RUNNING_JOBS: usize = 2;

/// Permission class of a concrete call: a render into the real project commits a revision there, so it
/// is a project write and never "always" allowed; the grant key includes the target.
pub fn class_for(name: &str, args: &Value) -> (Class, String) {
    let target = args.get("target").and_then(Value::as_str).unwrap_or("workspace");
    match name {
        "render_export" if target == "project" => (Class::WriteProject, format!("tool:{name}:project")),
        "render_export" => (Class::WriteWorkspace, format!("tool:{name}:workspace")),
        _ => (find(name).map(|d| d.class).unwrap_or(Class::Other), format!("tool:{name}")),
    }
}

pub fn find(name: &str) -> Option<ToolDef> {
    registry().into_iter().find(|t| t.name == name)
}

/// Integration points owned by other components. Status changes when their adapters are registered.
pub fn integrations() -> Value {
    json!([
        { "name": "sdk_player", "status": "adapter", "provides": ["mosio.selection/1 context", "annotations", "time range"], "note": "consumed through the Studio UI context adapter; the host does not embed a Player" },
        { "name": "native_media", "status": "unavailable", "provides": ["media probe", "proxy generation", "waveforms"], "note": "interface reserved; no tool is exposed until the Native Media implementation lands" },
        { "name": "three_d", "status": "unavailable", "provides": ["3D scene operations"], "note": "interface reserved; not implemented" }
    ])
}

// ------------------------------------------------------------------------------------------------------- jobs

#[derive(Debug, Clone, Serialize)]
pub struct JobInfo {
    pub id: String,
    pub session_id: String,
    pub kind: String,
    pub status: String,
    pub started_ms: u64,
    pub finished_ms: Option<u64>,
    pub result: Option<Value>,
    pub error: Option<AgentError>,
}

#[derive(Clone, Default)]
pub struct Jobs(Arc<Mutex<HashMap<String, (JobInfo, Cancel)>>>);

impl Jobs {
    pub fn get(&self, id: &str, session: &str) -> AResult<JobInfo> {
        let m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        m.get(id)
            .filter(|(j, _)| j.session_id == session)
            .map(|(j, _)| j.clone())
            .ok_or_else(|| AgentError::new(E_NOT_FOUND, format!("no job {id}")))
    }
    pub fn cancel(&self, id: &str, session: &str) -> AResult<JobInfo> {
        let m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let (j, c) =
            m.get(id).filter(|(j, _)| j.session_id == session).ok_or_else(|| AgentError::new(E_NOT_FOUND, format!("no job {id}")))?;
        c.cancel();
        Ok(j.clone())
    }
    /// Cancel and wait (bounded) until the job has ended, so the answer is its final state. A job that has not
    /// stopped within `max` is reported as `cancelling`; `get_job` shows the outcome.
    pub async fn cancel_wait(&self, id: &str, session: &str, max: Duration) -> AResult<JobInfo> {
        let mut j = self.cancel(id, session)?;
        let t0 = std::time::Instant::now();
        while j.status == "running" && t0.elapsed() < max {
            tokio::time::sleep(Duration::from_millis(50)).await;
            j = self.get(id, session)?;
        }
        if j.status == "running" {
            j.status = "cancelling".into();
        }
        Ok(j)
    }
    pub fn cancel_session(&self, session: &str) {
        for (j, c) in self.0.lock().unwrap_or_else(|e| e.into_inner()).values() {
            if j.session_id == session && j.status == "running" {
                c.cancel();
            }
        }
    }
    /// At most [`MAX_RUNNING_JOBS`] running jobs per host; finished jobs are kept for an hour.
    pub(crate) fn start(&self, session: &str, kind: &str) -> AResult<(String, Cancel)> {
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let now = crate::store::now_ms();
        m.retain(|_, (j, _)| j.finished_ms.is_none_or(|f| now.saturating_sub(f) < 3_600_000));
        if m.values().filter(|(j, _)| j.status == "running").count() >= MAX_RUNNING_JOBS {
            return Err(
                AgentError::new(crate::error::E_TURN_ACTIVE, format!("at most {MAX_RUNNING_JOBS} render jobs can run at once")).retryable()
            );
        }
        let id = format!("job_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
        let c = Cancel::default();
        let info = JobInfo {
            id: id.clone(),
            session_id: session.into(),
            kind: kind.into(),
            status: "running".into(),
            started_ms: now,
            finished_ms: None,
            result: None,
            error: None,
        };
        m.insert(id.clone(), (info, c.clone()));
        Ok((id, c))
    }
    pub(crate) fn finish(&self, id: &str, r: AResult<Value>) {
        if let Some((j, _)) = self.0.lock().unwrap_or_else(|e| e.into_inner()).get_mut(id) {
            j.finished_ms = Some(crate::store::now_ms());
            match r {
                Ok(v) => {
                    j.status = "completed".into();
                    j.result = Some(v);
                }
                Err(e) => {
                    j.status = if e.code == E_CANCELLED { "cancelled".into() } else { "failed".into() };
                    j.error = Some(e);
                }
            }
        }
    }
}

// --------------------------------------------------------------------------------------------------- execution

pub struct ToolCtx {
    pub core: Core,
    pub project: PathBuf,
    pub workspace: PathBuf,
    pub session_id: String,
    pub base_revision: Option<String>,
    pub base: Option<proposals::Base>,
    pub context: VisualContext,
    /// the session's current user turn and model (host-set), recorded with the revisions this call makes
    pub intent: proposals::Intent,
    pub jobs: Jobs,
    pub cancel: Cancel,
}

/// An image returned to the agent as MCP image content.
#[derive(Debug, Clone)]
pub struct Image {
    pub mime: &'static str,
    pub data: Vec<u8>,
}

/// What a tool call answers: the JSON result plus images (MCP `image` content blocks).
#[derive(Debug, Default)]
pub struct Reply {
    pub result: Value,
    pub images: Vec<Image>,
}

/// Largest image returned inline; bigger ones are left as a workspace path.
pub const MAX_IMAGE: u64 = 4 * 1024 * 1024;

#[derive(Debug, Default)]
pub struct ToolOutput {
    pub result: Value,
    pub images: Vec<Image>,
    /// Journal events produced by the tool (proposal.created, artifact.created, …).
    pub events: Vec<(String, Value)>,
    /// Set when the workspace base revision moves (not used by tools today; apply rebases in the host).
    pub new_base: Option<String>,
}

fn out(v: Value) -> AResult<ToolOutput> {
    Ok(ToolOutput { result: v, ..Default::default() })
}

pub(crate) fn arg_str<'a>(a: &'a Value, k: &str) -> AResult<&'a str> {
    a.get(k).and_then(Value::as_str).ok_or_else(|| AgentError::new(E_INVALID_ARGUMENT, format!("missing string argument {k:?}")))
}

pub(crate) fn scene_arg(a: &Value) -> AResult<Option<String>> {
    match a.get("scene").and_then(Value::as_str) {
        Some(s) if valid_ident(s, 64) => Ok(Some(s.to_string())),
        Some(_) => Err(AgentError::new(E_INVALID_ARGUMENT, "invalid scene id")),
        None => Ok(None),
    }
}

/// The manifest, read without following symlinks; a workspace (agent-controlled) manifest with several hard links
/// is refused too. Parse errors never echo the content.
pub(crate) fn manifest(dir: &Path, agent_tree: bool) -> AResult<Value> {
    let root = if agent_tree { fsat::Root::open_agent(dir)? } else { fsat::Root::open(dir)? };
    if root.file_len("mosio.json").is_none() {
        return Err(AgentError::new(E_NOT_FOUND, "the project has no mosio.json yet").fix("start one with create_project"));
    }
    let b = root.read("mosio.json", 4 * 1024 * 1024).map_err(|e| AgentError::new(E_NOT_FOUND, format!("mosio.json: {}", e.message)))?;
    serde_json::from_slice(&b).map_err(|_| AgentError::new(E_INVALID_ARGUMENT, "mosio.json is not valid JSON"))
}

/// Declared length (frames) of a scene; unknown scenes are `E_NOT_FOUND` with the declared ids as the fix.
fn scene_frames(m: &Value, scene: &str) -> AResult<u64> {
    let scenes = m.get("scenes").and_then(Value::as_array).cloned().unwrap_or_default();
    match scenes.iter().find(|s| s.get("id").and_then(Value::as_str) == Some(scene)) {
        Some(s) => Ok(s.get("frames").and_then(Value::as_u64).unwrap_or(0)),
        None => {
            let ids: Vec<&str> = scenes.iter().filter_map(|s| s.get("id").and_then(Value::as_str)).collect();
            Err(AgentError::new(E_NOT_FOUND, format!("no scene {scene}")).fix(format!("scenes: {}", ids.join(", "))))
        }
    }
}

/// Scene-local frames must lie inside the scene (`0..frames`); without a scene they apply to every scene.
fn check_frames(m: &Value, scene: Option<&str>, frames: &[u64]) -> AResult<()> {
    let n = match scene {
        Some(s) => scene_frames(m, s)?,
        None => m
            .get("scenes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|s| s.get("frames").and_then(Value::as_u64))
            .min()
            .unwrap_or(0),
    };
    match frames.iter().find(|f| **f >= n) {
        Some(f) => Err(AgentError::new(E_INVALID_ARGUMENT, format!("frame {f} is outside the scene ({n} frames)"))
            .fix(format!("use 0..{}", n.saturating_sub(1)))),
        None => Ok(()),
    }
}

/// Replace host paths with paths relative to the tree they are in (`ws/out/a.mp4` → `out/a.mp4`; the root itself
/// → `.`), so results never reveal the host's state layout. Roots are matched longest first.
pub fn relativize(v: Value, roots: &[&Path]) -> Value {
    let mut roots: Vec<String> = roots.iter().map(core::s).filter(|r| r.len() > 1).collect();
    roots.sort_by_key(|r| std::cmp::Reverse(r.len()));
    let Ok(mut s) = serde_json::to_string(&v) else { return v };
    for r in &roots {
        // `root/x` → `x`; the root anywhere else (`"root"`, `root: error`) → `.`.
        s = s.replace(&format!("{r}/"), "").replace(r.as_str(), ".");
    }
    serde_json::from_str(&s).unwrap_or(v)
}

pub(crate) fn image_mime(p: &str) -> Option<&'static str> {
    match p.rsplit('.').next()?.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

/// Copy a host-owned preview output dir into the workspace at `.mosio/previews/<name>/`, by directory fd, never
/// following symlinks on either side.
fn place_previews(host_out: &Path, ws: &Path, name: &str) -> AResult<()> {
    let (src, dst) = (fsat::Root::open(host_out)?, fsat::Root::open(ws)?);
    let mut stack = vec![String::new()];
    while let Some(rel) = stack.pop() {
        for (n, ft) in src.read_dir(&rel)? {
            let r = if rel.is_empty() { n } else { format!("{rel}/{n}") };
            if ft.is_dir() {
                stack.push(r);
            } else if ft.is_file() {
                dst.write(&format!(".mosio/previews/{name}/{r}"), &src.read(&r, crate::snapshot::MAX_FILE_BYTES)?)?;
            }
        }
    }
    Ok(())
}

/// Run a preview-producing Core command with `--out` in a host-owned dir (never a workspace path: the Core may run
/// unjailed for `target: "project"`), then place the files in the workspace and report workspace-relative paths.
/// The still (`frame`) or the contact sheet comes back as an image, read from the host-owned copy.
#[expect(clippy::disallowed_methods, reason = "removes the host-owned preview output dir (remove_dir_all never follows symlinks)")]
async fn run_preview(
    ctx: &ToolCtx,
    to_project: bool,
    label: &str,
    mut a: Vec<String>,
    timeout: Duration,
    boxes: bool,
) -> AResult<ToolOutput> {
    let name = format!("{label}-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
    let host_out = crate::store::previews_dir(&ctx.project, &ctx.session_id).join(&name);
    crate::store::mkdir_private(&host_out)?;
    a.extend(["--out".into(), core::s(&host_out)]);
    let r = if to_project {
        ctx.core.run(&a, timeout, &ctx.cancel).await
    } else {
        ctx.core.run_ws_out(&ctx.workspace, Some(&host_out), &a, timeout, &ctx.cancel).await
    };
    let placed = r.and_then(|v| {
        place_previews(&host_out, &ctx.workspace, &name)?;
        let shown = if label == "frame" { v.pointer("/stills/0/image") } else { v.get("contact_sheet") };
        let prefix = format!("{}/", core::s(&host_out));
        let images: Vec<Image> = shown
            .and_then(Value::as_str)
            .and_then(|p| p.strip_prefix(&prefix))
            .and_then(|rel| Some((image_mime(rel)?, fsat::Root::open(&host_out).ok()?.read(rel, MAX_IMAGE).ok()?)))
            .map(|(mime, data)| Image { mime, data })
            .into_iter()
            .collect();
        let mut v: Value =
            serde_json::from_str(&serde_json::to_string(&v)?.replace(&core::s(&host_out), &format!(".mosio/previews/{name}")))?;
        if !boxes {
            for st in v.get_mut("stills").and_then(Value::as_array_mut).into_iter().flatten() {
                if let Some(o) = st.as_object_mut() {
                    o.remove("boxes");
                }
            }
        }
        Ok(ToolOutput { result: v, images, ..Default::default() })
    });
    let _ = std::fs::remove_dir_all(&host_out);
    placed
}

/// Timeline derived from the manifest the same way the Core does (transitions overlap adjacent scenes).
pub fn timeline(m: &Value) -> Value {
    let fps = m.get("fps").and_then(Value::as_u64).unwrap_or(30).max(1);
    let scenes = m.get("scenes").and_then(Value::as_array).cloned().unwrap_or_default();
    let transitions = m.get("transitions").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut start = 0u64;
    let mut items = Vec::new();
    for (i, s) in scenes.iter().enumerate() {
        let frames = s.get("frames").and_then(Value::as_u64).unwrap_or(0);
        let id = s.get("id").and_then(Value::as_str).unwrap_or("");
        if i > 0 {
            let prev = scenes[i - 1].get("id").and_then(Value::as_str).unwrap_or("");
            let overlap = transitions
                .iter()
                .find(|t| t.get("from").and_then(Value::as_str) == Some(prev) && t.get("to").and_then(Value::as_str) == Some(id))
                .and_then(|t| t.get("frames").and_then(Value::as_u64))
                .unwrap_or(0);
            start = start.saturating_sub(overlap);
        }
        items.push(json!({ "scene": id, "src": s.get("src"), "start_frame": start, "end_frame": start + frames, "frames": frames,
            "start_timecode": crate::context::timecode(start, fps as f64) }));
        start += frames;
    }
    json!({ "fps": fps, "total_frames": start, "duration_s": start as f64 / fps as f64, "scenes": items,
            "transitions": transitions, "audio": m.get("audio").cloned().unwrap_or(json!([])) })
}

/// Host trees a result or error may name: the workspace, the project, the project's state dir (previews, shadow,
/// blobs, homes, run) and the state root.
pub fn host_roots(workspace: &Path, project: &Path) -> Vec<PathBuf> {
    vec![workspace.to_path_buf(), project.to_path_buf(), crate::store::agent_dir(project), crate::store::state_root()]
}

pub async fn execute(ctx: &ToolCtx, name: &str, args: &Value) -> AResult<ToolOutput> {
    let roots = host_roots(&ctx.workspace, &ctx.project);
    let roots: Vec<&Path> = roots.iter().map(PathBuf::as_path).collect();
    match run_tool(ctx, name, args).await {
        Ok(mut o) => {
            // File content is the agent's data, returned byte for byte (never rewritten).
            let content = if name == "read_file" { o.result.as_object_mut().and_then(|m| m.remove("content")) } else { None };
            o.result = relativize(o.result, &roots);
            if let (Some(c), Some(m)) = (content, o.result.as_object_mut()) {
                m.insert("content".into(), c);
            }
            Ok(o)
        }
        Err(e) => Err(relativize_err(e, &roots)),
    }
}

/// [`relativize`] for an error: message, fix and details.
pub fn relativize_err(mut e: AgentError, roots: &[&Path]) -> AgentError {
    fn text(s: String, roots: &[&Path]) -> String {
        match relativize(Value::String(s.clone()), roots) {
            Value::String(x) => x,
            _ => s,
        }
    }
    e.message = text(e.message, roots);
    e.fix = e.fix.map(|f| text(f, roots));
    e.details = e.details.map(|d| relativize(d, roots));
    e
}

async fn run_tool(ctx: &ToolCtx, name: &str, args: &Value) -> AResult<ToolOutput> {
    let def = find(name).ok_or_else(|| AgentError::new(E_NOT_FOUND, format!("unknown tool {name}")))?;
    // review notes live in the real project (the shared implementation is notes_tools, also used by `mosio mcp`)
    if crate::notes_tools::is_notes_tool(name) {
        return crate::notes_tools::call(
            &ctx.core,
            &ctx.project,
            name,
            args,
            &crate::notes_tools::agent_author(&ctx.session_id),
            &ctx.cancel,
        )
        .await;
    }
    let to_project = match args.get("target").and_then(Value::as_str) {
        None | Some("workspace") => false,
        Some("project") => true,
        Some(_) => return Err(AgentError::new(E_INVALID_ARGUMENT, "target must be workspace or project")),
    };
    let dir: PathBuf = if to_project { ctx.project.clone() } else { ctx.workspace.clone() };
    let d = core::s(&dir);
    let timeout = Duration::from_secs(def.timeout_s);
    let boxes = args.get("include_boxes").and_then(Value::as_bool) == Some(true);
    // The real project is trusted; anything derived from the workspace runs jailed.
    let run = |a: Vec<String>| {
        let c = ctx.cancel.clone();
        let core = ctx.core.clone();
        let ws = (!to_project).then(|| ctx.workspace.clone());
        async move {
            match ws {
                Some(w) => core.run_ws(&w, &a, timeout, &c).await,
                None => core.run(&a, timeout, &c).await,
            }
        }
    };
    match name {
        "get_capabilities" => out(json!({
            "tools": registry().iter().map(|t| json!({ "name": t.name, "contract": t.contract(), "class": t.class, "core_command": t.core_command })).collect::<Vec<_>>(),
            "integrations": integrations(),
        })),
        "get_project" => {
            let m = manifest(&dir, !to_project)?;
            let t = core::tree(&dir)?;
            let head = core::head(&dir);
            let tree_id = core::tree_id(&t);
            let head_tree = core::head_tree(&dir);
            out(json!({ "target": if to_project { "project" } else { "workspace" }, "manifest": m,
                "head_revision": head, "head_tree": head_tree, "tree_id": tree_id, "uncommitted_changes": head_tree.as_deref() != Some(tree_id.as_str()),
                "base_revision": ctx.base_revision, "files": t.len(), "timeline": timeline(&m) }))
        }
        "inspect_project" => out(run(vec!["check".into(), d]).await?),
        "list_assets" => {
            let m = manifest(&dir, !to_project)?;
            let root = fsat::Root::open(&dir)?;
            let assets: Vec<Value> = m
                .get("assets")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(|a| match crate::snapshot::confine_rel(a, true) {
                    // Confined, by directory fd: a manifest or symlink cannot probe files outside the tree.
                    Ok(()) => {
                        let len = root.file_len(a);
                        json!({ "path": a, "exists": len.is_some(), "bytes": len })
                    }
                    Err(_) => json!({ "path": a, "exists": false, "error": "path outside the project" }),
                })
                .collect();
            out(json!({ "assets": assets, "libraries": m.get("libraries"), "shared": m.get("shared"), "audio": m.get("audio") }))
        }
        "inspect_scene" => {
            let scene = scene_arg(args)?.ok_or_else(|| AgentError::new(E_INVALID_ARGUMENT, "scene is required"))?;
            let v = run(vec!["ids".into(), d]).await?;
            let s = v
                .get("scenes")
                .and_then(Value::as_array)
                .and_then(|a| a.iter().find(|x| x.get("scene").and_then(Value::as_str) == Some(&scene)).cloned());
            let m = manifest(&dir, !to_project)?;
            let decl = m
                .get("scenes")
                .and_then(Value::as_array)
                .and_then(|a| a.iter().find(|x| x.get("id").and_then(Value::as_str) == Some(&scene)).cloned());
            match (s, decl) {
                (Some(s), Some(decl)) => out(json!({ "scene": decl, "elements": s, "errors": v.get("errors") })),
                _ => Err(AgentError::new(E_NOT_FOUND, format!("no scene {scene}"))),
            }
        }
        "get_timeline" => out(timeline(&manifest(&dir, !to_project)?)),
        "get_frame" => {
            let scene = scene_arg(args)?.ok_or_else(|| AgentError::new(E_INVALID_ARGUMENT, "scene is required"))?;
            let f = args.get("frame").and_then(Value::as_u64).ok_or_else(|| AgentError::new(E_INVALID_ARGUMENT, "frame is required"))?;
            check_frames(&manifest(&dir, !to_project)?, Some(&scene), &[f])?;
            let a = vec!["preview".into(), d, "--scene".into(), scene, "--frames".into(), f.to_string()];
            run_preview(ctx, to_project, "frame", a, timeout, boxes).await
        }
        "render_preview" => {
            let m = manifest(&dir, !to_project)?;
            let scene = scene_arg(args)?;
            if let Some(s) = &scene {
                scene_frames(&m, s)?;
            }
            let list: Vec<u64> =
                args.get("frames").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64).take(24).collect();
            check_frames(&m, scene.as_deref(), &list)?;
            let mut a = vec!["preview".into(), d];
            if let Some(s) = scene {
                a.extend(["--scene".into(), s]);
            }
            if !list.is_empty() {
                a.extend(["--frames".into(), list.iter().map(u64::to_string).collect::<Vec<_>>().join(",")]);
            }
            run_preview(ctx, to_project, "preview", a, timeout, boxes).await
        }
        "inspect_frame" => {
            let mut a = vec!["inspect".into(), d];
            if let Some(s) = scene_arg(args)? {
                scene_frames(&manifest(&dir, !to_project)?, &s)?;
                a.extend(["--scene".into(), s]);
            }
            run_preview(ctx, to_project, "inspect", a, timeout, boxes).await
        }
        "plan_render" => out(run(vec!["plan".into(), d]).await?),
        "list_revisions" => out(run(vec!["log".into(), d]).await?),
        "compare_revisions" => {
            let (f, t) = (arg_str(args, "from")?, arg_str(args, "to")?);
            if !valid_ident(f, 64) || !valid_ident(t, 64) || f.starts_with('-') || t.starts_with('-') {
                return Err(AgentError::new(E_INVALID_ARGUMENT, "invalid revision id"));
            }
            out(run(vec!["diff".into(), d, f.into(), t.into()]).await?)
        }
        "get_context" => out(serde_json::to_value(&ctx.context)?),
        "list_proposals" => out(json!({ "proposals": proposals::list(&ctx.project, Some(&ctx.session_id)).iter().map(|p| json!({
            "id": p.id, "title": p.title, "status": p.status, "digest": p.digest, "revision": p.revision,
            "applied_revision": p.applied_revision, "files": p.changes.iter().map(|c| json!({ "path": c.path, "kind": c.kind })).collect::<Vec<_>>(),
            "conflicts": p.conflicts.len(), "failure": p.failure, "updated_ms": p.updated_ms,
        })).collect::<Vec<_>>() })),
        "list_artifacts" => out(json!({ "artifacts": artifacts::list(&ctx.project, Some(&ctx.session_id)).iter().map(|a| {
            let mut s = a.summary();
            if let Some(o) = s.as_object_mut() {
                o.remove("data");
            }
            s
        }).collect::<Vec<_>>() })),
        "get_artifact" => {
            let a = artifacts::load(&ctx.project, arg_str(args, "id")?)?;
            if a.session_id != ctx.session_id {
                return Err(AgentError::new(E_NOT_FOUND, "no such artifact in this session"));
            }
            out(serde_json::to_value(a)?)
        }
        "get_job" => out(serde_json::to_value(ctx.jobs.get(arg_str(args, "job_id")?, &ctx.session_id)?)?),
        "cancel_render" => {
            out(serde_json::to_value(ctx.jobs.cancel_wait(arg_str(args, "job_id")?, &ctx.session_id, Duration::from_secs(10)).await?)?)
        }
        "propose_project_patch" => {
            let base = ctx.base.clone().ok_or_else(|| AgentError::new(E_UNSUPPORTED, "the session has no base snapshot yet"))?;
            let ops: Vec<EditOp> = serde_json::from_value(args.get("ops").cloned().unwrap_or(json!([])))
                .map_err(|e| AgentError::new(E_INVALID_ARGUMENT, format!("ops: {e}")))?;
            let p = proposals::create(
                &ctx.core,
                &ctx.project,
                &ctx.session_id,
                &ctx.workspace,
                &base,
                ops,
                arg_str(args, "title")?,
                args.get("rationale").and_then(Value::as_str).unwrap_or(""),
                &proposals::Intent::from_args(args)?.or(&ctx.intent),
            )
            .await?;
            let v = serde_json::to_value(&p)?;
            let files: Vec<Value> = p
                .changes
                .iter()
                .map(|c| json!({ "path": c.path, "kind": c.kind, "code_changed": c.code_changed, "flags": c.flags }))
                .collect();
            let mut result = json!({ "proposal_id": p.id, "digest": p.digest, "revision": p.revision, "status": p.status, "files": files,
                "ops_applied": p.ops.len(), "scenes": p.scenes, "excluded": p.excluded,
                "next": "tell the human the proposal id; they review and approve it in the Studio. Do not assume it is applied" });
            if args.get("include_diff").and_then(Value::as_bool) == Some(true) {
                result["diff"] = p.diff.clone();
                result["lines"] = json!(p.changes.iter().map(|c| (c.path.clone(), json!(c.residual))).collect::<serde_json::Map<_, _>>());
            }
            Ok(ToolOutput { result, events: vec![("proposal.created".into(), v)], ..Default::default() })
        }
        "create_revision" => {
            let msg = arg_str(args, "message")?;
            if msg.len() > 200 {
                return Err(AgentError::new(E_INVALID_ARGUMENT, "message longer than 200 characters"));
            }
            let mut argv = vec!["commit".into(), core::s(&ctx.workspace), "-m".into(), format!("checkpoint: {msg}")];
            argv.extend(proposals::Intent::from_args(args)?.or(&ctx.intent).args());
            out(ctx.core.run_ws(&ctx.workspace, &argv, timeout, &ctx.cancel).await?)
        }
        // Applied by the host as a detached transaction after the human approved its digest.
        "apply_project_patch" => Err(AgentError::new(E_UNSUPPORTED, "apply_project_patch runs in the host")),
        "create_artifact" => {
            let a = artifacts::create(
                &ctx.project,
                &ctx.session_id,
                arg_str(args, "kind")?,
                arg_str(args, "title")?,
                args.get("data").cloned().unwrap_or(Value::Null),
                "agent",
            )?;
            let s = a.summary();
            Ok(ToolOutput {
                result: json!({ "id": a.id, "version": 1, "status": a.status }),
                events: vec![("artifact.created".into(), s)],
                ..Default::default()
            })
        }
        "update_artifact" => {
            let id = arg_str(args, "id")?;
            if artifacts::load(&ctx.project, id)?.session_id != ctx.session_id {
                return Err(AgentError::new(E_NOT_FOUND, "no such artifact in this session"));
            }
            let base = args
                .get("base_version")
                .and_then(Value::as_u64)
                .ok_or_else(|| AgentError::new(E_INVALID_ARGUMENT, "base_version is required"))? as u32;
            let a = artifacts::update(
                &ctx.project,
                id,
                base,
                args.get("data").cloned().unwrap_or(Value::Null),
                "agent",
                args.get("note").and_then(Value::as_str).map(str::to_string),
            )?;
            let s = a.summary();
            Ok(ToolOutput {
                result: json!({ "id": a.id, "version": a.latest().version, "status": a.status }),
                events: vec![("artifact.updated".into(), s)],
                ..Default::default()
            })
        }
        "render_export" => {
            let preset = args.get("preset").and_then(Value::as_str).unwrap_or("default");
            if !valid_ident(preset, 64) || preset.starts_with('-') {
                return Err(AgentError::new(E_INVALID_ARGUMENT, "invalid preset"));
            }
            let (id, cancel) = ctx.jobs.start(&ctx.session_id, "render_export")?;
            let a = vec![
                "render".into(),
                d,
                "--preset".into(),
                preset.into(),
                "-m".into(),
                format!("render by agent session {}", ctx.session_id),
            ];
            let (core, jobs, jid, ws) = (ctx.core.clone(), ctx.jobs.clone(), id.clone(), (!to_project).then(|| ctx.workspace.clone()));
            let rendered = host_roots(&ctx.workspace, &ctx.project);
            tokio::spawn(async move {
                let r = match ws {
                    Some(w) => core.run_ws(&w, &a, timeout, &cancel).await,
                    None => core.run(&a, timeout, &cancel).await,
                };
                // The output is reported relative to the rendered tree (`out/…`), never as a host path.
                let roots: Vec<&Path> = rendered.iter().map(PathBuf::as_path).collect();
                jobs.finish(&jid, r.map(|v| relativize(v, &roots)).map_err(|e| relativize_err(e, &roots)));
            });
            out(json!({ "job_id": id, "status": "running", "next": "poll get_job; cancel with cancel_render" }))
        }
        "create_project" => {
            let r = authoring::create_project(&ctx.workspace, args)?;
            let events = r["files"].as_array().into_iter().flatten().map(|f| ("workspace.changed".to_string(), f.clone())).collect();
            Ok(ToolOutput { result: r, events, ..Default::default() })
        }
        "list_files" => out(authoring::list_files(&dir, args)?),
        "read_file" => out(authoring::read_file(&dir, to_project, args)?),
        "write_file" | "edit_file" => {
            let baseline = ctx.base.as_ref().map(|b| b.files.clone()).unwrap_or_default();
            let r = if name == "write_file" {
                authoring::write_file(&ctx.workspace, &baseline, args)?
            } else {
                authoring::edit_file(&ctx.workspace, &baseline, args)?
            };
            Ok(ToolOutput {
                events: vec![("workspace.changed".into(), json!({ "path": r["path"], "bytes": r["bytes"] }))],
                result: r,
                ..Default::default()
            })
        }
        _ => Err(AgentError::new(E_UNSUPPORTED, format!("tool {name} has no implementation"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_is_consistent() {
        let r = registry();
        let mut names: Vec<_> = r.iter().map(|t| t.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), r.len());
        for t in &r {
            assert_eq!(t.input_schema["type"], "object");
            assert!(t.mcp()["annotations"]["readOnlyHint"].is_boolean());
        }
        assert_eq!(find("apply_project_patch").unwrap().class, Class::WriteProject);
        assert_eq!(class_for("render_export", &json!({"target":"project"})).0, Class::WriteProject);
        assert!(!crate::permission::Policy::always_allowed(class_for("render_export", &json!({"target":"project"})).0));
        assert_ne!(class_for("render_export", &json!({"target":"project"})).1, class_for("render_export", &json!({})).1);
    }

    #[test]
    fn host_paths_never_leave_results_or_errors() {
        let roots =
            [Path::new("/st/projects/abc/workspaces/ses_1"), Path::new("/home/u/proj"), Path::new("/st/projects/abc"), Path::new("/st")];
        let v = relativize(
            json!({ "out": "/home/u/proj/out/a.mp4", "dir": "/st/projects/abc/workspaces/ses_1", "prev": "/st/projects/abc/previews/ses_1/p-1/s.png", "home": "/st/homes/x" }),
            &roots,
        );
        assert_eq!(v, json!({ "out": "out/a.mp4", "dir": ".", "prev": "previews/ses_1/p-1/s.png", "home": "homes/x" }));
        let e = relativize_err(
            AgentError::new(E_NOT_FOUND, "core failed: --out /st/projects/abc/previews/ses_1/x: /st/projects/abc/shadow: no")
                .fix("see /home/u/proj")
                .details(json!({ "path": "/st/projects/abc/workspaces/ses_1/scenes/a.html" })),
            &roots,
        );
        let all = serde_json::to_string(&e).unwrap();
        assert!(!all.contains("/st") && !all.contains("/home/u"), "{all}");
        assert!(all.contains("previews/ses_1/x") && all.contains("scenes/a.html"), "{all}");
    }

    #[test]
    fn timeline_overlaps_transitions() {
        let m = json!({"fps":30,"scenes":[{"id":"a","src":"a.html","frames":90},{"id":"b","src":"b.html","frames":60}],
                       "transitions":[{"from":"a","to":"b","kind":"crossfade","frames":15}]});
        let t = timeline(&m);
        assert_eq!(t["total_frames"], 135);
        assert_eq!(t["scenes"][1]["start_frame"], 75);
    }
}
