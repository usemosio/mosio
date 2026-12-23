//! The Studio host state (host.ts): the opened projects and their bridges, recents, settings, templates, the
//! workspace, create / open, takes and merge (by spawning the Core), focus and agent presence.
//! Projects are never written by the host except the template copy on create, `.mosio/focus.json` (what the person is
//! looking at, for an external agent CLI) and the scaffold of a new video / a new scene.

use super::bridge::{self, BridgeOptions};
use super::core::{Core, RunOpts};
use super::engine::{self, EngineOptions};
use super::hosterr::{HostError, scrub_paths, slice_chars, strip_code};
use super::hostfs::{copy_template, read_agent_docs, write_focus};
use super::hostproto as proto;
use super::iface::RpcError;
use super::ojson::J;
use super::scaffold::{self, Prims};
use super::settings::{self, SettingsStore};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_RECENTS: usize = 12;

pub(super) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub fn random_hex(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    if getrandom::fill(&mut b).is_err() {
        // no OS randomness: time and pid still make a name nobody else picks in the same directory
        let t = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        for (i, x) in b.iter_mut().enumerate() {
            *x = (t >> (i * 5)).to_le_bytes()[0] ^ std::process::id().to_le_bytes()[0];
        }
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// `new Date(ms).toISOString()`
pub fn iso_ms(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let rem = ms.rem_euclid(86_400_000);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", rem / 3_600_000, rem % 3_600_000 / 60_000, rem % 60_000 / 1000, rem % 1000)
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// a started bridge, as the host needs it
pub struct OpenedBridge {
    pub url: String,
    pub ws_url: String,
    pub token: String,
    pub close: Box<dyn FnOnce() + Send>,
}

/// Starts the bridge of one project. The real one calls `bridge::start` with the Core engine; tests use a fake.
pub trait BridgeLauncher: Send + Sync {
    fn start(&self, dir: &Path, core_bin: &Path) -> Result<OpenedBridge, RpcError>;
}

pub struct RealLauncher {
    pub lock: Option<PathBuf>,
    pub runtime_js_path: PathBuf,
    pub lib_dir: Option<PathBuf>,
    pub allowed_origins: Vec<String>,
    pub core_commit: Option<String>,
    pub timeout: Option<Duration>,
    /// remote mode: bridges and preview origins listen in the proxied range and answer to their public names
    pub remote: Option<Arc<super::net::PublicNet>>,
}

impl BridgeLauncher for RealLauncher {
    fn start(&self, dir: &Path, core_bin: &Path) -> Result<OpenedBridge, RpcError> {
        let (bin, lock, dir_buf, commit, timeout) =
            (core_bin.to_path_buf(), self.lock.clone(), dir.to_path_buf(), self.core_commit.clone(), self.timeout);
        let mut b = bridge::start(
            BridgeOptions {
                project: dir.to_path_buf(),
                runtime_js_path: self.runtime_js_path.clone(),
                lib_dir: self.lib_dir.clone(),
                allowed_origins: self.allowed_origins.clone(),
                timeout,
                token: None,
                remote: self.remote.clone(),
            },
            Box::new(move |urls, emit| {
                engine::new(
                    EngineOptions {
                        core: Core { bin, lock },
                        projects: vec![dir_buf],
                        core_commit: commit,
                        timeout,
                        work_dir: None,
                        import_roots: vec![],
                        import_max_bytes: None,
                    },
                    urls,
                    emit,
                )
            }),
        )?;
        Ok(OpenedBridge { url: b.url.clone(), ws_url: b.ws_url.clone(), token: b.token.clone(), close: Box::new(move || b.close()) })
    }
}

pub struct Telemetry {
    pub dsn: String,
    pub environment: String,
    pub release: Option<String>,
}

/// decides which fixtures are offered as templates
pub type TemplateFilter = Box<dyn Fn(&str) -> bool + Send + Sync>;

pub struct StudioOptions {
    pub mosio_bin: PathBuf,
    pub lock: Option<PathBuf>,
    /// directory holding template projects (the kit's fixtures/)
    pub templates_dir: PathBuf,
    /// where "new from template" creates projects
    pub workspace_dir: PathBuf,
    /// recents.json and settings.json live here
    pub state_dir: PathBuf,
    /// the kit: primitives/ and its scripts
    pub repo_dir: PathBuf,
    pub core_commit: Option<String>,
    /// Sentry for the Studio page (`STUDIO_SENTRY_FRONTEND_DSN`); None = no error reporting from the browser
    pub telemetry: Option<Telemetry>,
    /// explicit opt-in (--allow-core-override): a saved Core binary override is honoured
    pub allow_core_override: bool,
    /// how an agent CLI reaches a project over MCP, `{dir}` = the project directory
    pub mcp_command: Option<String>,
    /// remote mode: the project lives on this server, so an agent CLI reaches it over ssh
    pub remote: bool,
    /// templates offered for "new from template" (default: every fixture with a mosio.json except fault fixtures)
    pub template_filter: Option<TemplateFilter>,
}

struct Open {
    dir: String,
    name: String,
    url: String,
    ws_url: String,
    token: String,
    close: Option<Box<dyn FnOnce() + Send>>,
}

pub struct StudioHost {
    o: StudioOptions,
    launcher: Arc<dyn BridgeLauncher>,
    settings: SettingsStore,
    prims: Prims,
    bridges: Mutex<Vec<Open>>,
    /// one bridge start at a time: two opens of the same folder share one bridge
    open_lock: Mutex<()>,
    /// create-video runs one at a time
    create_lock: Mutex<()>,
    focus_pending: Mutex<HashMap<String, J>>,
    focus_chains: Mutex<HashMap<String, Arc<Mutex<()>>>>,
}

pub(super) fn io_err(e: std::io::Error) -> HostError {
    HostError::raw(e.to_string())
}

impl StudioHost {
    pub fn new(o: StudioOptions, launcher: Arc<dyn BridgeLauncher>) -> StudioHost {
        let settings = SettingsStore::new(&o.state_dir);
        let prims = Prims::new(&o.repo_dir);
        StudioHost {
            o,
            launcher,
            settings,
            prims,
            bridges: Mutex::new(Vec::new()),
            open_lock: Mutex::new(()),
            create_lock: Mutex::new(()),
            focus_pending: Mutex::new(HashMap::new()),
            focus_chains: Mutex::new(HashMap::new()),
        }
    }

    /// tests: primitives read with their own font directories
    #[cfg(test)]
    pub fn with_prims(mut self, prims: Prims) -> StudioHost {
        self.prims = prims;
        self
    }

    fn has_bridge(&self, dir: &str) -> bool {
        lock(&self.bridges).iter().any(|b| b.dir == dir)
    }

    // ---------- settings ----------

    /// the Core binary new bridges use: the confirmed override when the host allows it and it still passes the checks
    fn core_bin(&self) -> PathBuf {
        if self.o.allow_core_override
            && let Some(o) = self.settings.read().core_bin
            && settings::inspect_core(&o).safe
        {
            return PathBuf::from(o);
        }
        self.o.mosio_bin.clone()
    }

    /// the Settings "Agent host URL" (empty = none), read when the Agent panel proxy needs it
    pub fn saved_agent_url(&self) -> String {
        self.settings.read().agent_host_url
    }

    pub fn settings_view(&self) -> J {
        let s = self.settings.read();
        let bin = self.core_bin();
        let source = if bin == self.o.mosio_bin { "host" } else { "settings" };
        let core = settings::core_status(&bin.to_string_lossy(), source, &self.o.state_dir);
        crate::jobj![("settings", s.to_j()), ("core", core), ("coreOverrideAllowed", self.o.allow_core_override)]
    }

    fn override_disabled() -> HostError {
        HostError::new("E_CORE_OVERRIDE_DISABLED", "the Core override is off: start the host with --allow-core-override", 403)
    }

    /// static check only (nothing is executed): what the user is asked to confirm
    pub fn check_core(&self, path: Option<&J>) -> Result<J, HostError> {
        if !self.o.allow_core_override {
            return Err(Self::override_disabled());
        }
        match path.and_then(J::as_str) {
            Some(p) if settings::is_absolute(p) && p.encode_utf16().count() <= 1024 && !p.contains('\0') => {
                Ok(settings::inspect_core(p).to_j())
            }
            _ => Err(HostError::bad("E_BAD_SETTINGS", "coreBin must be an absolute path")),
        }
    }

    /// A Core override is code execution for every project opened afterwards, so it is opt-in (host flag), must pass the
    /// static checks, must be confirmed (`confirmCore: true`), is stored canonical, and is never executed by the save.
    pub fn update_settings(&self, raw: &J) -> Result<J, HostError> {
        let mut patch = settings::parse_patch(raw)?;
        if let Some(Some(cb)) = &patch.core_bin {
            if !self.o.allow_core_override {
                return Err(Self::override_disabled());
            }
            if patch.confirm_core != Some(true) {
                return Err(HostError::new("E_CONFIRM_REQUIRED", "confirm the Core binary before saving it", 409));
            }
            let c = settings::inspect_core(cb);
            if !c.safe {
                return Err(HostError::bad("E_BAD_SETTINGS", format!("coreBin: {}", c.problem.unwrap_or_default())));
            }
            patch.core_bin = Some(c.realpath);
        }
        self.settings.update(patch)?;
        Ok(self.settings_view())
    }

    // ---------- takes and merge (the Core does the merging; this only runs `mosio take list` / `mosio merge`) ----------

    fn open_dir(&self, project: Option<&str>) -> Result<String, HostError> {
        match project {
            Some(p) if self.has_bridge(p) => Ok(p.to_string()),
            _ => Err(HostError::not_open()),
        }
    }

    /// one Core call; a Core error keeps its code (`E_TAKE_DIRTY`, `E_MERGE_RESOLVE`, ...) and loses the host's paths
    fn core(&self, args: Vec<String>) -> Result<J, HostError> {
        let core = Core { bin: self.core_bin(), lock: self.o.lock.clone() };
        match core.run(&args, RunOpts { timeout: Duration::from_secs(120), ..RunOpts::default() }) {
            Ok(v) => Ok(J::from_value(&v)),
            Err(e) => {
                let code = e.code.clone();
                let status = match code.as_str() {
                    "E_TAKE_DIRTY" | "E_REVISION_CONFLICT" => 409,
                    "E_MERGE_RESOLVE" | "E_MERGE_UNRELATED" | "E_MERGE_NO_REVISION" => 400,
                    _ => 500,
                };
                Err(HostError::new(&code, slice_chars(&scrub_paths(strip_code(&e.message)), 600), status))
            }
        }
    }

    /// the project's takes (`mosio take list`), the current one marked
    pub fn takes(&self, project: Option<&str>) -> Result<J, HostError> {
        let dir = self.open_dir(project)?;
        let r = self.core(vec!["take".into(), "list".into(), "--".into(), dir])?;
        let current = match r.get("current") {
            Some(J::Str(s)) => J::Str(s.clone()),
            _ => J::Null,
        };
        let takes = r.get("takes").filter(|t| matches!(t, J::Arr(_))).cloned().unwrap_or(J::Arr(vec![]));
        Ok(crate::jobj![("current", current), ("takes", takes)])
    }

    fn merge_args(
        dir: &str,
        target: Option<&J>,
        resolutions: &[J],
        dry_run: bool,
        message: Option<&str>,
    ) -> Result<Vec<String>, HostError> {
        let Some(target) = target.and_then(J::as_str).filter(|t| proto::valid_merge_target(t)) else {
            return Err(HostError::bad("E_BAD_REQUEST", "target: the name of a take (letters, digits, . _ - /)"));
        };
        let mut a = vec!["merge".to_string()];
        if dry_run {
            a.push("--dry-run".into());
        } else {
            a.push("--author=human:studio".into());
            if let Some(m) = message {
                a.push(format!("--message={m}"));
            }
        }
        for r in resolutions {
            let key = r.get("key").and_then(J::as_str).unwrap_or("");
            a.push(format!("--resolve={}", proto::resolve_arg(key, r.get("choice").unwrap_or(&J::Null))));
        }
        a.extend(["--".to_string(), dir.to_string(), target.to_string()]);
        Ok(a)
    }

    fn resolutions_of(raw: Option<&J>) -> Result<Vec<J>, HostError> {
        let Some(raw) = raw else { return Ok(vec![]) };
        let list = match raw {
            J::Arr(a) if a.len() <= proto::MAX_RESOLUTIONS => a,
            _ => return Err(HostError::bad("E_BAD_REQUEST", format!("resolutions: a list of at most {}", proto::MAX_RESOLUTIONS))),
        };
        for r in list {
            if let Some(bad) = proto::check_resolution(r) {
                return Err(HostError::bad("E_BAD_REQUEST", format!("resolutions: {bad}")));
            }
        }
        Ok(list.clone())
    }

    /// what merging `target` into the current take would do (`mosio merge --dry-run`): nothing is written
    pub fn merge_preview(&self, body: &J) -> Result<J, HostError> {
        let dir = self.open_dir(body.get("projectId").and_then(J::as_str))?;
        let rs = Self::resolutions_of(body.get("resolutions"))?;
        self.core(Self::merge_args(&dir, body.get("target"), &rs, true, None)?)
    }

    /// Merge `target` into the current take with the person's answers. A merge that still has conflicts writes nothing (the
    /// Core is all or nothing); it is answered with the conflict document, as `--dry-run` prints it.
    pub fn merge_apply(&self, body: &J) -> Result<J, HostError> {
        let dir = self.open_dir(body.get("projectId").and_then(J::as_str))?;
        let rs = Self::resolutions_of(body.get("resolutions"))?;
        let msg = body
            .get("message")
            .and_then(J::as_str)
            .filter(|m| !m.trim().is_empty() && m.encode_utf16().count() <= 200 && !m.contains(['\0', '\r', '\n']))
            .map(|m| m.trim().to_string());
        match self.core(Self::merge_args(&dir, body.get("target"), &rs, false, msg.as_deref())?) {
            Err(e) if e.code() == "E_MERGE_CONFLICT" => self.core(Self::merge_args(&dir, body.get("target"), &rs, true, None)?),
            other => other,
        }
    }

    // ---------- new video, add scene ----------

    pub fn primitives(&self) -> Result<J, HostError> {
        scaffold::list_primitives(&self.prims)
    }

    /// create a blank project in the workspace and open it; one at a time
    pub fn create_video(&self, req: &J) -> Result<J, HostError> {
        let _one = lock(&self.create_lock);
        let name = match req.get("name").and_then(J::as_str) {
            Some(n) if proto::valid_project_name(n) => n.to_string(),
            _ => return Err(HostError::bad("E_BAD_NAME", "name: letters, digits, space, dot, dash, underscore; at most 64 characters")),
        };
        let dest = self.o.workspace_dir.join(&name);
        std::fs::create_dir_all(&self.o.workspace_dir).map_err(io_err)?;
        // claim the folder atomically (EEXIST also for a dangling symlink); only a folder this call made is ever removed
        if let Err(e) = std::fs::create_dir(&dest) {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                return Err(HostError::new(
                    "E_EXISTS",
                    format!("a project named {} already exists", J::from(name.as_str()).compact()),
                    409,
                ));
            }
            return Err(io_err(e));
        }
        let made = if req.get("kind").and_then(J::as_str) == Some("blank") {
            let null = J::Null;
            scaffold::create_blank(
                &self.prims,
                &dest,
                &scaffold::BlankOptions {
                    name: &name,
                    ratio: req.get("ratio").unwrap_or(&null),
                    fps: req.get("fps").unwrap_or(&null),
                    duration_s: req.get("duration_s").unwrap_or(&null),
                },
            )
        } else {
            Err(HostError::bad("E_BAD_REQUEST", "kind must be blank"))
        };
        if let Err(e) = made {
            let _ = std::fs::remove_dir_all(&dest);
            return Err(e);
        }
        self.open(&dest.to_string_lossy(), true)
    }

    /// add a scene made from a primitive to a project this host has open (never to an arbitrary path)
    pub fn add_scene(&self, project_id: &str, primitive: &str, id: Option<&str>) -> Result<J, HostError> {
        if !self.has_bridge(project_id) {
            return Err(HostError::not_open());
        }
        let dir = crate::platform::canonicalize(Path::new(project_id)).map_err(io_err)?;
        if dir.to_string_lossy() != project_id {
            return Err(HostError::not_open());
        }
        scaffold::add_scene(&self.prims, &dir, primitive, id, None)
    }

    // ---------- templates, recents, workspace ----------

    fn read_manifest(dir: &Path) -> Result<J, HostError> {
        let fail = |why: String| HostError::bad("E_NOT_A_PROJECT", format!("{} has no readable mosio.json ({why})", dir.display()));
        let text = std::fs::read_to_string(dir.join("mosio.json")).map_err(|e| fail(e.to_string()))?;
        J::parse(&text).map_err(fail)
    }

    pub fn templates(&self) -> J {
        let mut out = Vec::new();
        let Ok(rd) = std::fs::read_dir(&self.o.templates_dir) else { return J::Arr(out) };
        let mut names: Vec<String> = rd.flatten().filter_map(|e| e.file_name().into_string().ok()).collect();
        names.sort();
        for id in names {
            let allowed = match &self.o.template_filter {
                Some(f) => f(&id),
                None => !matches!(id.as_str(), "faults" | "inspect-defects" | "hyperframes-import"),
            };
            if !allowed {
                continue;
            }
            let dir = self.o.templates_dir.join(&id);
            if !std::fs::metadata(&dir).is_ok_and(|m| m.is_dir()) {
                continue;
            }
            let Ok(m) = Self::read_manifest(&dir) else { continue };
            let scenes: &[J] = match m.get("scenes") {
                None | Some(J::Null) => &[],
                Some(J::Arr(a)) => a,
                Some(_) => continue,
            };
            let or = |k: &str, d: J| m.get(k).filter(|v| !matches!(v, J::Null)).cloned().unwrap_or(d);
            let frames: f64 = scenes.iter().map(|s| s.get("frames").and_then(J::as_f64).unwrap_or(0.0)).sum();
            out.push(crate::jobj![
                ("id", id.clone()),
                ("name", or("name", J::from(id.as_str()))),
                ("description", or("description", J::from(""))),
                ("width", or("width", J::from(0usize))),
                ("height", or("height", J::from(0usize))),
                ("fps", or("fps", J::from(30usize))),
                ("scenes", scenes.len()),
                ("frames", frames)
            ]);
        }
        J::Arr(out)
    }

    /// recently opened projects that still exist (a deleted or moved folder drops out of the list)
    pub fn recents(&self) -> J {
        let Some(J::Arr(list)) = std::fs::read_to_string(self.o.state_dir.join("recents.json")).ok().and_then(|t| J::parse(&t).ok()) else {
            return J::Arr(vec![]);
        };
        let alive = list
            .into_iter()
            .filter(|r| matches!(r.get("projectId"), Some(J::Str(_))))
            .take(MAX_RECENTS)
            .filter(|r| {
                r.get("projectId")
                    .and_then(J::as_str)
                    .is_some_and(|p| std::fs::metadata(Path::new(p).join("mosio.json")).is_ok_and(|m| m.is_file()))
            })
            .collect();
        J::Arr(alive)
    }

    /// the project folders in the workspace (a folder with a mosio.json, symlinks skipped), newest change first
    #[expect(
        clippy::cast_possible_truncation,
        reason = "JS number semantics of the Node host: floats saturate and are range-checked; timings and ids fit"
    )]
    pub fn projects(&self) -> J {
        let mtime_ms = |p: &Path| {
            std::fs::metadata(p)
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs_f64() * 1000.0)
        };
        let Ok(rd) = std::fs::read_dir(&self.o.workspace_dir) else { return J::Arr(vec![]) };
        let mut out: Vec<(String, J)> = Vec::new();
        for e in
            rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && !e.file_name().to_string_lossy().starts_with('.')).take(500)
        {
            let folder = e.file_name().to_string_lossy().into_owned();
            let dir = self.o.workspace_dir.join(&folder);
            let manifest = dir.join("mosio.json");
            if !std::fs::metadata(&manifest).is_ok_and(|m| m.is_file()) {
                continue;
            }
            let Some(m_ms) = mtime_ms(&manifest) else { continue };
            let Some(j) = std::fs::read_to_string(&manifest).ok().and_then(|t| J::parse(&t).ok()) else { continue };
            let t = m_ms.max(mtime_ms(&dir.join(".mosio/HEAD")).unwrap_or(0.0));
            let num = |k: &str| match j.get(k) {
                Some(J::Num(n)) if n.is_finite() => J::Num(*n),
                _ => J::Null,
            };
            let name = j.get("name").and_then(J::as_str).map(str::trim).filter(|s| !s.is_empty()).map_or(folder.clone(), str::to_string);
            let updated = iso_ms(t.floor() as i64);
            out.push((
                updated.clone(),
                crate::jobj![
                    ("projectId", dir.to_string_lossy().into_owned()),
                    ("name", name),
                    ("folder", folder),
                    ("width", num("width")),
                    ("height", num("height")),
                    ("updatedAt", updated)
                ],
            ));
        }
        out.sort_by(|a, b| b.0.cmp(&a.0));
        J::Arr(out.into_iter().map(|(_, v)| v).collect())
    }

    fn remember(&self, project_id: &str, name: &str) -> Result<(), HostError> {
        let mut list = vec![crate::jobj![("projectId", project_id), ("name", name), ("openedAt", iso_ms(now_ms()))]];
        if let J::Arr(old) = self.recents() {
            list.extend(old.into_iter().filter(|r| r.get("projectId").and_then(J::as_str) != Some(project_id)));
        }
        list.truncate(MAX_RECENTS);
        std::fs::create_dir_all(&self.o.state_dir).map_err(io_err)?;
        std::fs::write(self.o.state_dir.join("recents.json"), format!("{}\n", J::Arr(list).pretty())).map_err(io_err)
    }

    pub fn info(&self) -> J {
        let open: Vec<J> =
            lock(&self.bridges).iter().map(|b| crate::jobj![("projectId", b.dir.clone()), ("name", b.name.clone())]).collect();
        let telemetry = match &self.o.telemetry {
            Some(t) => crate::jobj![("dsn", t.dsn.clone()), ("environment", t.environment.clone()), ("release", t.release.clone())],
            None => J::Null,
        };
        crate::jobj![
            ("templates", self.templates()),
            ("recents", self.recents()),
            ("projects", self.projects()),
            ("open", open),
            ("workspaceDir", self.o.workspace_dir.to_string_lossy().into_owned()),
            ("coreCommit", self.o.core_commit.clone()),
            ("telemetry", telemetry)
        ]
    }

    /// realpath confinement (OD-28): the workspace, the templates, an open project, or a folder the user opened before
    fn approved(&self, dir: &str) -> bool {
        let inside = |root: &Path| crate::platform::canonicalize(root).is_ok_and(|r| Path::new(dir).starts_with(r));
        if self.has_bridge(dir) || inside(&self.o.workspace_dir) || inside(&self.o.templates_dir) {
            return true;
        }
        self.recents().as_arr().is_some_and(|l| l.iter().any(|r| r.get("projectId").and_then(J::as_str) == Some(dir)))
    }

    /// open (or reuse) a bridge for a project directory
    pub fn open(&self, dir_in: &str, confirm_outside: bool) -> Result<J, HostError> {
        if !settings::is_absolute(dir_in) {
            return Err(HostError::bad("E_BAD_REQUEST", "dir must be an absolute path"));
        }
        let Ok(real) = crate::platform::canonicalize(Path::new(dir_in)) else {
            return Err(HostError::new("E_NOT_FOUND", format!("{dir_in} does not exist"), 404));
        };
        let dir = real.to_string_lossy().into_owned();
        if !std::fs::metadata(&real).map_err(io_err)?.is_dir() {
            return Err(HostError::bad("E_NOT_A_PROJECT", format!("{dir} is not a directory")));
        }
        if !confirm_outside && !self.approved(&dir) {
            return Err(HostError::new(
                "E_OUTSIDE_WORKSPACE",
                "this folder is outside the Studio workspace and was never opened here: open it from the Open dialog",
                403,
            ));
        }
        let m = Self::read_manifest(&real)?;
        let core_bin = self.core_bin();
        let (name, ws, token, url) = {
            let _one = lock(&self.open_lock);
            let existing = lock(&self.bridges)
                .iter()
                .find(|b| b.dir == dir)
                .map(|b| (b.name.clone(), b.ws_url.clone(), b.token.clone(), b.url.clone()));
            if let Some(e) = existing {
                e
            } else {
                let name = match m.get("name") {
                    Some(J::Str(s)) => s.clone(),
                    _ => real.file_name().map_or(dir.clone(), |n| n.to_string_lossy().into_owned()),
                };
                // a project imported before scenes always went into scenes/ has its scene at the root, which the
                // editor cannot write: move it once (#39). Templates are only ever copied, never changed in place.
                let template = crate::platform::canonicalize(&self.o.templates_dir).is_ok_and(|t| real.starts_with(t));
                if !template && let Err(e) = crate::scene_layout::migrate(&real) {
                    eprintln!("[studio host] {dir}: the scene stays at the project root: {e}");
                }
                let b = self.launcher.start(&real, &core_bin).map_err(|e| HostError::raw(format!("{}: {}", e.code, e.message)))?;
                let out = (name.clone(), b.ws_url.clone(), b.token.clone(), b.url.clone());
                lock(&self.bridges).push(Open {
                    dir: dir.clone(),
                    name,
                    url: b.url,
                    ws_url: b.ws_url,
                    token: b.token,
                    close: Some(b.close),
                });
                out
            }
        };
        self.remember(&dir, &name)?;
        Ok(crate::jobj![("projectId", dir), ("name", name), ("ws", ws), ("token", token), ("bridgeUrl", url)])
    }

    /// copy a template into the workspace and open it
    pub fn create(&self, template: &str, name: &str) -> Result<J, HostError> {
        if !proto::valid_project_name(name) {
            return Err(HostError::bad("E_BAD_NAME", "name: letters, digits, space, dot, dash, underscore; at most 64 characters"));
        }
        let known = self.templates().as_arr().is_some_and(|l| l.iter().any(|t| t.get("id").and_then(J::as_str) == Some(template)));
        if !known {
            return Err(HostError::new("E_UNKNOWN_TEMPLATE", format!("no template {}", J::from(template).compact()), 404));
        }
        let dest = self.o.workspace_dir.join(name);
        if std::fs::metadata(&dest).is_ok() {
            return Err(HostError::new("E_EXISTS", "a project with this name already exists", 409));
        }
        std::fs::create_dir_all(&self.o.workspace_dir).map_err(io_err)?;
        let src = self.o.templates_dir.join(template);
        // sources + assets; never the template's revision store or render output
        copy_template(&src, &dest).map_err(io_err)?;
        self.open(&dest.to_string_lossy(), false)
    }

    // ---------- focus (for external agent CLIs) ----------

    /// Record what the person is looking at in an open project: validate (strict `mosio.focus/1` update), stamp, and write
    /// `<project>/.mosio/focus.json` atomically (temp file + rename). Writes per project are serialised and coalesced:
    /// when updates arrive faster than the disk, only the latest is written.
    pub fn set_focus(&self, raw: &J) -> Result<J, HostError> {
        let u = proto::parse_focus_update(raw).map_err(|m| HostError::bad("E_BAD_FOCUS", format!("focus: {m}")))?;
        let dir = u.project_id.clone();
        if !self.has_bridge(&dir) {
            return Err(HostError::not_open());
        }
        if u.selection.get("project_id").and_then(J::as_str).is_some_and(|p| p != dir) {
            return Err(HostError::bad("E_BAD_FOCUS", "focus: selection.project_id must be the posted projectId"));
        }
        let now = now_ms();
        let updated_at = iso_ms(now);
        let doc = crate::jobj![
            ("schema", proto::FOCUS_SCHEMA),
            ("updated_at", updated_at.clone()),
            ("updated_unix_ms", now),
            ("host_pid", u64::from(std::process::id())),
            ("selection", u.selection),
            ("playhead", u.playhead),
            ("scene_id", u.scene_id),
            ("note_id", u.note_id)
        ];
        lock(&self.focus_pending).insert(dir.clone(), doc);
        let chain = Arc::clone(lock(&self.focus_chains).entry(dir.clone()).or_default());
        let _turn = lock(&chain);
        // the writer that got here first writes the latest document; the ones queued behind it find nothing left
        let latest = lock(&self.focus_pending).remove(&dir);
        if let Some(d) = latest {
            write_focus(&dir, &d)?;
        }
        Ok(crate::jobj![("ok", true), ("path", ".mosio/focus.json"), ("updated_at", updated_at)])
    }

    // ---------- agent presence (read-only) ----------

    /// Which external agents are connected to an open project through `mosio mcp`: reads the heartbeat files it keeps in
    /// `<project>/.mosio/agents/` (never written here) and applies the 30 s staleness rule. A `.mosio` or `agents` that is
    /// a link, and any entry that is a link, is ignored.
    pub fn agent_presence(&self, project_id: &str, now_s: i64) -> Result<J, HostError> {
        if !self.has_bridge(project_id) {
            return Err(HostError::not_open());
        }
        let docs = read_agent_docs(Path::new(project_id));
        let mut r = proto::evaluate_agents(&docs, now_s);
        r.set("connect", J::Str(self.mcp_command_for(project_id)));
        Ok(r)
    }

    /// The command an agent CLI on the person's computer runs for this project: `mosio mcp` in the project folder.
    pub fn mcp_command_for(&self, dir: &str) -> String {
        let plain = !dir.is_empty() && dir.chars().all(|c| c.is_ascii_alphanumeric() || "_./-".contains(c));
        let q = if plain { dir.to_string() } else { format!("'{}'", dir.replace('\'', "'\\''")) };
        match &self.o.mcp_command {
            Some(c) => c.replace("{dir}", &q),
            None if self.o.remote => format!("ssh <this-server> mosio mcp --project {q}"),
            None => "mosio mcp".to_string(),
        }
    }

    /// forget the focus of every open project (the Studio is going away: an agent must not act on a stale pointer)
    fn clear_focus(&self) {
        let dirs: Vec<String> = lock(&self.bridges).iter().map(|b| b.dir.clone()).collect();
        for dir in dirs {
            // best effort: nothing here may keep the bridges from closing
            let chain = lock(&self.focus_chains).get(&dir).cloned();
            let _turn = chain.as_ref().map(|c| lock(c));
            let file = Path::new(&dir).join(".mosio/focus.json");
            // only our own: another Studio host may have the same project open
            let ours = std::fs::read_to_string(&file)
                .ok()
                .and_then(|t| J::parse(&t).ok())
                .is_some_and(|d| d.get("host_pid").and_then(J::as_f64) == Some(f64::from(std::process::id())));
            if ours {
                let _ = std::fs::remove_file(&file);
            }
        }
    }

    pub fn close(&self) {
        self.clear_focus();
        let all: Vec<Open> = std::mem::take(&mut *lock(&self.bridges));
        for mut b in all {
            if let Some(c) = b.close.take() {
                c();
            }
        }
    }
}
