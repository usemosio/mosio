//! Frame records, run statistics, renderer file I/O, the render process and its sandboxed command.

use super::*;

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub struct FrameRec {
    pub index: u32,
    /// rational presentation time index/fps in seconds, as [numerator, denominator]
    pub pts: [u32; 2],
    pub file: String,
    pub blake3: String,
    pub bytes: u64,
    pub render_ms: Option<f64>,
}

/// Frames already rendered and verified (resume): every recorded file must still hash to its record.
pub(super) fn verified_frames(j: &Job, fps: u32) -> BTreeMap<u32, FrameRec> {
    let mut out = BTreeMap::new();
    let Ok(text) = std::fs::read_to_string(j.dir.join("frames.jsonl")) else { return out };
    for line in text.lines() {
        let Ok(r) = serde_json::from_str::<FrameRec>(line) else { continue };
        if r.pts != [r.index, fps] || (r.file != frame_name(r.index, "png") && r.file != frame_name(r.index, "exr")) {
            continue;
        }
        if hash_file(&j.dir.join(&r.file)).ok().as_deref() == Some(r.blake3.as_str()) {
            out.insert(r.index, r);
        }
    }
    out
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct RunStats {
    pub launches: u32,
    pub rendered: u32,
    pub reused: u32,
    pub retried: u32,
    pub wall_ms: f64,
    pub load_ms: Vec<f64>,
    pub frame_ms: Vec<f64>,
    pub peak_rss_mb: f64,
    pub warnings: Vec<String>,
    pub sandbox: String,
}

pub struct RunOpts {
    pub timeout: Duration,
    pub retries: u32,
    pub threads: Option<u32>,
    pub revision: Option<String>,
    /// progress events as JSON lines on stderr (stdout stays one JSON document)
    pub progress: bool,
}

pub(super) fn rss_tree_mb(root: u32) -> f64 {
    // every descendant of `root`, found through PPid (Blender sits below bwrap, in its own pid namespace)
    let mut parent: BTreeMap<u32, u32> = BTreeMap::new();
    let mut rss: BTreeMap<u32, f64> = BTreeMap::new();
    for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        let Ok(st) = std::fs::read_to_string(format!("/proc/{pid}/status")) else { continue };
        let field = |k: &str| st.lines().find_map(|l| l.strip_prefix(k)).and_then(|v| v.split_whitespace().next()?.parse::<f64>().ok());
        if let Some(pp) = field("PPid:") {
            parent.insert(pid, pp as u32);
        }
        rss.insert(pid, field("VmRSS:").unwrap_or(0.0) / 1024.0);
    }
    rss.iter()
        .filter(|(pid, _)| {
            let mut p = **pid;
            for _ in 0..64 {
                if p == root {
                    return true;
                }
                match parent.get(&p) {
                    Some(&pp) if pp != 0 && pp != p => p = pp,
                    _ => return false,
                }
            }
            false
        })
        .map(|(_, v)| v)
        .sum()
}

/// Frame file name inside an artifact (host-owned `frames/` directory) and inside the renderer's `out/`.
pub fn frame_name(index: u32, ext: &str) -> String {
    format!("frames/{index:06}.{ext}")
}

/// Read a file the renderer produced without trusting it: never follows a symlink (O_NOFOLLOW), never blocks on a
/// FIFO (O_NONBLOCK), regular file with a single link only, bounded size. The renderer can write anything into its
/// `out/` directory; the host only ever copies verified bytes into host-owned paths.
pub fn read_renderer_file(path: &Path, max: u64) -> Result<Vec<u8>> {
    #[cfg(unix)]
    let f = {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC).open(path)
    };
    #[cfg(windows)]
    let f = crate::platform::windows::open_nofollow_read(path);
    let f = f.with_context(|| format!("E_BLENDER_OUTPUT: cannot open {} as a regular file (symlinks are refused)", path.display()))?;
    let m = f.metadata()?;
    if !m.file_type().is_file() {
        bail!("E_BLENDER_OUTPUT: {} is not a regular file", path.display());
    }
    #[cfg(unix)]
    let links = std::os::unix::fs::MetadataExt::nlink(&m);
    #[cfg(windows)]
    let links = crate::safefs::link_count(&f)?;
    if links != 1 {
        bail!("E_BLENDER_OUTPUT: {} has {links} hard links; refused", path.display());
    }
    if m.len() > max {
        bail!("E_BLENDER_OUTPUT: {} is {} bytes (limit {max})", path.display(), m.len());
    }
    let mut b = Vec::with_capacity(m.len() as usize);
    f.take(max + 1).read_to_end(&mut b)?;
    if b.len() as u64 > max {
        bail!("E_BLENDER_OUTPUT: {} grew past {max} bytes while being read", path.display());
    }
    Ok(b)
}

