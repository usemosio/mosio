//! `run`: parse the command line, then dispatch the command and print its document.

use super::*;

/// What a dispatched command produced: a document to print, or an early exit (the command printed its own output).
pub(crate) enum Step {
    Value(Value),
    Exit(bool),
}

/// `--hub` on `mosio render`: what the alias says before it renders in the cloud.
const HUB_RETIRED_RENDER: &str = "--hub is retired; rendering in Mosio Cloud instead (mosio render --cloud). The video lands in your workspace's Video list and opens in Studio. --hub goes away in the next release.";
/// `mosio remote add` of a Hub URL and `mosio login --hub`.
pub(crate) const HUB_RETIRED_NOTICE: &str =
    "Hub remotes are retired; to put a render in your workspace use mosio render --share (render here) or --cloud (render in Mosio Cloud).";

pub(crate) fn run() -> Result<bool> {
    run_from(std::env::args_os().collect())
}

/// The project of a command the render daemon may run for its client (`daemon.rs`): a local `mosio render`.
pub(crate) fn daemon_project(argv: &[String]) -> Option<PathBuf> {
    match Cli::try_parse_from(argv).ok()?.cmd {
        Cmd::Render { project, hub: None, share: false, cloud: false, .. } => Some(project),
        _ => None,
    }
}

/// The project directory a command reads its files from (render, preview, Studio, ...), if it names one.
pub(crate) fn reads_project(cmd: &Cmd) -> Option<&PathBuf> {
    match cmd {
        Cmd::Render { project, .. }
        | Cmd::RenderAssemble { project, .. }
        | Cmd::Plan { project, .. }
        | Cmd::Inspect { project, .. }
        | Cmd::ReviewSheet { project, .. } => Some(project),
        Cmd::Frames(a) => Some(&a.project),
        Cmd::Studio(a) => a.project.as_ref(),
        Cmd::Preview { project, revision: None, .. } | Cmd::Stills { project, revision: None, .. } => Some(project),
        _ => None,
    }
}

/// [`run`] with the given arguments (the render daemon runs its client's command line).
pub(crate) fn run_from(args: Vec<std::ffi::OsString>) -> Result<bool> {
    // no command: show where to start (the grouped help) instead of a usage error
    if args.len() <= 1 {
        use std::io::Write;
        let _ = writeln!(std::io::stdout(), "{}", Cli::command().render_long_help());
        return Ok(true);
    }
    // a usage error is one JSON document like every other failure (help and version still print as text)
    let parsed = Cli::command().try_get_matches_from(args).and_then(|m| {
        mosio_telemetry::set_command(&command_path(&m));
        Cli::from_arg_matches(&m).map_err(|e| e.format(&mut Cli::command()))
    });
    let cli = match parsed {
        Ok(c) => c,
        Err(e) if e.use_stderr() => {
            let msg = e.render().to_string();
            let mut lines = msg.lines();
            let mut first = lines.next().unwrap_or("usage error").trim_start_matches("error: ").to_string();
            // "the following required arguments were not provided:" is no use without the arguments
            if first.ends_with(':') {
                let missing: Vec<&str> = lines.by_ref().map(str::trim).take_while(|l| !l.is_empty()).collect();
                first = format!("{first} {}", missing.join(", "));
            }
            let _ = print(&json!({
                "ok": false,
                "code": "E_USAGE",
                "error": format!("E_USAGE: {first}"),
                "fix": usage_fix(&msg),
                "usage": msg.trim_end(),
            }));
            std::process::exit(2);
        }
        Err(e) => e.exit(),
    };
    blender::set_trust_opt_in(cli.trust_blender);
    userns::set_flags(cli.sandbox, cli.no_sandbox);
    // a partial clone (`clone --lazy-media`) downloads the files a command is about to read
    if let Some(project) = reads_project(&cli.cmd) {
        sync::hydrate(project)?;
        normalize::auto(project)?;
    }
    if let Cmd::Check { paths, no_files: false } = &cli.cmd {
        for p in paths {
            let mut dirs = project::find_projects(p).unwrap_or_default();
            // scene files without a manifest are no project yet: fixing them is what makes them one
            if dirs.is_empty() && normalize::is_project(p) {
                dirs.push(p.clone());
            }
            for dir in dirs {
                sync::hydrate(&dir)?;
                normalize::auto(&dir)?;
            }
        }
    }
    let v = match dispatch(&cli)? {
        Step::Value(v) => v,
        Step::Exit(ok) => return Ok(ok),
    };
    let ok = v.get("ok").and_then(Value::as_bool).or_else(|| v.get("equal").and_then(Value::as_bool)).unwrap_or(true);
    print(&v)?;
    Ok(ok)
}

