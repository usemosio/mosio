//! Running the Core: `mosio <args>` as a child of the Studio host. Every command prints one JSON document. A cancel flag,
//! a deadline, bounded output, the whole process group stopped on cancel (SIGTERM, then SIGKILL after a grace period).
//! This is how the host reaches every engine action in this phase: it spawns this same binary (the Node host did the
//! same). The commands that only read or write one project's files (`log`, `commit`, the notes writes and reads that
//! start no browser) run in this process instead, through the functions `mosio` itself runs for them: no spawn, no CLI
//! start-up, the same JSON and the same typed errors. Anything else is spawned, as is every command when the Core binary
//! is not this executable (a Core override).

use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct CoreError {
    pub code: String,
    pub message: String,
    pub details: Option<Value>,
}

impl CoreError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        CoreError { code: code.into(), message: message.into(), details: None }
    }
}

impl std::fmt::Display for CoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for CoreError {}

#[derive(Clone)]
pub struct Core {
    pub bin: PathBuf,
    pub lock: Option<PathBuf>,
}

/// every live child process group id, so shutdown can stop them all
static LIVE: Mutex<Vec<u32>> = Mutex::new(Vec::new());

pub fn kill_all_children() {
    let pids: Vec<u32> = LIVE.lock().map_or_default(|g| g.clone());
    for p in pids {
        signal_group(p, false);
    }
}

#[cfg(unix)]
fn signal_group(pid: u32, hard: bool) {
    let sig = if hard { libc::SIGKILL } else { libc::SIGTERM };
    // SAFETY: kill(2) with a pid this process spawned as its own process group leader; no memory is touched.
    unsafe {
        if let Ok(p) = i32::try_from(pid) {
            libc::kill(-p, sig);
            libc::kill(p, sig);
        }
    }
}

/// Windows has no signals: `taskkill /T /F` ends the child and everything it started. (Every child also sits in mosio's
/// kill-on-close job object, `platform::init`, so none of them outlives the host.)
#[cfg(not(unix))]
fn signal_group(pid: u32, _hard: bool) {
    let mut c = Command::new("taskkill");
    c.args(["/PID", &pid.to_string(), "/T", "/F"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    crate::platform::harden_command(&mut c);
    let _ = c.status();
}

/// Called with each stderr line of a child.
pub type LineHook = Arc<dyn Fn(&str) + Send + Sync>;

pub struct RunOpts {
    pub timeout: Duration,
    pub max_bytes: usize,
    pub cancel: Option<Arc<AtomicBool>>,
    pub on_stderr_line: Option<LineHook>,
    /// written to stdin, then closed
    pub input: Option<String>,
}

impl Default for RunOpts {
    fn default() -> Self {
        RunOpts { timeout: Duration::from_mins(30), max_bytes: 32 * 1024 * 1024, cancel: None, on_stderr_line: None, input: None }
    }
}

/// The `mosio` subcommands the host may run for a request. Anything else is refused before a process starts, so a
/// handler bug can never reach `studio`, `mcp`, `login` or another command that has side effects outside a project.
const ALLOWED_SUBCOMMANDS: &[&str] = &[
    "check",
    "commit",
    "diff",
    "edit",
    "inspect",
    "log",
    "media",
    "merge",
    "notes",
    "plan",
    "preview",
    "render",
    "rollback",
    "scene",
    "scene-meta",
    "scene-move",
    "show",
    "take",
    "text-runs",
    "time-point",
    "times",
    "videos",
];

/// True when `bin` is the running executable: only then is the Core this very code, so a command may run in-process.
fn is_this_binary(bin: &Path) -> bool {
    static ME: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    let me = ME.get_or_init(|| std::env::current_exe().and_then(|p| p.canonicalize()).ok());
    me.is_some() && bin.canonicalize().ok().as_ref() == me.as_ref()
}

/// Stack for the in-process run: the CLI's argument parser is a deep recursion that a request thread's default stack
/// does not hold in a debug build, as the main thread's does.
const IN_PROCESS_STACK: usize = 16 << 20;

/// `mosio <args>` run in this process: its document, or the typed error the CLI would print (`code`, `error`). `None`
/// when the command is not one of the in-process ones. It runs on a thread of its own (a panic there is an
/// `E_INTERNAL`, never a dead request thread).
fn run_in_process(args: &[String]) -> Option<Result<Value, CoreError>> {
    let ran = std::thread::scope(|s| {
        let t = std::thread::Builder::new()
            .name("mosio-in-process".into())
            .stack_size(IN_PROCESS_STACK)
            .spawn_scoped(s, || crate::cli::run_in_process(args));
        t.ok().map(|t| t.join())
    });
    let r = match ran {
        Some(Ok(r)) => r?,
        Some(Err(_)) => Some(Err(anyhow::anyhow!("E_INTERNAL: mosio {} panicked", args.first().map_or("", String::as_str))))?,
        None => return None,
    };
    Some(r.map_err(|e| core_error(&e)))
}

/// The typed error the CLI would print for `e`: its `code` and its text.
fn core_error(e: &anyhow::Error) -> CoreError {
    let code = crate::render::error_code(e).unwrap_or_else(|| "E_INTERNAL".into());
    CoreError::new(&code, format!("{e:#}"))
}

/// A binary that was just written can be "busy" for a moment while another thread's fork still holds its write handle
/// (ETXTBSY): try again a few times before giving up.
fn spawn_retrying(c: &mut Command) -> std::io::Result<std::process::Child> {
    let mut tries = 0;
    loop {
        match c.spawn() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 10 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(20 * tries));
            }
            r => return r,
        }
    }
}

