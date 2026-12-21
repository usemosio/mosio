//! init, migrate, check, caps, renders, 3D assets and the registry search/add/remove commands.

use super::*;

/// Where `mosio init` puts the Inter it copies into a new project.
const INIT_FONT: &str = "assets/fonts/InterVariable.ttf";

/// The project stylesheet `mosio init` writes and links from the scene. `mosio kit use` puts the Kit's theme block into it.
const INIT_BASE_CSS: &str = "shared/base.css";
/// Neutral until a Kit is used: the scene's `var(--latar, ...)` fallbacks are its own colours.
const INIT_BASE_CSS_TEXT: &str = "/* The project's shared styles. `mosio kit use NAME` writes the Kit's theme (--latar, --utama, --teks, --font-judul, ...)\n   into this file; the scenes link it and read those variables, with their own colours as the fallback. */\n";

/// The Inter variable font `mosio setup` downloaded into `$MOSIO_HOME/fonts`, else the Debian package's copy.
fn inter_font() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("MOSIO_HOME").map(|h| Path::new(&h).join("fonts/InterVariable.ttf"));
    home.into_iter()
        .chain(["/usr/share/fonts/truetype/inter/InterVariable.ttf", "/usr/share/fonts/opentype/inter/InterVariable.ttf"].map(Into::into))
        .find(|p| p.is_file())
}