/// The first half of the commands, in their original order; anything else goes on to `dispatch_more`.
pub(crate) fn dispatch(cli: &Cli) -> Result<Step> {
    let v: Value = match &cli.cmd {
        Cmd::Doctor { mosio_home } => {
            let r = doctor::run(&lock_path(cli.lock.as_deref())?, mosio_home.clone())?;
            serde_json::to_value(&r)?
        }
        Cmd::Setup(a) => setup::run(a, cli.lock.as_deref())?,
        Cmd::Login(a) => {
            if a.hub.is_some() {
                eprintln!("W_HUB_RETIRED: {HUB_RETIRED_NOTICE}");
            }
            login::login(a)?
        }
        Cmd::Logout(a) => login::logout(a)?,
        Cmd::Whoami(a) => login::whoami(a)?,
        Cmd::Cloud(a) => cloud::run(a)?,
        Cmd::Mcp(a) => match &a.cmd {
            Some(mcp::McpCmd::Install(i)) => mcp::run_install(i, false)?,
            Some(mcp::McpCmd::Uninstall(i)) => mcp::run_install(i, true)?,
            None => mcp::serve(a.project.as_deref(), cli.lock.as_deref(), a.allow_new)?,
        },
        Cmd::Task(a) => return Ok(Step::Exit(task::run(a)? == 0)),
        // prints its own JSON (a service never returns): only the exit status is left to report
        #[cfg(target_os = "linux")]
        Cmd::Cloudrun(a) => return Ok(Step::Exit(cloudrun::run(a)? == 0)),
        Cmd::Studio(a) => studio::run(a, lock_path(cli.lock.as_deref()).ok().as_deref())?,
        Cmd::Fix { project } => normalize::fix_cmd(project)?,
        Cmd::Check { paths, no_files } => check_cmd(paths, *no_files, lock_path(cli.lock.as_deref()).ok().as_deref())?,
        Cmd::Ids { project, write } => {
            if *write {
                // `--write` edits scene files: same lock as every other mutation; the manifest is read under it
                revision::guarded(project, &revision::Base::default(), |_| compile::ids(&load(project)?, project, true))?
            } else {
                compile::ids(&load(project)?, project, false)?
            }
        }
        Cmd::TextRuns { project, id } => revision::text_runs(project, id)?,
        Cmd::Frames(a) => frames_cmd(&lock_path(cli.lock.as_deref())?, a)?,
        Cmd::Videos { project, op } => match op {
            VideosOp::List => videos::list(project)?,
            VideosOp::Resolve { video } => videos::resolve_cmd(project, video.as_deref())?,
            VideosOp::SetActive { id, expect } => videos::set_active(project, id, expect.as_deref())?,
            VideosOp::Duplicate { id, new_id, name, ratio, size, idempotency_key, base } => {
                let d = videos::Dup {
                    from: id.clone(),
                    new_id: new_id.clone(),
                    name: name.clone(),
                    size: size.as_deref().map(videos::parse_size).transpose()?,
                    ratio: ratio.as_deref().map(videos::parse_ratio).transpose()?,
                };
                let mut meta = base.meta()?;
                meta.idempotency_key = idempotency_key.clone();
                videos::duplicate(project, &d, &base.base(), meta)?
            }
        },
        Cmd::Plan { project, v, r } if videos::load(project, v.video.as_deref())?.0.is_hybrid() => {
            // same Env as `render` (Blender render keys included), so plan and render agree on scene keys
            let (p, sel) = videos::load(project, v.video.as_deref())?;
            let o = opts(r, false, false)?;
            let (env, renders) = blender::project_env(&lock_path(cli.lock.as_deref())?, &p, project, o.render_quality, false, None)?;
            let mut v = hybrid::plan_json(&p, project, &env, &o)?;
            if !p.renders.is_empty() {
                v["renders"] = json!(renders);
            }
            v["video"] = sel.json(&p);
            v
        }
        Cmd::Cache { op: CacheOp::Explain { project, scene, v, r } } => {
            let (p, sel) = videos::load(project, v.video.as_deref())?;
            anyhow::ensure!(
                !p.is_hybrid(),
                "E_UNSUPPORTED: cache explain covers Chromium scene projects; use mosio media plan for media projects"
            );
            let mut o = opts(r, false, true)?;
            o.last_render = sel.state_path();
            let (env, _) = blender::project_env(&lock_path(cli.lock.as_deref())?, &p, project, o.render_quality, false, None)?;
            let cache = cache::Cache::open_project(project)?;
            let plan = export::plan(&p, project, &env, Some(&cache), &o)?;
            if let Some(id) = scene {
                anyhow::ensure!(p.scenes.iter().any(|s| &s.id == id), "E_SCENE: no scene '{id}'");
            }
            let mut out = export::explain_keys(&plan, scene.as_deref());
            out["video"] = sel.json(&p);
            out
        }
        Cmd::Plan { project, v, r } => {
            let (p, sel) = videos::load(project, v.video.as_deref())?;
            let mut o = opts(r, false, true)?;
            o.last_render = sel.state_path();
            // the capture `mosio render` would use with the same flags (its default quality, png for alpha), so the plan
            // names the units that render would reuse
            if r.capture.is_none() && r.quality.is_none() {
                super::render_quality::apply_quality(&mut o, render_quality_default()?)?;
            }
            o.capture = super::render_path::decide(&o.capture, p.background == "transparent", false).capture;
            let (env, renders) = blender::project_env(&lock_path(cli.lock.as_deref())?, &p, project, o.render_quality, false, None)?;
            let cache = cache::Cache::open_project(project)?;
            let plan = export::plan(&p, project, &env, Some(&cache), &o)?;
            // a unit not cached as a whole may hold pieces an interrupted render stored: render takes those too
            let partial: Vec<(u32, usize)> = plan
                .segments
                .iter()
                .map(|s| if s.status == "miss" { export::cached_piece_frames(&cache, &plan, s) } else { (0, 0) })
                .collect();
            let miss = plan.segments.iter().filter(|s| s.status == "miss").count();
            let frames: u64 =
                plan.segments.iter().zip(&partial).filter(|(s, _)| s.status == "miss").map(|(s, pf)| (s.frames - pf.0) as u64).sum();
            json!({
                "ok": true,
                "total_frames": plan.total_frames,
                "frames_to_render": frames,
                "frames_cached": plan.total_frames - frames,
                "units_cached": plan.segments.len() - miss,
                "units_to_render": miss,
                "capture": o.capture,
                "units": plan.segments.iter().zip(&partial).map(|(s, &(pf, pn))| {
                    let mut u = json!({ "id": s.id, "status": s.status, "frames": s.frames, "reason": s.reason });
                    if pf > 0 {
                        // pieces an interrupted render stored: rendering resumes after them
                        u["frames_cached"] = json!(pf);
                        u["pieces_cached"] = json!(pn);
                        u["reason"] = json!(format!("{}; {pf} of {} frames cached from an interrupted render", s.reason, s.frames));
                    }
                    u
                }).collect::<Vec<_>>(),
                "opaque_scenes": plan.deps.values().filter(|d| d.opaque()).map(|d| d.scene.clone()).collect::<Vec<_>>(),
                "renders": renders,
                "video": sel.json(&p),
                "warnings": p.unknown_fields.keys().map(|k| json!({ "code": "W_UNKNOWN_FIELD",
                    "message": format!("mosio.json field '{k}' is not known to this engine and was ignored") }))
                    .chain(sel.warnings.iter().cloned()).collect::<Vec<_>>(),
            })
        }
        Cmd::Render { project, hub: Some(_), hub_final, hub_timeout, title, new_video, out, progress, split, .. } => {
            let jsonl = progress.is_some();
            let notice = HUB_RETIRED_RENDER;
            match jsonl {
                true => eprintln!("{}", json!({ "event": "warning", "code": "W_HUB_RETIRED", "message": notice })),
                false => eprintln!("W_HUB_RETIRED: {notice}"),
            }
            anyhow::ensure!(
                split.plan.is_none() && split.part.is_none() && split.start.is_none() && split.end.is_none(),
                "E_SPLIT_ARGS: --cloud renders in Mosio Cloud (it splits there); leave out --plan, --part, --start and --end"
            );
            let session = share::Session::open()?;
            let mut o = share::Opts::new(title.clone(), *new_video, !*hub_final, jsonl);
            o.timeout = std::time::Duration::from_secs(*hub_timeout * 60);
            o.out = out.clone();
            share::run_cloud(&session, project, &o)?
        }
        Cmd::Render { project, cloud: true, draft, title, new_video, timeout, out, progress, split, force, .. } => {
            anyhow::ensure!(
                split.plan.is_none() && split.part.is_none() && split.start.is_none() && split.end.is_none(),
                "E_SPLIT_ARGS: --cloud renders in Mosio Cloud (it splits there); leave out --plan, --part, --start and --end"
            );
            let session = share::Session::open()?;
            let mut o = share::Opts::new(title.clone(), *new_video, *draft, progress.is_some());
            o.timeout = std::time::Duration::from_secs(*timeout * 60);
            o.out = out.clone();
            o.force = *force;
            share::run_cloud(&session, project, &o)?
        }
        Cmd::Render {
            project,
            out,
            no_cache,
            fresh,
            no_canary,
            message,
            progress,
            v,
            base,
            r,
            engine,
            split,
            draft,
            share,
            title,
            new_video,
            force,
            ..
        } => {
            let share_opts = || {
                let mut o = share::Opts::new(title.clone(), *new_video, *draft || r.preset == encode::DRAFT, progress.is_some());
                o.force = *force;
                o
            };
            // --share: the login, and newer edits in Studio, are checked before anything is rendered
            let session = if *share {
                anyhow::ensure!(
                    split.plan.is_none() && split.part.is_none() && split.start.is_none() && split.end.is_none(),
                    "E_SPLIT_ARGS: --share needs a whole video; leave out --plan, --part, --start and --end"
                );
                let session = share::Session::open()?;
                share::guard(&session, project, &share_opts())?;
                Some(session)
            } else {
                None
            };
            let drafted;
            let r = if *draft {
                drafted = RenderArgs { preset: encode::DRAFT.into(), ..r.clone() };
                &drafted
            } else {
                r
            };
            let sink = progress.is_some().then(ProgressSink::start);
            let emit = sink.as_ref().map(ProgressSink::emitter);
            // macOS: caffeinate for the length of the render, and Low Power Mode said up front (empty elsewhere)
            let power = crate::platform::macos_power::RenderPower::start();
            if let Some((code, message)) = power.start_warning() {
                match &emit {
                    Some(e) => (e.0)(json!({ "event": "warning", "code": code, "message": message })),
                    None => eprintln!("{code}: {message}"),
                }
            }
            let res = render_cmd(
                cli.lock.as_deref(),
                project,
                out.as_deref(),
                (*no_cache, *fresh),
                *no_canary,
                message,
                base,
                v.video.as_deref(),
                r,
                *engine,
                split,
                emit.clone(),
            )
            .map(|mut v| {
                // a draft is marked as one in the result (render.json), so it is never mistaken for the final
                if *draft {
                    v["draft"] = json!(true);
                }
                power.annotate(&mut v);
                v
            });
            if let Some(e) = &emit {
                match &res {
                    // every outcome ends the stream, including failures before rendering started
                    Ok(v) => (e.0)(json!({ "event": "done", "output": v["output"], "frames_rendered": v["frames_rendered"] })),
                    Err(err) => {
                        let mut code = render::error_code(err).unwrap_or_else(|| "E_INTERNAL".into());
                        if lifecycle::global().is_cancelled() {
                            code = "E_CANCELLED".into();
                        }
                        (e.0)(json!({ "event": if code == "E_CANCELLED" { "cancelled" } else { "failed" }, "code": code }));
                    }
                }
            }
            drop(emit);
            drop(power);
            if let Some(s) = sink {
                s.finish();
            }
            let v = res?;
            match session {
                Some(session) => share::run_share(&session, project, v, &share_opts())?,
                None => v,
            }
        }
        Cmd::RenderAssemble { project, plan, out, cache_dir, v, parts } => {
            anyhow::ensure!(project.join("mosio.json").is_file(), "E_NOT_A_PROJECT: {} has no mosio.json", project.display());
            sync::hydrate(project)?;
            let (p, sel) = videos::load(project, v.video.as_deref())?;
            let file = parts::read_plan(plan)?;
            let preset = encode::OutputPreset::from_project(&p.output, &file.preset_name, p.fps_int())?;
            let out = match out.clone() {
                Some(o) => o,
                None => sel.out_file(project, &p.name, &format!(".{}", preset.container()))?,
            };
            let cache = cache_dir.as_deref().map(cache::Cache::open).transpose()?;
            let mut v = parts::assemble(&p, project, &file, parts, &out, cache.as_ref(), lifecycle::global())?;
            v["video"] = sel.json(&p);
            v
        }
        Cmd::Edit { project, base, op: EditOp::WriteFile { path, message } } => {
            // the content is read before the lock is taken; a missing base is refused before anything is read or written
            anyhow::ensure!(
                base.base_tree.is_some() || base.base_rev.is_some(),
                "E_BASE_REQUIRED: write-file needs --base-tree or --base-rev (read the file and its tree token, then retry)"
            );
            let bytes = editfile::read_stdin()?;
            editfile::run(project, path, &bytes, message, &base.base(), &base.meta()?)?
        }
        Cmd::Edit { project, base, op: op @ (EditOp::SceneMove { .. } | EditOp::SceneRetime { .. } | EditOp::SceneMeta { .. }) } => {
            let sop = match op {
                EditOp::SceneMove { scene, index } => scene_edit::Op::Move { scene: scene.clone(), index: *index },
                EditOp::SceneRetime { scene, duration } => scene_edit::Op::Retime { scene: scene.clone(), duration: duration.clone() },
                EditOp::SceneMeta { scene, title, role } => {
                    scene_edit::Op::Meta { scene: scene.clone(), title: title.clone(), role: role.clone() }
                }
                _ => unreachable!("matched above"),
            };
            scene_edit::run(project, &sop, &base.base(), &base.meta()?)?
        }
        Cmd::Edit { project, base, op: EditOp::TimePoint { scene, label, value } } => {
            timing::run(project, scene, label, value, &base.base(), &base.meta()?)?
        }
        Cmd::Scene { op: SceneOp::Times { project, scene, r } } => {
            scene_times_cmd(&lock_path(cli.lock.as_deref())?, project, scene.as_deref(), r)?
        }
        Cmd::Edit { project, base, op } => {
            let author = base.meta()?.author;
            let (r, tree) = revision::guarded(project, &base.base(), |_| {
                let (r, op) = match op {
                    EditOp::Text { id, text, runs } => {
                        let parsed: Option<Vec<String>> = runs
                            .as_deref()
                            .map(|r| serde_json::from_str(r).context("E_EDIT_TEXT: --runs must be a JSON array of strings"))
                            .transpose()?;
                        anyhow::ensure!(text.is_some() != parsed.is_some(), "E_EDIT_TEXT: give either TEXT or --runs");
                        let r = revision::edit_text_with(project, id, text.as_deref(), parsed.as_deref())?;
                        (r, json!({ "op": "text", "id": id, "to": parsed.map_or_else(|| json!(text), |p| json!(p)) }))
                    }
                    EditOp::Style { id, prop, value } => {
                        (revision::edit_style(project, id, prop, value)?, json!({ "op": "style", "id": id, "prop": prop, "to": value }))
                    }
                    EditOp::Asset { asset, file } => (revision::edit_asset(project, asset, file)?, json!({ "op": "asset", "path": asset })),
                    EditOp::WriteFile { .. }
                    | EditOp::SceneMove { .. }
                    | EditOp::SceneRetime { .. }
                    | EditOp::SceneMeta { .. }
                    | EditOp::TimePoint { .. } => {
                        unreachable!("handled above")
                    }
                    EditOp::Transform3d { scene, id, prop, value } => {
                        let v = if value == "reset" { None } else { Some(overrides3d::parse_vec(value)?) };
                        (
                            overrides3d::edit(project, scene, id, prop, v)?,
                            json!({ "op": "transform3d", "scene": scene, "id": id, "prop": prop, "to": value }),
                        )
                    }
                };
                // recorded in the next revision's `ops` (informational; the identity is the content)
                let mut op = op;
                if let Some(a) = &author {
                    op["author"] = json!(a);
                }
                revision::note_op(project, op)?;
                Ok((r, revision::tree_token(project)?))
            })?;
            json!({ "ok": true, "edited": r, "tree": tree, "next": "mosio plan, then mosio render" })
        }
        Cmd::Commit { project, message, base, idempotency_key, prompt, model } => {
            commit_cmd(project, message, base, idempotency_key.as_deref(), prompt, model.as_deref())?
        }
        Cmd::Log { project, take } => log_cmd(project, take.as_deref())?,
        Cmd::Status { project } => revision::Store::open(project)?.status()?,
        Cmd::Migrate { project, quarantine: Some(id), .. } => revision::quarantine(project, id)?,
        Cmd::Migrate { project, dry_run, base, .. } => migrate_cmd(project, *dry_run, &base.base())?,
        Cmd::Init { project, name, width, height, fps, seconds, no_agents_md } => {
            init_cmd(project, name.as_deref(), *width, *height, *fps, *seconds, !*no_agents_md)?
        }
        Cmd::Diff { project, from, to } => {
            let st = revision::Store::open(project)?;
            let b = match to {
                Some(t) => st.load(t)?,
                None => revision::guarded(project, &revision::Base::default(), |st| st.commit("diff snapshot"))?.0,
            };
            let a = match from {
                Some(f) => st.load(f)?,
                None => st.load(b.parent().context("E_REVISION: no parent revision to diff against")?)?,
            };
            revision::diff(&st, &a, &b)
        }
        Cmd::Rollback { project, rev, base } => {
            let meta = base.meta()?;
            let ((r, snapshot), head) = revision::guarded(project, &base.base(), |st| Ok((st.rollback(rev, &meta)?, st.head())))?;
            json!({ "ok": true, "restored": rev, "head": head, "tree": r.token, "snapshot": snapshot,
                    "next": "mosio plan (expect every unit to be a hit), then mosio render" })
        }
        Cmd::Merge { project, target, dry_run, resolve, message, base } => {
            let meta = base.meta()?;
            let run = |st: &revision::Store| merge::merge_into_current(st, target, *dry_run, resolve.clone(), message.as_deref(), &meta);
            if *dry_run {
                // read-only: no lock, and no migration of an old store
                run(&revision::Store::open(project)?)?
            } else {
                revision::guarded(project, &base.base(), run)?
            }
        }
        Cmd::MergeFile { path, base, ours, theirs, out, resolve } => merge_file_cmd(path, base, ours, theirs, out, resolve)?,
        Cmd::Take { cmd } => take_cmd(cmd)?,
        Cmd::Tag { cmd } => match cmd {
            TagCmd::Add { project, name, rev, base } => {
                revision::guarded(project, &base.base(), |st| takes::tag_add(st, name, rev.as_deref()))?
            }
            TagCmd::List { project } => takes::tag_list(&revision::Store::open(project)?),
            TagCmd::Delete { project, name, base } => revision::guarded(project, &base.base(), |st| takes::tag_delete(st, name))?,
        },
        Cmd::Undo { project, take, base } => {
            let meta = base.meta()?;
            revision::guarded(project, &base.base(), |st| takes::undo(st, take.as_deref(), &meta))?
        }
        Cmd::Reflog { project, name, limit } => takes::reflog(&revision::Store::open(project)?, name.as_deref(), *limit)?,
        Cmd::Git { cmd } => {
            let (v, json) = match cmd {
                GitCmd::Export { project, dir, refs, media, inline_cap, author_map, json } => {
                    let media = git_bridge::Media::parse(media)?;
                    let o = git_bridge::ExportOpts { refs: refs.clone(), media, inline_cap: *inline_cap, author_map: author_map.clone() };
                    (git_bridge::export(project, dir, &o)?, *json)
                }
                GitCmd::Import { project, repo, json } => (git_bridge::import(project, repo)?, *json),
            };
            if !json {
                print!("{}", git_bridge::text(&v));
                return Ok(Step::Exit(true));
            }
            v
        }
        _ => return dispatch_more(cli),
    };
    Ok(Step::Value(v))
}