fn allowed(sub: &str) -> bool {
    ALLOWED_SUBCOMMANDS.contains(&sub)
}

impl Core {
    /// The Core's working-tree token (the `tree` of `mosio log`), without the history `log` also reads.
    pub fn tree_token(&self, dir: &Path) -> Result<String, CoreError> {
        if is_this_binary(&self.bin) {
            return crate::revision::tree_token(dir).map_err(|e| core_error(&e));
        }
        let v = self.log_of(dir)?;
        v.get("tree")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| CoreError::new("E_INTERNAL", "the Core did not report a tree token"))
    }

    /// The log line of revision `id` and the current head, without reading the whole history (`None`: not in it).
    pub fn revision_entry(&self, dir: &Path, id: &str) -> Result<(Option<Value>, Option<String>), CoreError> {
        if is_this_binary(&self.bin) {
            let st = crate::revision::Store::open(dir).map_err(|e| core_error(&e))?;
            return Ok((st.log_entry(id), st.head()));
        }
        let v = self.log_of(dir)?;
        let entry = v
            .get("revisions")
            .and_then(Value::as_array)
            .and_then(|l| l.iter().find(|e| e.get("id").and_then(Value::as_str) == Some(id)))
            .cloned();
        Ok((entry, v.get("head").and_then(Value::as_str).map(str::to_string)))
    }

    fn log_of(&self, dir: &Path) -> Result<Value, CoreError> {
        self.run(&["log".to_string(), dir.display().to_string()], RunOpts { timeout: Duration::from_secs(60), ..RunOpts::default() })
    }

    pub fn run(&self, args: &[String], opts: RunOpts) -> Result<Value, CoreError> {
        let name = args.first().map_or("", String::as_str).to_string();
        if !allowed(&name) {
            return Err(CoreError::new("E_FORBIDDEN", format!("mosio {name} is not available through the Studio host")));
        }
        if opts.cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err(CoreError::new("E_CANCELLED", format!("mosio {name} cancelled before start")));
        }
        if is_this_binary(&self.bin)
            && let Some(r) = run_in_process(args)
        {
            return r;
        }
        let mut c = Command::new(&self.bin);
        if let Some(l) = &self.lock {
            c.arg("--lock").arg(l);
        }
        c.args(args).stdin(if opts.input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            c.process_group(0);
            // the child dies with the host, even when the host is killed
            #[cfg(target_os = "linux")]
            // SAFETY: only async-signal-safe prctl(2) between fork and exec; no allocation, no locks.
            unsafe {
                c.pre_exec(|| {
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                    Ok(())
                });
            }
        }
        // its own process group (Ctrl-C reaches mosio only) and a place in mosio's kill-on-close job
        #[cfg(not(unix))]
        crate::platform::harden_command(&mut c);
        let mut child =
            spawn_retrying(&mut c).map_err(|e| CoreError::new("E_CORE_SPAWN", format!("cannot run {}: {e}", self.bin.display())))?;
        let pid = child.id();
        if let Ok(mut l) = LIVE.lock() {
            l.push(pid);
        }
        if let (Some(text), Some(mut stdin)) = (opts.input.clone(), child.stdin.take()) {
            std::thread::spawn(move || {
                let _ = stdin.write_all(text.as_bytes());
            });
        }
        let overflow = Arc::new(AtomicBool::new(false));
        let max = opts.max_bytes;
        let mut out = child.stdout.take();
        let ov = overflow.clone();
        let out_t = std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(o) = out.as_mut() {
                let mut chunk = [0u8; 64 * 1024];
                loop {
                    let n = match o.read(&mut chunk) {
                        Ok(n) => n,
                        // a signal interrupted the read (more likely on macOS): not the end of the output
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    };
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    if buf.len() > max {
                        ov.store(true, Ordering::Relaxed);
                        break;
                    }
                }
            }
            buf
        });
        let err = child.stderr.take();
        let cb = opts.on_stderr_line.clone();
        let err_t = std::thread::spawn(move || {
            let mut tail = String::new();
            if let Some(e) = err {
                for line in BufReader::new(e).split(b'\n').map_while(Result::ok) {
                    let line = String::from_utf8_lossy(&line).to_string();
                    if let Some(cb) = &cb
                        && !line.is_empty()
                        && line.len() <= 65_536
                    {
                        cb(&line);
                    }
                    tail.push_str(&line);
                    tail.push('\n');
                    if tail.len() > 8000 {
                        let cut = tail.len() - 4000;
                        tail = tail[tail.ceil_char_boundary(cut)..].to_string();
                    }
                }
            }
            tail
        });
        let started = Instant::now();
        let mut failure: Option<CoreError> = None;
        let mut term_at: Option<Instant> = None;
        // a waiter thread reports the exit at once; this thread wakes every 15 ms only to check cancel, deadline and output size
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = done_tx.send(child.wait());
        });
        let status = loop {
            match done_rx.recv_timeout(Duration::from_millis(15)) {
                Ok(r) => break r.ok(),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break None,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            }
            if failure.is_none() {
                if opts.cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
                    failure = Some(CoreError::new("E_CANCELLED", format!("mosio {name} cancelled")));
                } else if started.elapsed() > opts.timeout {
                    failure = Some(CoreError::new("E_TIMEOUT", format!("mosio {name} exceeded {} ms", opts.timeout.as_millis())));
                } else if overflow.load(Ordering::Relaxed) {
                    failure = Some(CoreError::new("E_CORE_OUTPUT_TOO_LARGE", format!("mosio {name} printed more than {max} bytes")));
                }
                if failure.is_some() {
                    signal_group(pid, false);
                    term_at = Some(Instant::now());
                }
            } else if term_at.is_some_and(|t| t.elapsed() > Duration::from_secs(5)) {
                signal_group(pid, true);
                term_at = None;
            }
        };
        if let Ok(mut l) = LIVE.lock() {
            l.retain(|p| *p != pid);
        }
        let stdout = out_t.join().unwrap_or_default();
        let tail = err_t.join().unwrap_or_default();
        if let Some(f) = failure {
            return Err(f);
        }
        let code = status.and_then(|s| s.code());
        let text = String::from_utf8_lossy(&stdout).trim().to_string();
        let json: Option<Value> = if text.is_empty() { None } else { serde_json::from_str(&text).ok() };
        // exit 1 = a command that ran and reports ok:false (check/inspect findings); 2 = error; 130 = clean cancel
        if let Some(j) = &json {
            if code != Some(2) && code != Some(130) {
                return Ok(j.clone());
            }
            if j.get("ok") == Some(&Value::Bool(false)) {
                let mut e = CoreError::new(
                    j.get("code").and_then(Value::as_str).unwrap_or("E_INTERNAL"),
                    j.get("error").and_then(Value::as_str).unwrap_or("core error"),
                );
                e.details = Some(serde_json::json!({ "argv": args }));
                return Err(e);
            }
        }
        let tail: String = tail.chars().rev().take(800).collect::<Vec<_>>().into_iter().rev().collect();
        Err(CoreError::new("E_CORE", format!("mosio {name} exited {}: {tail}", code.map_or("by signal".to_string(), |c| c.to_string()))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_listed_subcommands_run() {
        assert!(allowed("render"));
        assert!(allowed("notes"));
        for s in ["studio", "mcp", "login", "", "render ", "../render", "--help"] {
            assert!(!allowed(s), "{s:?}");
        }
    }

    #[test]
    fn a_forbidden_subcommand_is_refused_before_spawning() {
        let core = Core { bin: "/nonexistent/mosio".into(), lock: None };
        let e = core.run(&["studio".to_string()], RunOpts::default()).unwrap_err();
        assert_eq!(e.code, "E_FORBIDDEN");
    }

    #[test]
    fn an_allowed_subcommand_with_a_missing_binary_is_a_spawn_error() {
        let core = Core { bin: "/nonexistent/mosio".into(), lock: None };
        let e = core.run(&["check".to_string()], RunOpts::default()).unwrap_err();
        assert_eq!(e.code, "E_CORE_SPAWN");
    }

    fn fixture(dir: &Path) {
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::write(
            dir.join("mosio.json"),
            r#"{"mosio":1,"name":"t","width":640,"height":360,"fps":30,"scenes":[{"id":"a","src":"scenes/a.html","frames":90}]}"#,
        )
        .unwrap();
        std::fs::write(dir.join("scenes/a.html"), "<h1 data-mosio-id=\"a/title\">Hello</h1>").unwrap();
    }

    /// the document without what differs between two runs: clock times, revision ids and the tree token they hash
    fn stable(mut v: Value) -> Value {
        if let Some(o) = v.as_object_mut() {
            o.remove("revision");
            o.remove("tree");
            if let Some(n) = o.get_mut("note").and_then(Value::as_object_mut) {
                n.remove("created");
                n.remove("updated");
                n.remove("revision");
            }
        }
        v
    }

    /// what `mosio <args>` computes: the CLI's own parse and dispatch, on a big stack as the main thread has
    fn via_cli(args: &[String]) -> Result<Value, String> {
        use clap::Parser;
        let argv: Vec<String> = std::iter::once("mosio".to_string()).chain(args.iter().cloned()).collect();
        std::thread::Builder::new()
            .stack_size(IN_PROCESS_STACK)
            .spawn(move || match crate::cli::dispatch(&crate::cli::Cli::try_parse_from(argv).unwrap()) {
                Ok(crate::cli::Step::Value(v)) => Ok(v),
                Ok(crate::cli::Step::Exit(_)) => Err("exit".to_string()),
                Err(e) => Err(format!("{e:#}")),
            })
            .unwrap()
            .join()
            .unwrap()
    }

    #[test]
    fn a_note_added_in_process_is_the_json_the_cli_prints() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = (tmp.path().join("cli"), tmp.path().join("inproc"));
        for d in [&a, &b] {
            fixture(d);
            let commit = vec!["commit".to_string(), d.display().to_string(), "--message=base".into()];
            via_cli(&commit).unwrap();
        }
        let add = |d: &Path| -> Vec<String> {
            let shape = r#"--shape={"kind":"box","rect":{"x":1,"y":2,"width":30,"height":40}}"#;
            [
                "notes",
                "add",
                &d.display().to_string(),
                "--frame=20",
                shape,
                "--text=-50% is too loud",
                "--defer-capture",
                "--author=human:studio",
            ]
            .map(String::from)
            .to_vec()
        };
        let from_cli = via_cli(&add(&a)).unwrap();
        let in_process = run_in_process(&add(&b)).unwrap().unwrap();
        assert_eq!(from_cli["note"]["id"], "n1");
        assert_eq!(from_cli["capture"], "pending");
        assert_eq!(stable(in_process), stable(from_cli));
        // a refusal carries the CLI's code and text
        let reply = |d: &Path| ["notes", "reply", &d.display().to_string(), "n9", "--text=x"].map(String::from).to_vec();
        let cli_err = via_cli(&reply(&a)).unwrap_err().replace(&a.display().to_string(), "P");
        let e = run_in_process(&reply(&b)).unwrap().unwrap_err();
        assert_eq!(e.code, "E_NOTE_NOT_FOUND");
        assert_eq!(e.message.replace(&b.display().to_string(), "P"), cli_err);
    }

    #[test]
    fn only_a_command_without_a_browser_runs_in_process() {
        assert!(run_in_process(&["render".to_string(), "/x".into()]).is_none());
        assert!(run_in_process(&["notes".to_string(), "add".into(), "/x".into(), "--frame=1".into(), "--text=t".into()]).is_none());
        assert!(run_in_process(&["notes".to_string(), "no-such".into()]).is_none());
    }
}