/// Write a host-owned file atomically (temp file + rename in the same directory).
pub(super) fn write_host_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Codes a renderer may report; anything else becomes E_BLENDER_RENDER (untrusted stdout).
pub(super) const RENDERER_CODES: &[&str] = &[
    "E_BLENDER_SCENE_SCRIPT",
    "E_BLENDER_SCENE_LOAD",
    "E_BLENDER_CAMERA",
    "E_BLENDER_VIEW",
    "E_BLENDER_GPU_UNAVAILABLE",
    "E_BSCENE_BUILD",
    "E_BLENDER_RENDER",
];

/// Lines from an untrusted pipe, each at most 1 MiB (longer lines are dropped, not buffered).
pub(super) fn bounded_lines<R: Read + Send + 'static>(r: R, tx: mpsc::Sender<String>) {
    const MAX: u64 = 1 << 20;
    let mut br = BufReader::new(r);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match (&mut br).take(MAX).read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if buf.last() != Some(&b'\n') && buf.len() as u64 >= MAX {
            loop {
                buf.clear();
                match (&mut br).take(MAX).read_until(b'\n', &mut buf) {
                    Ok(0) | Err(_) => return,
                    Ok(_) if buf.last() == Some(&b'\n') => break,
                    Ok(_) => {}
                }
            }
            continue;
        }
        if tx.send(String::from_utf8_lossy(&buf).trim_end().to_string()).is_err() {
            break;
        }
    }
}

/// Which frame a renderer `frame` event may announce: requested in this launch and not yet verified. The event's
/// own `file` field is ignored: paths are derived from the index.
pub(super) fn frame_event(v: &Value, todo: &BTreeSet<u32>, done: &BTreeMap<u32, FrameRec>) -> Result<u32> {
    v["frame"]
        .as_u64()
        .filter(|&k| k <= u32::MAX as u64)
        .map(|k| k as u32)
        .filter(|k| todo.contains(k) && !done.contains_key(k))
        .ok_or_else(|| anyhow!("E_BLENDER_PROTOCOL: renderer reported frame {} which was not requested or is already done", v["frame"]))
}

/// A renderer `error` event: the code must be on the allow-list (else E_BLENDER_RENDER), the message is bounded.
pub(super) fn renderer_error(v: &Value) -> (String, String) {
    let code = v["code"].as_str().filter(|c| RENDERER_CODES.contains(c)).unwrap_or("E_BLENDER_RENDER");
    (code.to_string(), v["message"].as_str().unwrap_or("").chars().take(2000).collect())
}

/// Per-launch scratch directory for the renderer's writable `out/`, under the temp dir (never inside the project),
/// removed on drop. remove_dir_all does not follow symlinks.
pub(super) struct Scratch(pub(super) PathBuf, #[expect(dead_code, reason = "owns the directory: removed when dropped")] tempfile::TempDir);

impl Scratch {
    pub(super) fn create(attempt: u32) -> Result<Scratch> {
        // unique name, created exclusively with mode 0700: not a guessable path in the shared temp dir (Windows: the
        // per-user temp dir is already private to the user)
        let prefix = format!("mosio-blender-{}-{attempt}-", std::process::id());
        let mut b = tempfile::Builder::new();
        b.prefix(&prefix);
        #[cfg(unix)]
        b.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700));
        let t = b.tempdir().context("creating the renderer scratch directory")?;
        Ok(Scratch(t.path().to_path_buf(), t))
    }
}

/// The renderer's process group: killed and reaped on every exit path, including `?` and `bail!`.
pub(super) struct RenderProc {
    pub(super) child: std::process::Child,
}

