use super::*;

// ------------------------------------------------------------------------------------------ command

pub(super) fn current_dir() -> Result<PathBuf> {
    std::env::current_dir().context("cannot read the current directory")
}

pub(super) fn home_dir(a: &InstallArgs) -> Result<PathBuf> {
    a.home
        .clone()
        .or_else(crate::platform::user_home)
        .filter(|h| h.is_absolute())
        .context("E_USAGE: cannot find the home directory (set HOME or pass --home)")
}

/// The `node` the kit scripts will use, as an absolute path (recorded so a changed PATH cannot swap it).
pub(super) fn find_node() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("MOSIO_NODE").map(PathBuf::from).filter(|p| p.is_absolute()) {
        return Some(p);
    }
    if let Some(h) = std::env::var_os("MOSIO_HOME") {
        let p = PathBuf::from(h).join("node/bin/node");
        if p.is_file() {
            return Some(p);
        }
    }
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join("node")).find(|p| p.is_file() && p.is_absolute())
}

/// The launch command written into client configs: this binary, `mcp`. At project scope the project directory is
/// written explicitly; `--allow-new` confirms that an empty directory may become a project. `MOSIO_HOME`,
/// `MOSIO_LOCK` and `MOSIO_NODE` are recorded only when known now, so a client started elsewhere finds the same
/// toolchain and cannot be pointed at another `node` through `PATH`.
pub fn server_spec(exe: &Path, scope: Scope, project: &Path, allow_new: bool) -> ServerSpec {
    let mut env = BTreeMap::new();
    for k in ["MOSIO_HOME", "MOSIO_LOCK"] {
        if let Some(v) = std::env::var_os(k).map(PathBuf::from).filter(|p| p.is_absolute()) {
            env.insert(k.to_string(), v.display().to_string());
        }
    }
    if let Some(n) = find_node() {
        env.insert("MOSIO_NODE".into(), n.display().to_string());
    }
    // a self-hosted or test Cloud: the server's cloud tools use the login made against it
    if let Some(i) = std::env::var("MOSIO_ISSUER").ok().map(|i| i.trim().to_string()).filter(|i| !i.is_empty()) {
        env.insert("MOSIO_ISSUER".into(), i);
    }
    let mut args = vec!["mcp".to_string()];
    if scope == Scope::Project {
        args.extend(["--project".into(), project.display().to_string()]);
    }
    if allow_new {
        args.push("--allow-new".into());
    }
    ServerSpec { command: exe.display().to_string(), args, env }
}

pub struct Plan<'a> {
    pub clients: Vec<Client>,
    pub scope: Scope,
    pub home: &'a Path,
    pub project: &'a Path,
    pub spec: &'a ServerSpec,
    pub kit: Option<&'a Path>,
    pub link: bool,
    pub skill: bool,
    pub apply: bool,
    pub force: bool,
    /// the `mosio-cloud` server's URL; `None` leaves that entry alone
    pub cloud: Option<&'a str>,
}

/// Mosio Cloud's MCP server: its own host, the resource the default issuer's protected-resource metadata advertises.
pub const DEFAULT_CLOUD_MCP_URL: &str = "https://mcp.mosio.me/mcp";

/// The Cloud MCP URL for an issuer: `DEFAULT_CLOUD_MCP_URL` for Mosio Cloud, else `/mcp` on the issuer's origin
/// (`https://cloud.example/api/auth` gives `https://cloud.example/mcp`, what a self-hosted Cloud advertises).
pub fn cloud_mcp_url(issuer: &str) -> String {
    if issuer.trim_end_matches('/') == crate::login::DEFAULT_ISSUER {
        return DEFAULT_CLOUD_MCP_URL.into();
    }
    let rest = issuer.find("://").map_or(0, |i| i + 3);
    let end = issuer[rest..].find('/').map_or(issuer.len(), |i| rest + i);
    format!("{}/mcp", &issuer[..end])
}

/// Keep the first change that did something (the `mosio` entry), else the second (the `mosio-cloud` entry).
fn both(first: Change, second: Change) -> Change {
    if matches!(first, Change::Unchanged | Change::Absent) { second } else { first }
}

pub(super) fn action(client: &str, kind: &str, path: &Path, change: Change, backup: Option<&Path>, note: Option<String>) -> Value {
    let mut v = json!({ "client": client, "kind": kind, "path": path.display().to_string(), "action": change.name() });
    if let Some(b) = backup {
        v["backup"] = json!(b.display().to_string());
    }
    if let Some(n) = note {
        v["note"] = json!(n);
    }
    v
}

pub(super) fn skills_dir(p: &Plan) -> PathBuf {
    match p.scope {
        Scope::User => p.home.join(".claude/skills"),
        Scope::Project => p.project.join(".claude/skills"),
    }
}

