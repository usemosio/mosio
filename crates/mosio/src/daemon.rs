//! The render daemon. With `MOSIO_DAEMON=1`, `mosio render <project>` hands the render to a background mosio for
//! that project, started on first use. The daemon keeps Chromium warm between renders (`browser_pool`) and exits on
//! its own after `MOSIO_DAEMON_IDLE_S` seconds without a render (default 600).
//!
//! The daemon runs the very command the client was given (same binary, same argument parsing, same render code),
//! with the client's working directory and environment. Its stdout document and progress lines are sent back and the
//! client prints them as its own, with the same exit code: a caller sees no difference except the time.
//!
//! - **One daemon per project**, described by `<project>/.mosio/daemon.json` (pid, loopback port, token, identity;
//!   owner-only on Unix). A request carries the token; a connection without it is closed.
//! - **Identity**: the mosio binary (its stat identity, `binid`) and the environment variables that steer a render.
//!   A client with another identity (a new build, other `MOSIO_*` settings) asks the old daemon to exit and starts
//!   its own, so a daemon never renders with settings its client does not have.
//! - **One render at a time.** A client that finds the daemon busy renders in its own process.
//! - **Cancel**: Ctrl-C (or a closed connection) cancels the render and then ends the daemon, as it ends a local
//!   render; the next render starts a new daemon.
//! - The daemon never holds the project's directory as its working directory between renders.

use crate::lifecycle::LockRecover;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const STATE: &str = ".mosio/daemon.json";
/// The argument that starts a daemon (`mosio __daemon <project>`).
pub const SERVE_ARG: &str = "__daemon";

/// Environment variables (exact names, or prefixes ending in `_`) that are part of a daemon's identity.
const ENV_KEYS: &[&str] = &[
    "MOSIO_",
    "MNEXT_GL",
    "MNEXT_GL_",
    "VK_",
    "LD_LIBRARY_PATH",
    "PATH",
    "HOME",
    "USERPROFILE",
    "LOCALAPPDATA",
    "APPDATA",
    "XDG_",
    "LANG",
    "LC_",
    "TZ",
    "TMPDIR",
    "TEMP",
    "TMP",
    "FONTCONFIG_",
    "DISPLAY",
    "WAYLAND_DISPLAY",
];

/// Who may talk to a daemon and with which settings it renders.
fn identity() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let mut vars: Vec<(String, String)> = std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.to_string_lossy().into_owned())))
        .filter(|(k, _)| ENV_KEYS.iter().any(|p| if p.ends_with('_') { k.starts_with(p) } else { k == p }))
        // these only switch the daemon itself on and tune its lifetime
        .filter(|(k, _)| k != "MOSIO_DAEMON" && k != "MOSIO_DAEMON_IDLE_S")
        .collect();
    vars.sort();
    let doc = json!({ "exe": crate::binid::file_identity(&exe)?, "env": vars });
    Some(blake3::hash(doc.to_string().as_bytes()).to_hex()[..32].to_string())
}

fn state_path(project: &Path) -> PathBuf {
    project.join(STATE)
}

fn read_state(project: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(state_path(project)).ok()?).ok()
}

fn connect(st: &Value) -> Option<TcpStream> {
    let port = u16::try_from(st["port"].as_u64()?).ok()?;
    let s = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), Duration::from_millis(300)).ok()?;
    s.set_nodelay(true).ok()?;
    Some(s)
}

fn send(w: &mut impl Write, v: &Value) -> std::io::Result<()> {
    let mut line = v.to_string();
    line.push('\n');
    w.write_all(line.as_bytes())?;
    w.flush()
}

// ---------------------------------------------------------------------------------------------------- client

/// Hand this command to the project's daemon when `MOSIO_DAEMON=1` and it is a local render. None: run it here
/// (not a render, daemon off, busy or not startable); Some: the daemon ran it and this is the exit code.
pub fn client() -> Option<ExitCode> {
    if std::env::var_os("MOSIO_DAEMON").is_none_or(|v| v != "1") {
        return None;
    }
    let argv: Vec<String> = std::env::args_os().map(|a| a.into_string().ok()).collect::<Option<_>>()?;
    let project = crate::cli::daemon_project(&argv)?;
    let project = std::fs::canonicalize(project).ok()?;
    let me = identity()?;
    let cwd = std::env::current_dir().ok()?;
    for attempt in 0..2 {
        if let Some(st) = read_state(&project) {
            if st["identity"].as_str() == Some(me.as_str()) {
                if let Some(conn) = connect(&st) {
                    match forward(conn, &st, &me, &argv, &cwd) {
                        Forward::Done(code) => return Some(code),
                        Forward::Busy => return None,
                        Forward::Gone => {}
                    }
                }
            } else if let Some(mut conn) = connect(&st) {
                // another build or other settings: that daemon steps aside
                let _ = send(&mut conn, &json!({ "token": st["token"], "quit": true }));
            }
        }
        if attempt == 0 && !start(&project, &me) {
            return None;
        }
    }
    None
}