impl Drop for RenderProc {
    fn drop(&mut self) {
        // SAFETY: negative pid = the process group created by setsid in pre_exec.
        #[cfg(unix)]
        unsafe {
            libc::kill(-(self.child.id() as i32), libc::SIGKILL);
        }
        // Windows: Blender is killed by handle below; anything it started dies with mosio's job (platform::init)
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub(super) fn sandbox_available() -> bool {
    crate::lifecycle::harden(&mut Command::new("bwrap"))
        .args(["--ro-bind", "/", "/", "--unshare-net", "--die-with-parent", "true"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// argv for one launch; a sandboxed launch wraps Blender in bubblewrap.
#[expect(clippy::too_many_arguments)]
pub(super) fn command(
    info: &BlenderInfo,
    r: &RenderSource,
    project: &Path,
    out_dir: &Path,
    driver: &Path,
    job_json: &Path,
    sandboxed: bool,
    models: &[PathBuf],
) -> Result<Command> {
    let scene = crate::platform::canonicalize(&project.join(&r.scene))?;
    let mut args: Vec<String> = vec!["-b".into()];
    if r.scene.ends_with(".blend") {
        args.push(scene.display().to_string());
    }
    args.extend(["--factory-startup", "-noaudio", "--disable-autoexec", "--python-exit-code", "3", "--python"].map(String::from));
    args.push(driver.display().to_string());
    args.push("--".into());
    args.push(job_json.display().to_string());
    let bin = crate::platform::canonicalize(&info.path).unwrap_or(info.path.clone());
    let mut cmd = if sandboxed {
        let mut c = Command::new("bwrap");
        let install = bin.parent().unwrap_or(Path::new("/")).to_path_buf();
        for d in [
            "/usr",
            "/lib",
            "/lib64",
            "/bin",
            "/etc/fonts",
            "/etc/alternatives",
            "/etc/ld.so.cache",
            "/usr/share/vulkan",
            "/usr/share/glvnd",
        ] {
            if Path::new(d).exists() {
                c.args(["--ro-bind", d, d]);
            }
        }
        let proj = crate::platform::canonicalize(project)?;
        // the scene must really live in the project: a link that leads elsewhere would put that place in the jail
        if !scene.starts_with(&proj) {
            bail!("E_BLENDER_PATH: scene {} resolves outside the project (symlinks are refused)", r.scene);
        }
        // only the scene's own directory is visible (the key's input rule), never the whole project or .mosio/
        let inputs = match r.scene.split_once('/') {
            Some((top, _)) => {
                let dir = proj.join(top);
                if !std::fs::symlink_metadata(&dir)?.is_dir() {
                    bail!("E_BLENDER_PATH: {top} (the scene directory of render '{}') must be a real directory, not a symlink", r.id);
                }
                dir
            }
            None => scene,
        };
        c.args(["--ro-bind".as_ref(), install.as_os_str(), install.as_os_str()]);
        c.args(["--ro-bind".as_ref(), inputs.as_os_str(), inputs.as_os_str()]);
        // the models of a declarative scene: each host-verified GLB, read-only (a model inside the scene directory is
        // already visible through that directory's bind)
        for m in models.iter().filter(|m| !m.starts_with(&inputs)) {
            if !m.starts_with(&proj) {
                bail!("E_BLENDER_PATH: model {} resolves outside the project", m.display());
            }
            c.args(["--ro-bind".as_ref(), m.as_os_str(), m.as_os_str()]);
        }
        c.args(["--ro-bind".as_ref(), driver.as_os_str(), driver.as_os_str()]);
        c.args(["--ro-bind".as_ref(), job_json.as_os_str(), job_json.as_os_str()]);
        c.args([
            "--dev",
            "/dev",
            "--proc",
            "/proc",
            "--tmpfs",
            "/tmp",
            "--tmpfs",
            "/home",
            "--unshare-all",
            "--unshare-user",
            "--disable-userns",
            "--cap-drop",
            "ALL",
            "--die-with-parent",
            "--new-session",
            "--setenv",
            "HOME",
            "/tmp",
        ]);
        // the renderer's only writable path (a per-launch scratch dir under the host's temp dir). It is bound AFTER
        // `--tmpfs /tmp`: bound before, the jail's fresh /tmp would hide it and frames would land in the jail only.
        c.args(["--bind".as_ref(), out_dir.as_os_str(), out_dir.as_os_str()]);
        c.arg(&bin);
        c
    } else {
        let mut c = Command::new(&bin);
        c.env("HOME", out_dir.parent().unwrap_or(out_dir));
        c
    };
    cmd.args(&args);
    cmd.env_clear().env("PATH", "/usr/bin:/bin").env("LANG", "C.UTF-8");
    if !sandboxed {
        cmd.env("HOME", out_dir.parent().unwrap_or(out_dir));
    }
    Ok(cmd)
}