/// The shared Agent Skills directory (`~/.agents/skills`, project `.agents/skills`): Codex, Antigravity and Gemini CLI
/// read it (Cursor too, which also reads Claude Code's).
pub(super) fn agents_skills_dir(p: &Plan) -> PathBuf {
    match p.scope {
        Scope::User => p.home.join(".agents/skills"),
        Scope::Project => p.project.join(".agents/skills"),
    }
}

/// Where the skills go for these clients, with the name reported for each: Claude Code's own directory, and the shared
/// one for a client that does not read Claude Code's (Codex, Antigravity).
pub(super) fn skill_targets(p: &Plan) -> Vec<(&'static str, PathBuf)> {
    let mut v = Vec::new();
    if p.clients.contains(&Client::Claude) {
        v.push((Client::Claude.name(), skills_dir(p)));
    }
    if p.clients.iter().any(|c| matches!(c, Client::Codex | Client::Antigravity)) {
        v.push(("agents", agents_skills_dir(p)));
    }
    v
}

fn install_skills(p: &Plan, who: &str, dir: &Path, out: &mut Vec<Value>) -> Result<()> {
    let Some(kit) = p.kit.map(Path::to_path_buf).or_else(|| find_kit(None)) else {
        let note = "Mosio kit not found next to this binary; pass --kit DIR to install the skills";
        out.push(action(who, "skill", &dir.join(SKILL), Change::Unchanged, None, Some(note.into())));
        return Ok(());
    };
    let _lock = if p.apply { Some(lock_skills_dir(dir, SKILLS_LOCK_WAIT)?) } else { None };
    let shipped = kit_skills(&kit);
    for name in shipped.iter() {
        let dest = dir.join(name);
        let declared = frontmatter_name(&kit.join("skills").join(name).join("SKILL.md"));
        let (ch, note) = if declared.as_deref() != Some(name.as_str()) {
            let got = declared.map_or_else(|| "no name".to_string(), |d| format!("name {d:?}"));
            (Change::Unchanged, Some(format!("warning: skills/{name}/SKILL.md frontmatter has {got}, not {name:?}; skipped")))
        } else {
            skill_install(&kit.join("skills").join(name), &dest, p.link, p.apply, p.force)?
        };
        out.push(action(who, "skill", &dest, ch, None, note));
    }
    // a skill this tool installed earlier that the kit no longer ships
    for name in installed_skills(dir, Some(&kit)).iter().filter(|n| !shipped.contains(n)) {
        let dest = dir.join(name);
        let (ch, note) = skill_uninstall(None, &dest, p.apply, p.force)?;
        let note = note.or_else(|| Some("no longer shipped by the kit".into()));
        out.push(action(who, "skill", &dest, ch, None, note));
    }
    Ok(())
}

fn uninstall_skills(p: &Plan, who: &str, dir: &Path, out: &mut Vec<Value>) -> Result<()> {
    let kit = p.kit.map(Path::to_path_buf).or_else(|| find_kit(None));
    let _lock = if p.apply && dir.is_dir() { Some(lock_skills_dir(dir, SKILLS_LOCK_WAIT)?) } else { None };
    // the kit's skills (reported even when absent) and any other skill this tool installed
    let mut names = kit.as_deref().map(kit_skills).unwrap_or_default();
    for n in installed_skills(dir, kit.as_deref()) {
        if !names.contains(&n) {
            names.push(n);
        }
    }
    for name in names.iter() {
        let dest = dir.join(name);
        let src = kit.as_ref().map(|k| k.join("skills").join(name));
        let (ch, note) = skill_uninstall(src.as_deref(), &dest, p.apply, p.force)?;
        out.push(action(who, "skill", &dest, ch, None, note));
    }
    Ok(())
}