/// The next step after a usage error: the help of the command that was mistyped, when clap printed its usage line.
fn usage_fix(msg: &str) -> String {
    let usage = msg.lines().find_map(|l| l.strip_prefix("Usage: "));
    match usage.map(|u| u.split_whitespace().filter(|w| !w.starts_with('[') && !w.starts_with('<')).collect::<Vec<_>>()) {
        Some(words) if words.len() > 1 => format!("run `{} --help` for its arguments and examples", words.join(" ")),
        _ => "run `mosio --help` to see the commands".into(),
    }
}

fn commit_cmd(
    project: &Path,
    message: &str,
    base: &BaseArgs,
    idempotency_key: Option<&str>,
    prompt: &[String],
    model: Option<&str>,
) -> Result<Value> {
    let mut meta = base.meta()?;
    meta.prompt = prompt.to_vec();
    meta.model = model.map(str::to_string);
    meta.idempotency_key = idempotency_key.map(str::to_string);
    let fingerprint = revision::request_fingerprint(message, meta.author.as_ref(), &base.base());
    meta.request_fingerprint = idempotency_key.map(|_| fingerprint.clone());
    let key = idempotency_key.map(|k| (k, fingerprint.as_str()));
    Ok(match revision::guarded_with(project, &base.base(), key, |st| st.commit_with(message, &meta))? {
        revision::Guarded::Ran((rev, created)) => {
            json!({ "ok": true, "revision": rev.id, "parents": rev.parents, "tree": rev.token,
            "created": created, "files": rev.files.len() })
        }
        revision::Guarded::Replayed(rev) => json!({ "ok": true, "revision": rev.id, "parents": rev.parents, "tree": rev.token,
            "created": false, "replayed": true, "files": rev.files.len() }),
    })
}