enum Forward {
    Done(ExitCode),
    /// another render is running there
    Busy,
    /// no daemon answered (stale state file): start one
    Gone,
}

fn forward(conn: TcpStream, st: &Value, me: &str, argv: &[String], cwd: &Path) -> Forward {
    let mut w = match conn.try_clone() {
        Ok(w) => w,
        Err(_) => return Forward::Gone,
    };
    let req = json!({ "token": st["token"], "identity": me, "argv": argv, "cwd": cwd });
    if send(&mut w, &req).is_err() {
        return Forward::Gone;
    }
    let _ = conn.set_read_timeout(Some(Duration::from_millis(200)));
    let mut r = BufReader::new(conn);
    let mut accepted = false;
    let mut cancel_sent = false;
    let started = Instant::now();
    let mut line = String::new();
    loop {
        if crate::lifecycle::global().is_cancelled() && accepted && !cancel_sent {
            cancel_sent = send(&mut w, &json!({ "cancel": true })).is_ok();
        }
        line.clear();
        match r.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                // a daemon answers the request at once; one that does not is not serving
                if !accepted && started.elapsed() > Duration::from_secs(3) {
                    return Forward::Gone;
                }
                continue;
            }
            Err(_) => break,
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        if v["accepted"] == true {
            accepted = true;
        } else if v["busy"] == true || v["stale"] == true {
            return if v["busy"] == true { Forward::Busy } else { Forward::Gone };
        } else if let Some(t) = v["o"].as_str() {
            println!("{t}");
        } else if let Some(t) = v["e"].as_str() {
            eprintln!("{t}");
        } else if let Some(c) = v["exit"].as_u64() {
            return Forward::Done(ExitCode::from(c as u8));
        }
    }
    if !accepted {
        return Forward::Gone;
    }
    // the daemon died during the render: the outcome is unknown, so it is a failure (as a crash of this process)
    let code = if crate::lifecycle::global().is_cancelled() { "E_CANCELLED" } else { "E_DAEMON" };
    let _ =
        crate::cli::print(&json!({ "ok": false, "code": code, "error": format!("{code}: the render daemon stopped during the render") }));
    Forward::Done(ExitCode::from(if code == "E_CANCELLED" { 130 } else { 2 }))
}

/// Start a daemon for `project` and wait until it is listening (at most 5 s).
fn start(project: &Path, me: &str) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let mut cmd = std::process::Command::new(exe);
    cmd.arg(SERVE_ARG)
        .arg(project)
        .current_dir(std::env::temp_dir())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    crate::platform::detach_command(&mut cmd);
    if cmd.spawn().is_err() {
        return false;
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if read_state(project).is_some_and(|st| st["identity"].as_str() == Some(me)) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

// ---------------------------------------------------------------------------------------------------- daemon

/// `mosio __daemon <project>`: serve renders of `project` until idle.
pub fn serve(project: &Path) -> ExitCode {
    match serve_inner(project) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::from(2),
    }
}

fn idle_limit() -> Duration {
    let s = std::env::var("MOSIO_DAEMON_IDLE_S").ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(600);
    Duration::from_secs(s.max(1))
}

fn serve_inner(project: &Path) -> Result<()> {
    let project = std::fs::canonicalize(project)?;
    let me = identity().context("E_DAEMON: no identity")?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let mut raw = [0u8; 16];
    crate::platform::fill_random(&mut raw)?;
    let token: String = raw.iter().map(|b| format!("{b:02x}")).collect();
    let pid = std::process::id();
    let state = json!({ "pid": pid, "port": port, "token": token, "identity": me });
    write_state(&project, &state)?;
    crate::browser_pool::install(crate::browser_pool::BrowserPool::new(8)?);
    let busy = Arc::new(AtomicBool::new(false));
    let last = Arc::new(Mutex::new(Instant::now()));
    let quit = Arc::new(AtomicBool::new(false));
    let limit = idle_limit();
    loop {
        if quit.load(Ordering::SeqCst) || crate::lifecycle::global().is_cancelled() && !busy.load(Ordering::SeqCst) {
            break;
        }
        // someone else took the project's daemon slot, or the project is gone
        if read_state(&project).is_none_or(|st| st["pid"].as_u64() != Some(pid as u64)) {
            break;
        }
        if !busy.load(Ordering::SeqCst) && last.lock_or_recover().elapsed() > limit {
            break;
        }
        match listener.accept() {
            Ok((conn, _)) => {
                let _ = handle(conn, &token, &me, &busy, &last, &quit);
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(25)),
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    // wait for a render in progress to end (it was cancelled, or this is a quit request)
    while busy.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(25));
    }
    if let Some(p) = crate::browser_pool::current() {
        p.clear();
    }
    if read_state(&project).is_some_and(|st| st["pid"].as_u64() == Some(pid as u64)) {
        let _ = std::fs::remove_file(state_path(&project));
    }
    Ok(())
}