/// A Mosio skill directory name: `mosio-` then lowercase letters, digits and dashes (so `<name>.mosio-bak` and the
/// `.<name>.tmp-*` build directories never count).
pub(super) fn is_skill_name(n: &str) -> bool {
    n.strip_prefix("mosio-").is_some_and(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
}

/// The `name` in a SKILL.md's YAML frontmatter (the block between the first two `---` lines), if any.
pub(super) fn frontmatter_name(skill_md: &Path) -> Option<String> {
    let text = std::fs::read_to_string(skill_md).ok()?;
    let mut lines = text.lines();
    if lines.next()?.trim_end() != "---" {
        return None;
    }
    lines.take_while(|l| l.trim_end() != "---").find_map(|l| {
        let v = l.strip_prefix("name:")?.trim();
        Some(v.trim_matches(|c| c == '"' || c == '\'').to_string())
    })
}

/// Every `skills/mosio-*` directory with a SKILL.md that the kit ships, core skill first, then by name.
pub fn kit_skills(kit: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(kit.join("skills"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| is_skill_name(n) && kit.join("skills").join(n).join("SKILL.md").is_file())
        .collect();
    v.sort_by_key(|n| (n != SKILL, n.clone()));
    v
}

/// Mosio skills present in a skills directory that this tool installed: a marked copy, or a link into `kit`.
pub(super) fn installed_skills(dir: &Path, kit: Option<&Path>) -> Vec<String> {
    let kit_skills = kit.and_then(|k| std::fs::canonicalize(k.join("skills")).ok());
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            if !is_skill_name(&n) {
                return None;
            }
            let ft = e.file_type().ok()?;
            let ours = if ft.is_symlink() {
                std::fs::canonicalize(e.path()).ok().zip(kit_skills.as_ref()).is_some_and(|(t, k)| t.parent() == Some(k.as_path()))
            } else {
                ft.is_dir() && marker_of(&e.path()).is_some()
            };
            ours.then_some(n)
        })
        .collect();
    v.sort();
    v
}

pub(super) fn new_mode(scope: Scope) -> u32 {
    // user configs often hold tokens; a project file is meant to be shared
    if scope == Scope::Project { 0o644 } else { 0o600 }
}

/// Install into every client of the plan; returns one action per file touched (or that would be). The clients are
/// written one after the other: an error on a later one leaves the earlier ones installed (each was backed up).
pub fn install(p: &Plan) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    for &c in &p.clients {
        let path = config_path(c, p.scope, p.home, p.project);
        let target = real_target(&path)?;
        let what = path.display().to_string();
        let compute = |e: Option<&str>| -> Result<(Option<String>, Change)> {
            let (t, ch) = match c {
                Client::Codex => toml_install(e, p.spec, &what)?,
                Client::Antigravity => antigravity_install(e, p.spec, &what)?,
                _ => json_install(e, p.spec, &what)?,
            };
            let Some(url) = p.cloud else { return Ok((Some(t), ch)) };
            let (t, ch2) = match c {
                Client::Codex => toml_cloud_install(Some(&t), url, &what)?,
                _ => json_set(Some(&t), CLOUD_SERVER, cloud_entry_json(c, url), &what)?,
            };
            Ok((Some(t), both(ch, ch2)))
        };
        let (change, bak) = apply_config(&target, p.apply, new_mode(p.scope), &compute)?;
        out.push(action(c.name(), "config", &path, change, bak.as_deref(), None));
    }
    if p.skill {
        for (who, dir) in skill_targets(p) {
            install_skills(p, who, &dir, &mut out)?;
        }
    }
    Ok(out)
}

pub fn uninstall(p: &Plan) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    for &c in &p.clients {
        let path = config_path(c, p.scope, p.home, p.project);
        let target = real_target(&path)?;
        let what = path.display().to_string();
        let compute = |e: Option<&str>| -> Result<(Option<String>, Change)> {
            let Some(x) = e else { return Ok((None, Change::Absent)) };
            let (t, ch) = match c {
                Client::Codex => toml_uninstall(x, &what)?,
                _ => json_uninstall(x, &what)?,
            };
            let (Some(t), Some(_)) = (t.as_deref(), p.cloud) else { return Ok((t, ch)) };
            let (t2, ch2) = match c {
                Client::Codex => toml_remove(t, CLOUD_SERVER, &what)?,
                _ => json_remove(t, CLOUD_SERVER, &what)?,
            };
            Ok((t2, both(ch, ch2)))
        };
        let (change, bak) = apply_config(&target, p.apply, 0o600, &compute)?;
        out.push(action(c.name(), "config", &path, change, bak.as_deref(), None));
    }
    if p.skill {
        for (who, dir) in skill_targets(p) {
            uninstall_skills(p, who, &dir, &mut out)?;
        }
    }
    Ok(out)
}

pub(super) fn scope_arg(s: &str) -> Result<Scope> {
    match s {
        "user" => Ok(Scope::User),
        "project" => Ok(Scope::Project),
        o => bail!("E_USAGE: --scope must be user or project (got {o:?})"),
    }
}