/// `mosio init`: a new format-1 project with one scene, valid for `mosio check`, recorded as the first revision.
/// Refuses a directory that already holds a project.
pub(crate) fn init_cmd(dir: &Path, name: Option<&str>, width: u32, height: u32, fps: u32, seconds: u32, agents_md: bool) -> Result<Value> {
    anyhow::ensure!(!dir.join("mosio.json").exists(), "E_PROJECT_EXISTS: {} already holds a mosio.json", dir.display());
    let name =
        name.map(String::from).or_else(|| dir.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_else(|| "project".into());
    // the pinned Inter (`mosio setup` downloads it into $MOSIO_HOME/fonts) travels with the project, so the title looks the
    // same on every machine; without it the scene asks for an installed Inter
    let inter = inter_font();
    let assets: Vec<&str> = inter.iter().map(|_| INIT_FONT).collect();
    let manifest = json!({
        "mosio": 1, "name": name, "width": width, "height": height, "fps": fps, "seed": 1, "background": "#0b0b0f",
        "libraries": [], "shared": [INIT_BASE_CSS], "assets": assets,
        "scenes": [{ "id": "main", "src": "scenes/main.html", "frames": fps.saturating_mul(seconds).max(1) }],
        "transitions": [], "audio": []
    });
    let text = serde_json::to_string_pretty(&manifest)? + "\n";
    project::Project::parse_checked(&text, dir).context("E_INIT: the generated manifest is invalid (check width, height and fps)")?;
    let scene = format!(
        "<!doctype html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<link rel=\"stylesheet\" href=\"/{INIT_BASE_CSS}\">\n<style>\n{}  html, body {{ margin: 0; width: {width}px; height: {height}px; background: var(--latar, #0b0b0f); overflow: hidden; }}\n  h1 {{ position: absolute; left: 8%; top: 40%; margin: 0; font: 700 {}px var(--font-judul, \"Inter\", sans-serif); color: var(--teks, #f5f5f7); }}\n</style>\n</head>\n<body>\n  <h1 data-mosio-id=\"main/title\">{}</h1>\n</body>\n</html>\n",
        if inter.is_some() {
            format!("  @font-face {{ font-family: \"Inter\"; font-weight: 100 900; src: url(\"/{INIT_FONT}\") format(\"truetype\"); }}\n")
        } else {
            String::new()
        },
        height / 10,
        name.replace('&', "&amp;").replace('<', "&lt;")
    );
    // an unusable AGENTS.md (markers that do not pair up) refuses before anything is written
    if agents_md {
        agents_md::plan(dir)?;
    }
    std::fs::create_dir_all(dir.join("scenes"))?;
    if let Some(src) = &inter {
        std::fs::create_dir_all(dir.join("assets/fonts"))?;
        revision::atomic_write(dir, &dir.join(INIT_FONT), &std::fs::read(src)?)?;
    }
    std::fs::create_dir_all(dir.join("shared"))?;
    revision::atomic_write(dir, &dir.join(INIT_BASE_CSS), INIT_BASE_CSS_TEXT.as_bytes())?;
    revision::atomic_write(dir, &dir.join("scenes/main.html"), scene.as_bytes())?;
    revision::atomic_write(dir, &dir.join("mosio.json"), text.as_bytes())?;
    // before the first revision, so the instructions are part of it and the new project starts clean
    let agents = if agents_md { Some(agents_md::apply(dir)?) } else { None };
    let rev = revision::guarded(dir, &revision::Base::default(), |st| Ok(st.commit("init")?.0))?;
    Ok(json!({ "ok": true, "project": dir, "format": 1, "revision": rev.id, "tree": rev.token, "agents": agents,
               "next": "mosio registry search \"<topic>\" --type recipe (skip if the person gave a style); then edit scenes/main.html, mosio check and mosio render" }))
}

/// `mosio migrate`: format 0 -> 1. The only change is the version number, made in place in the text (so formatting
/// and key order stay as the author wrote them); the result must parse to the same document apart from `"mosio"` and
/// validate as format 1.
pub(crate) fn migrate_cmd(project: &Path, dry_run: bool, base: &revision::Base) -> Result<Value> {
    let path = project.join("mosio.json");
    let text = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let Some(after) = project::migrate_text(&text)? else {
        return Ok(json!({ "ok": true, "migrated": false, "format": 1, "message": "already format 1" }));
    };
    project::Project::parse_checked(&after, project).context("E_MIGRATE: the migrated manifest is not valid format 1")?;
    let changes: Vec<Value> = text
        .lines()
        .zip(after.lines())
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .map(|(i, (a, b))| json!({ "line": i + 1, "from": a, "to": b }))
        .collect();
    if dry_run {
        return Ok(json!({ "ok": true, "migrated": false, "dry_run": true, "from": 0, "to": 1, "changes": changes }));
    }
    let rev = revision::guarded(project, base, |st| {
        // re-read under the lock: the base check above protects against a concurrent change, this against a race
        let now = std::fs::read_to_string(&path)?;
        anyhow::ensure!(now == text, "E_REVISION_CONFLICT: mosio.json changed while migrating; run migrate again");
        // uncommitted work is recorded on its own first, so the migrate revision holds only the version change
        if st.status()?["dirty"] == true {
            st.commit("before migrate format 0 to 1")?;
        }
        revision::atomic_write(project, &path, after.as_bytes())?;
        Ok(st.commit("migrate format 0 to 1")?.0)
    })?;
    Ok(json!({ "ok": true, "migrated": true, "from": 0, "to": 1, "changes": changes, "revision": rev.id,
               "next": "mosio check (format 1 fields are now available)" }))
}

pub(crate) fn check_cmd(paths: &[PathBuf], no_files: bool, lock: Option<&Path>) -> Result<Value> {
    let mut reports = Vec::new();
    for p in paths {
        let dirs = project::find_projects(p)?;
        // a folder with no project in it is not a clean check: `mosio check .` in the wrong folder must not say ok
        anyhow::ensure!(
            !dirs.is_empty(),
            "E_NOT_A_PROJECT: {} has no mosio.json, in it or in its subfolders (mosio init creates a project)",
            p.display()
        );
        for dir in dirs {
            match project::Project::load(&dir) {
                Ok(proj) => {
                    let mut r = proj.check(&dir, !no_files);
                    r.warnings.extend(regns::lock_issues(&dir));
                    r.warnings.extend(crate::normalize::take_pending(&dir));
                    // known before a render starts: a near-MAX_PATH output
                    r.warnings.extend(crate::lifecycle::long_path_issue(
                        &dir.join("out").join(format!("{}.frames.json", crate::videos::file_stem(&proj.name))),
                    ));
                    if !no_files {
                        // the library store is outside the project; a manifest-only check (--no-files) leaves it alone
                        r.errors.extend(crate::libstore::check_issues(&proj.libraries, lock));
                        r.errors.extend(overrides3d::check_issues(&proj, &dir));
                        r.errors.extend(placeholder::issues(&dir));
                        let (e, w) = bscene::check_issues(&proj, &dir);
                        r.errors.extend(e);
                        r.warnings.extend(w);
                    }
                    let mut v = json!({});
                    if !no_files {
                        match compile::all_deps(&proj, &dir) {
                            Ok(deps) => {
                                let (e, w) = compile::dep_issues(&proj, &deps);
                                r.errors.extend(e);
                                r.warnings.extend(w);
                                r.warnings.extend(lint::scene_issues(&proj, &dir, &deps));
                                // host-aware hint, only for a three.js project on the CPU baseline (no probe otherwise)
                                if caps::three_on_swiftshader(&proj) {
                                    r.warnings.extend(caps::webgl_hint(&proj, caps::gpu_identity().as_deref()));
                                }
                                v = json!(deps.values().map(|d| json!({ "scene": d.scene, "reads": d.reads, "libraries": d.libraries, "opaque": d.opaque_reasons })).collect::<Vec<_>>());
                            }
                            Err(e) => r.errors.push(project::Issue {
                                code: "E_SCENE_READ",
                                message: format!("{e:#}"),
                                fix: "fix the scene file".into(),
                            }),
                        }
                    }
                    let mut j = serde_json::to_value(&r)?;
                    j["deps"] = v;
                    reports.push(j);
                }
                Err(e) => {
                    // a typed cause (E_FORMAT_VERSION, E_FPS_AMBIGUOUS, ...) keeps its code
                    let cause = e.root_cause().to_string();
                    let code = cause
                        .split(':')
                        .next()
                        .filter(|c| c.starts_with("E_") && c.chars().all(|ch| ch.is_ascii_uppercase() || ch == '_'))
                        .unwrap_or("E_MANIFEST");
                    reports
                        .push(json!({ "project": dir, "errors": [{ "code": code, "message": format!("{e:#}"), "fix": "fix mosio.json" }] }))
                }
            }
        }
    }
    let errors: usize = reports.iter().map(|r| r["errors"].as_array().map_or(0, |a| a.len())).sum();
    Ok(json!({ "ok": errors == 0, "projects": reports.len(), "errors": errors, "reports": reports }))
}

pub(crate) fn caps_cmd(lock: &Path, project: Option<&Path>, render_test: bool, no_webgpu: bool, gpu_profiles: bool) -> Result<Value> {
    let env = render::Env::from_lock(lock)?;
    let mut chromium = serde_json::Map::new();
    chromium.insert("baseline".into(), caps::probe_chromium(&env, &[]).unwrap_or_else(|e| json!({ "error": format!("{e:#}") })));
    if !no_webgpu {
        let flags = render::profile_flags(&serde_json::from_value(json!({
            "mosio": 0, "name": "caps", "width": 2, "height": 2, "fps": 30, "scenes": [],
            "renderer": { "webgpu": "swiftshader" }
        }))?);
        chromium.insert(
            "webgpu-swiftshader".into(),
            caps::probe_chromium(&env, &flags).unwrap_or_else(|e| json!({ "error": format!("{e:#}") })),
        );
    }
    // GPU renderer profiles: probed on a GPU host (or on request), each with whether it would render in software
    let host = caps::host();
    let gpu_probe = gpu_profiles || caps::gpu_identity().is_some();
    if gpu_probe {
        chromium.extend(caps::probe_gpu_profiles(&env));
    }
    let blender = match blender::discover(lock) {
        Ok(info) => {
            let probe = blender::probe(&info, render_test).unwrap_or_else(|e| json!({ "error": format!("{e:#}") }));
            json!({ "available": true, "info": info, "probe": probe })
        }
        Err(e) => json!({ "available": false, "error": format!("{e:#}") }),
    };
    let mut v = json!({
        "ok": true, "host": host, "chromium": chromium, "blender": blender, "gpu_profiles_probed": gpu_probe,
        "renderer_fingerprint": env.fingerprint,
    });
    // the WebGL GPU profile could not be pointed at the wanted adapter: said at the top, not only deep in the probe
    if let Some(w) = v["chromium"]["webgl-gpu"]["warning"].as_str().map(String::from) {
        v["warnings"] = json!([{ "code": "W_GPU_NOT_SELECTED", "message": w.trim_start_matches("W_GPU_NOT_SELECTED: ") }]);
    }
    if let Some(pdir) = project {
        let p = load(pdir)?;
        let penv = env.for_project(&p);
        v["project"] = match caps::require(&p, &penv) {
            Ok(()) => json!({ "ok": true, "requires": p.requires, "renderer": p.renderer, "flags": penv.extra_flags,
                "gpu_adapter": penv.gpu_pick.as_ref().map(|s| s.json()),
                "suggestions": caps::webgl_hint(&p, caps::gpu_identity().as_deref()).into_iter().collect::<Vec<_>>() }),
            Err(e) => {
                v["ok"] = json!(false);
                json!({ "ok": false, "requires": p.requires, "error": format!("{e:#}") })
            }
        };
    }
    Ok(v)
}

#[expect(clippy::too_many_arguments, reason = "one parameter per CLI flag of `mosio renders`")]
pub(crate) fn renders_cmd(
    lock: &Path,
    project: &Path,
    only: Option<&str>,
    frames: Option<&str>,
    quality: &str,
    status_only: bool,
    timeout_s: Option<u64>,
    retries: u32,
    threads: Option<u32>,
) -> Result<Value> {
    let p = load(project)?;
    let q = blender::Quality::parse(quality)?;
    let info = blender::discover(lock)?;
    let rev = revision::Store::open(project).ok().and_then(|s| s.head());
    let o = blender::RunOpts { timeout: std::time::Duration::from_secs(3600), retries, threads, revision: rev, progress: true };
    let mut out = Vec::new();
    for r in p.renders.iter().filter(|r| only.is_none_or(|x| x == r.id)) {
        let j = blender::job(&p, project, r, &info, q)?;
        if status_only {
            let m: Option<Value> = std::fs::read(j.dir.join("artifact.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
            let s = m.as_ref().map(blender::artifact_summary);
            out.push(json!({ "id": r.id, "key": j.key, "quality": q, "dir": j.dir, "complete": s.as_ref().map(|s| s["complete"].clone()), "frames_rendered": s.as_ref().map(|s| s["frames_rendered"].clone()) }));
            continue;
        }
        let sel = match frames {
            Some(f) => Some(parse_frames(f, r.frames)?),
            None => None,
        };
        // an explicit --timeout-s wins; otherwise the render source's own timeout_s
        let secs = timeout_s.or(r.timeout_s).unwrap_or(3600);
        let ro = blender::RunOpts {
            timeout: std::time::Duration::from_secs(secs),
            retries: o.retries,
            threads: o.threads,
            revision: o.revision.clone(),
            progress: o.progress,
        };
        let (m, stats) = blender::run(&info, &p, project, r, &j, sel.as_deref(), &ro)?;
        let s = blender::artifact_summary(&m);
        out.push(json!({ "id": r.id, "key": j.key, "quality": q, "dir": j.dir, "complete": s["complete"], "frames_rendered": s["frames_rendered"], "stats": stats, "manifest": j.dir.join("artifact.json") }));
    }
    if only.is_some() && out.is_empty() {
        bail!("E_UNKNOWN_RENDER: {}", only.unwrap_or_default());
    }
    Ok(json!({ "ok": true, "blender": info, "renders": out }))
}

pub(crate) fn assets3d_cmd(project: &Path, asset: Option<&str>, prefix: Option<&str>) -> Result<Value> {
    let p = load(project)?;
    let list: Vec<String> = match asset {
        Some(a) => vec![a.to_string()],
        None => p.assets.iter().filter(|a| a.ends_with(".glb") || a.ends_with(".gltf")).cloned().collect(),
    };
    let mut reports = Vec::new();
    let mut errors = 0;
    for a in &list {
        let stem = Path::new(a).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        match gltf::analyse(project, a, prefix.unwrap_or(&stem)) {
            Ok(r) => {
                errors += r.errors.len();
                reports.push(serde_json::to_value(&r)?);
            }
            Err(e) => {
                errors += 1;
                let msg = format!("{e:#}");
                let code = msg.split(':').next().filter(|c| c.starts_with("E_")).unwrap_or("E_GLTF_PARSE").to_string();
                reports.push(json!({ "file": a, "errors": [{ "code": code, "message": msg }] }));
            }
        }
    }
    Ok(json!({ "ok": errors == 0, "assets": reports.len(), "errors": errors, "reports": reports }))
}

/// The subcommand chain the user ran (`render`, `media cutout`, ...), for the error-report `command` tag. Subcommand names only:
/// no argument value is ever read.
pub(crate) fn command_path(m: &clap::ArgMatches) -> String {
    let mut names = Vec::new();
    let mut cur = m;
    while let Some((name, sub)) = cur.subcommand() {
        names.push(name);
        cur = sub;
    }
    if names.is_empty() { "none".into() } else { names.join(" ") }
}

/// `mosio search` / `mosio registry search`.
pub(crate) fn search_cmd(lock: &Path, c: &SearchCli) -> Result<Value> {
    let SearchCli { query, category, item_type, ratio, ns, official, limit, page } = c;
    // without --category the namespaces are searched (every type), with the installed legacy pack merged in
    // by name and used alone when no namespace can be read; --category is the pack's own filter
    if category.is_none() {
        let pack = registry::Pack::open(lock).ok();
        regns::search(
            query.as_deref().unwrap_or(""),
            item_type.as_deref(),
            ratio.as_deref(),
            ns.as_deref(),
            *official,
            *limit,
            pack.as_ref(),
            *page,
        )
    } else {
        registry::search(&registry::Pack::open(lock)?, query.as_deref().unwrap_or(""), category.as_deref(), *limit, *page)
    }
}

/// One name of `mosio add`: an explicit `@ns/name` as written, a short name through `regns::resolve_short`.
pub(crate) fn add_one(name: &str, to: &Path, project_found: bool, c: &AddCli, lock: &Path) -> Result<Value> {
    fn args<'a>(id: &'a str, to: &'a Path, c: &'a AddCli, project_found: bool) -> registry::AddArgs<'a> {
        registry::AddArgs {
            id,
            to,
            scene: c.scene.as_deref(),
            duration: c.duration.as_deref(),
            vars: &c.vars,
            background: c.background.as_deref(),
            no_demo: c.no_demo,
            no_commit: c.no_commit,
            dry_run: c.dry_run,
            weights: &c.weights,
            global: c.global,
            agent: c.agent.as_deref(),
            yes: c.yes,
            yes_all: c.yes_all,
            project_found,
        }
    }
    let (id, mut v) = regns::resolve_short(name, &mut |id| {
        if regns::is_explicit(id) {
            return regns::add(id, &args(id, to, c, project_found), lock);
        }
        // the older pack: a bare id; a pack that is not installed (or cannot be read) has no such item
        // a bare id may be in the older pack, which is downloaded when it is missing (not with MOSIO_NO_FETCH=1). A pack
        // that cannot be had (offline, blocked, turned off) means "not in the older pack": the name is still tried in the
        // next namespace (a font-* name in @gfonts), so this is not-found, never a hard stop
        if !project_found {
            regns::project_from_cwd()?;
        }
        let pack = registry::Pack::open_or_fetch(lock)
            .map_err(|e| anyhow::anyhow!("E_REGISTRY_NOT_FOUND: the older pack is not available ({e:#})"))?;
        if pack.find(id).is_some() {
            anyhow::ensure!(!c.dry_run && c.weights.is_empty(), "E_REGISTRY_ARGS: --dry-run and --weights are available for fonts only");
        }
        registry::add(&pack, &registry::AddArgs { dry_run: false, weights: &[], ..args(id, to, c, project_found) })
    })?;
    v["namespace"] = json!(id.strip_prefix('@').and_then(|r| r.split_once('/')).map_or("pack".to_string(), |(ns, _)| format!("@{ns}")));
    v["resolved"] = json!(id);
    if let Some(f) = registry::take_auto_fetched() {
        v["registry_pack_fetched"] = f;
    }
    Ok(v)
}

pub(crate) fn remove_cmd(c: &RemoveCli) -> Result<Value> {
    let to = match &c.to {
        Some(p) => p.clone(),
        None => std::env::current_dir()?,
    };
    regskill::remove(&c.id, &to, c.global)
}

/// `mosio add NAME...` / `mosio registry add NAME...`. One name answers like `registry add` always did (plus `namespace`);
/// several give `{ ok, added, failed, results: [...] }`: each name is tried, a failure does not hide the others and
/// makes `ok` false (exit 1).
pub(crate) fn add_cmd(lock: &Path, c: &AddCli) -> Result<Value> {
    anyhow::ensure!(c.names.len() == 1 || c.scene.is_none(), "E_REGISTRY_ARGS: --as names one scene; add one name at a time");
    // a project is found by walking up to a mosio.json; a skill needs none (it goes to the current folder, or --global)
    let (to, project_found) = match &c.to {
        Some(p) => (p.clone(), true),
        None => match regns::project_from_cwd() {
            Ok(p) => (p, true),
            Err(_) => (std::env::current_dir()?, false),
        },
    };
    if let [name] = c.names.as_slice() {
        return add_one(name, &to, project_found, c, lock);
    }
    let mut results = Vec::new();
    for name in &c.names {
        results.push(match add_one(name, &to, project_found, c, lock) {
            Ok(mut v) => {
                v["name"] = json!(name);
                v
            }
            Err(e) => json!({ "name": name, "ok": false,
                              "code": render::error_code(&e).unwrap_or_else(|| "E_INTERNAL".into()), "error": format!("{e:#}") }),
        });
    }
    let failed = results.iter().filter(|r| r["ok"] != true).count();
    Ok(json!({ "ok": failed == 0, "added": results.len() - failed, "failed": failed, "to": to, "results": results }))
}