fn log_cmd(project: &Path, take: Option<&str>) -> Result<Value> {
    let st = revision::Store::open(project)?;
    let revisions = match take {
        Some(t) => st.log_of_take(t)?,
        None => st.log(),
    };
    Ok(json!({ "ok": true, "head": st.head(), "tree": revision::tree_token(project)?, "revisions": revisions }))
}

/// The commands the Studio host runs inside its own process instead of spawning `mosio` for them: the ones that only
/// read or write one project's files (`log`, `commit`, and the notes commands that start no browser). The same functions
/// the CLI dispatch above calls, on the same parsed arguments, so the document and the error are the CLI's.
/// `None` for anything else, or when the arguments do not parse (the CLI then answers with its own usage error).
pub(crate) fn run_in_process(argv: &[String]) -> Option<Result<Value>> {
    let cli = Cli::try_parse_from(std::iter::once("mosio").chain(argv.iter().map(String::as_str))).ok()?;
    match &cli.cmd {
        Cmd::Log { project, take } => Some(log_cmd(project, take.as_deref())),
        Cmd::Commit { project, message, base, idempotency_key, prompt, model } => {
            Some(commit_cmd(project, message, base, idempotency_key.as_deref(), prompt, model.as_deref()))
        }
        Cmd::Notes { cmd } if notes::is_local(cmd) => Some(notes::run_local(cmd)),
        _ => None,
    }
}

/// Runs one command line (the arguments after `mosio`) in this process and returns its document instead of printing it:
/// what `mosio task` uses for the engine's own commands (`import-hyperframes`, `check`, `stills`, `inspect`, `render`),
/// so no child process is started. A usage error is an `Err`; a command that prints its own output is refused.
pub(crate) fn run_argv(argv: &[String]) -> Result<Value> {
    let cli = Cli::try_parse_from(std::iter::once("mosio").chain(argv.iter().map(String::as_str)))
        .map_err(|e| anyhow::anyhow!("E_USAGE: {}", e.render().to_string().lines().next().unwrap_or("usage error")))?;
    match dispatch(&cli)? {
        Step::Value(v) => Ok(v),
        Step::Exit(_) => anyhow::bail!("E_USAGE: {} prints its own output", argv.first().map_or("", String::as_str)),
    }
}