/// `mosio mcp install|uninstall`.
pub fn run_install(a: &InstallArgs, remove: bool) -> Result<Value> {
    if !remove && !a.dry_run {
        crate::setup::setup_for_install();
    }
    let home = home_dir(a)?;
    let project = match &a.project {
        Some(p) => p.clone(),
        None => current_dir()?,
    };
    let project = crate::platform::plain_path(std::fs::canonicalize(&project).unwrap_or(project));
    let scope = scope_arg(&a.scope)?;
    let exe =
        crate::platform::plain_path(std::env::current_exe().and_then(std::fs::canonicalize).context("cannot locate the mosio executable")?);
    let spec = server_spec(&exe, scope, &project, !a.no_allow_new);
    let cloud = if a.no_cloud {
        None
    } else {
        let url = match &a.cloud_url {
            Some(u) => u.trim().trim_end_matches('/').to_string(),
            None => cloud_mcp_url(&crate::login::pick_issuer(None)?),
        };
        if !url.starts_with("https://") && !url.starts_with("http://localhost") && !url.starts_with("http://127.0.0.1") {
            bail!("E_USAGE: --cloud-url must be an https URL (http only for localhost), got {url:?}");
        }
        Some(url)
    };
    let path_var = std::env::var_os("PATH");
    let clients = parse_clients(&a.client, &home, path_var.as_deref(), !remove)?;
    let detected: Vec<&str> = detect(&home, path_var.as_deref()).into_iter().map(Client::name).collect();
    let plan = Plan {
        clients,
        scope,
        home: &home,
        project: &project,
        spec: &spec,
        kit: a.kit.as_deref(),
        link: a.link,
        skill: !a.no_skill,
        apply: !a.dry_run,
        force: a.force,
        cloud: cloud.as_deref(),
    };
    let actions = if remove { uninstall(&plan)? } else { install(&plan)? };
    let none = plan.clients.is_empty();
    let mut notes =
        vec!["each file is changed on its own: if one fails the others stay as written (every changed file has a .mosio-bak)".to_string()];
    if a.no_recipes {
        let note = "--no-recipes is deprecated and does nothing: the recipes guide is part of the mosio-engine skill";
        eprintln!("mosio: {note}");
        notes.push(note.into());
    }
    if scope == Scope::Project && !remove {
        notes.push("project-scope files hold absolute paths of this machine (the mosio binary and the project directory): review before committing them".into());
        notes.push("the agent can render and inspect: scene scripts it writes run in the pinned Chromium without a sandbox".into());
    }
    if cloud.is_some() && !remove && !a.dry_run && !none {
        eprintln!("mosio: Run /mcp in Claude Code (or `codex mcp login mosio-cloud`) once to sign in to Mosio Cloud");
    }
    Ok(json!({
        "ok": true, "dry_run": a.dry_run, "operation": if remove { "uninstall" } else { "install" }, "scope": a.scope,
        "server": { "name": SERVER, "command": spec.command, "args": spec.args, "env": spec.env },
        "cloud_server": cloud.as_ref().map(|u| json!({ "name": CLOUD_SERVER, "url": u,
            "sign_in": "the client signs in on first use: /mcp in Claude Code, `codex mcp login mosio-cloud` in Codex" })),
        "detected": detected, "actions": actions,
        "notes": notes,
        "next": if none { "no client found: install Claude Code, Codex, Cursor or Antigravity, or pass --client".to_string() }
            else if a.dry_run { format!("nothing was written; run again without --dry-run to {}", if remove { "uninstall" } else { "apply" }) }
            else { "restart the client (or run /mcp in Claude Code) so it loads the Mosio server".to_string() },
    }))
}

/// `mosio mcp [--project DIR]`: replace this process with the stdio MCP server.
pub fn serve(project: Option<&Path>, lock: Option<&Path>, allow_new: bool) -> Result<Value> {
    let exe =
        crate::platform::plain_path(std::env::current_exe().and_then(std::fs::canonicalize).context("cannot locate the mosio executable")?);
    let agent = locate_agent(&exe).context(
        "E_MCP_AGENT_MISSING: `mosio-agent` was not found next to mosio or in $MOSIO_AGENT_BIN; build it with `cargo build --release -p mosio-agent`",
    )?;
    let project = match project {
        Some(p) => p.to_path_buf(),
        None => current_dir()?,
    };
    let mut cmd = std::process::Command::new(agent);
    cmd.arg("mcp-direct").arg("--project").arg(&project).arg("--mosio-bin").arg(&exe).env("MOSIO_BIN", &exe);
    if let Some(l) = lock {
        cmd.arg("--lock").arg(l);
    }
    if allow_new {
        cmd.arg("--allow-new");
    }
    // exec only returns on failure
    Err(anyhow::Error::new(crate::platform::exec_replace(&mut cmd)).context("E_MCP_AGENT_START: cannot start mosio-agent"))
}

/// `mosio-agent` next to this binary, or the one `MOSIO_AGENT_BIN` names. There is no PATH search: a look-alike
/// earlier on PATH must not be started by a client's MCP launch.
pub(super) fn locate_agent(exe: &Path) -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("MOSIO_AGENT_BIN").map(PathBuf::from) {
        return Some(p);
    }
    exe.parent().map(|d| d.join(format!("mosio-agent{}", std::env::consts::EXE_SUFFIX))).filter(|p| p.is_file())
}