fn write_state(project: &Path, st: &Value) -> Result<()> {
    let path = state_path(project);
    let dir = path.parent().context("E_DAEMON: state path")?;
    std::fs::create_dir_all(dir)?;
    let tmp = tempfile::NamedTempFile::new_in(dir)?;
    #[cfg(unix)]
    crate::platform::set_mode(tmp.path(), 0o600);
    std::fs::write(tmp.path(), st.to_string())?;
    tmp.persist(&path)?;
    Ok(())
}

/// One connection: a request for a render, or a request to step aside. Never blocks the accept loop for a render.
fn handle(
    conn: TcpStream,
    token: &str,
    me: &str,
    busy: &Arc<AtomicBool>,
    last: &Arc<Mutex<Instant>>,
    quit: &Arc<AtomicBool>,
) -> Result<()> {
    conn.set_nonblocking(false)?;
    conn.set_nodelay(true)?;
    conn.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut w = conn.try_clone()?;
    let mut r = BufReader::new(conn);
    let mut line = String::new();
    r.read_line(&mut line)?;
    let req: Value = serde_json::from_str(&line)?;
    if !same(req["token"].as_str().unwrap_or(""), token) {
        bail!("E_DAEMON: bad token");
    }
    if req["quit"] == true {
        quit.store(true, Ordering::SeqCst);
        return Ok(());
    }
    if req["identity"].as_str() != Some(me) {
        quit.store(true, Ordering::SeqCst);
        return Ok(send(&mut w, &json!({ "stale": true }))?);
    }
    if busy.swap(true, Ordering::SeqCst) {
        return Ok(send(&mut w, &json!({ "busy": true }))?);
    }
    let argv: Vec<String> = serde_json::from_value(req["argv"].clone())?;
    let cwd = PathBuf::from(req["cwd"].as_str().unwrap_or("."));
    send(&mut w, &json!({ "accepted": true }))?;
    let (busy, last) = (busy.clone(), last.clone());
    std::thread::Builder::new().name("mosio-daemon-render".into()).spawn(move || {
        run_request(r, w, &argv, &cwd);
        *last.lock_or_recover() = Instant::now();
        busy.store(false, Ordering::SeqCst);
    })?;
    Ok(())
}

/// Constant-time comparison of the token.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn run_request(mut r: BufReader<TcpStream>, w: TcpStream, argv: &[String], cwd: &Path) {
    let w = Arc::new(Mutex::new(w));
    let out = w.clone();
    crate::cli::set_sink(Some(Arc::new(move |stderr: bool, text: &str| {
        let _ = send(&mut *out.lock_or_recover(), &if stderr { json!({ "e": text }) } else { json!({ "o": text }) });
    })));
    // a cancel from the client, or the client gone, cancels the render
    let done = Arc::new(AtomicBool::new(false));
    let d = done.clone();
    let _ = r.get_ref().set_read_timeout(Some(Duration::from_millis(200)));
    let watcher = std::thread::spawn(move || {
        let mut line = String::new();
        while !d.load(Ordering::SeqCst) {
            line.clear();
            match r.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) if line.contains("\"cancel\"") => break,
                Ok(_) => {}
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                Err(_) => break,
            }
        }
        if !d.load(Ordering::SeqCst) {
            crate::lifecycle::global().cancel();
        }
    });
    let code = if std::env::set_current_dir(cwd).is_ok() {
        let args: Vec<std::ffi::OsString> = argv.iter().map(Into::into).collect();
        match std::panic::catch_unwind(|| crate::outcome(crate::cli::run_from(args))) {
            Ok(c) => c,
            Err(_) => {
                // a panic may leave shared state behind (its document was printed by the hook): this daemon ends
                crate::lifecycle::global().cancel();
                101
            }
        }
    } else {
        let _ =
            crate::cli::print(&json!({ "ok": false, "code": "E_DAEMON", "error": format!("E_DAEMON: cannot enter {}", cwd.display()) }));
        2
    };
    let _ = std::env::set_current_dir(std::env::temp_dir());
    crate::cli::set_sink(None);
    // `done` first: the client closes the connection once it has the exit code, which is not a cancel
    done.store(true, Ordering::SeqCst);
    let _ = send(&mut *w.lock_or_recover(), &json!({ "exit": code }));
    drop(watcher);
}
