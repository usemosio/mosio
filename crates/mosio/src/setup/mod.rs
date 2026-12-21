//! `mosio setup`: download the pinned toolchain (Chromium, a static FFmpeg, Inter and the emoji font, the scene
//! libraries) into `$MOSIO_HOME` and check every file against the SHA-256 in toolchain.lock.json. Same layout and
//! checks as the npm launcher did before, with no Node. Idempotent: what is present and verified is left alone.

mod error;
mod fetch;
mod install;
mod lock;

use anyhow::Result;
use clap::Args;
use error::SetupError;
use fetch::has_sha;
pub(crate) use fetch::status_unreachable;
use lock::Lock;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

pub(crate) type Log = dyn Fn(&str);
type Step<'a> = (&'a str, bool, &'a dyn Fn() -> std::result::Result<install::Done, SetupError>);

#[derive(Args, Debug)]
#[command(after_help = "Prints one JSON document on stdout; progress goes to stderr.\n\
It needs no root, curl, unzip or xz. MOSIO_HOME is where it goes (default: the per-user data directory).\n\
MOSIO_NO_FETCH=1 stops the npm launcher from downloading on first use.")]
pub(crate) struct SetupArgs {
    /// only report what is installed (nothing is downloaded)
    #[arg(long)]
    check: bool,
    /// download again even when present
    #[arg(long)]
    force: bool,
    /// keep the FFmpeg you have (the pinned Debian package, or another build: mosio doctor says if it matches)
    #[arg(long)]
    no_ffmpeg: bool,
    /// skip the Inter and emoji fonts
    #[arg(long)]
    no_fonts: bool,
    /// skip Chromium
    #[arg(long)]
    no_browser: bool,
    /// skip the scene libraries (a project that declares one then fails to render)
    #[arg(long)]
    no_libraries: bool,
}

/// Where everything goes below `$MOSIO_HOME`.
pub(crate) struct Layout {
    pub chrome_dir: PathBuf,
    pub chrome: PathBuf,
    pub ffmpeg_bin: PathBuf,
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    pub font_file: PathBuf,
    pub emoji_file: Option<PathBuf>,
    pub font_conf: PathBuf,
}

impl Layout {
    pub(crate) fn new(home: &Path, lock: &Lock) -> Layout {
        let chrome_dir = home.join("browsers").join(format!("chrome-headless-shell-{}", lock.chrome.version));
        let ffmpeg_bin = home.join("ffmpeg").join("bin");
        let exe = std::env::consts::EXE_SUFFIX;
        Layout {
            chrome: chrome_dir.join(&lock.chrome.binary_relpath),
            chrome_dir,
            ffmpeg: ffmpeg_bin.join(format!("ffmpeg{exe}")),
            ffprobe: ffmpeg_bin.join(format!("ffprobe{exe}")),
            ffmpeg_bin,
            font_file: home.join("fonts").join(&lock.font.file),
            emoji_file: lock.emoji.as_ref().map(|e| home.join("fonts").join(&e.file)),
            font_conf: home.join("fontconfig").join("fonts.conf"),
        }
    }
}

/// A progress callback for one download: MB, percent and speed every 1.5 s, so a slow connection never looks like a hang.
pub(crate) fn progress<'a>(label: &'a str, log: &'a Log) -> impl FnMut(u64, u64) + 'a {
    let start = Instant::now();
    let mut last = start;
    move |bytes, total| {
        if last.elapsed().as_millis() < 1500 && bytes != total {
            return;
        }
        last = Instant::now();
        let mb = |n: u64| n as f64 / 1_048_576.0;
        let pct = if total > 0 { format!(" of {:.1} MB ({}%)", mb(total), bytes * 100 / total) } else { String::new() };
        let secs = start.elapsed().as_secs_f64();
        let rate = if secs >= 1.0 { format!(", {:.1} MB/s", mb(bytes) / secs) } else { String::new() };
        log(&format!("  {label}: {:.1} MB{pct}{rate}", mb(bytes)));
    }
}

/// The per-user home when `$MOSIO_HOME` is not set: `%LOCALAPPDATA%\mosio\home`, else `$XDG_DATA_HOME` or `~/.local/share`.
pub(crate) fn default_home() -> Option<PathBuf> {
    let data = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from).or_else(|| std::env::home_dir().map(|h| h.join("AppData").join("Local")))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::home_dir().map(|h| h.join(".local").join("share")))
    };
    data.map(|d| d.join("mosio").join("home"))
}

/// `$MOSIO_HOME`, else the default home.
fn home() -> Result<PathBuf> {
    std::env::var_os("MOSIO_HOME")
        .map(PathBuf::from)
        .or_else(default_home)
        .ok_or_else(|| anyhow::anyhow!("E_SETUP: cannot tell where to install: set MOSIO_HOME"))
}

/// Used by `main`: with no `$MOSIO_HOME`, the default home counts once `mosio setup` has been run in it.
pub(crate) fn default_home_if_set_up() -> Option<PathBuf> {
    default_home().filter(|h| h.join(STAMP).is_file())
}

/// The lock: an explicit one, a file next to the binary or in `$MOSIO_HOME`, else the one built into this binary.
fn load_lock(explicit: Option<&Path>) -> std::result::Result<(Lock, Option<PathBuf>), SetupError> {
    let path = explicit.map(Path::to_path_buf).or_else(|| std::env::var_os("MOSIO_LOCK").map(PathBuf::from));
    match path.map(Ok).unwrap_or_else(|| crate::doctor::find_lock(None)) {
        Ok(p) => {
            let text = std::fs::read_to_string(&p).map_err(|e| SetupError::io(&p, e))?;
            Ok((Lock::parse(&text)?, Some(p)))
        }
        Err(_) => Ok((Lock::parse(lock::EMBEDDED)?, None)),
    }
}

fn run_out(cmd: &str, args: &[&str]) -> Option<std::process::Output> {
    Command::new(cmd).args(args).output().ok().filter(|o| o.status.success())
}

fn system_ffmpeg_is_pinned(lock: &Lock) -> bool {
    let first = |o: std::process::Output| String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or_default().to_string();
    run_out("ffmpeg", &["-hide_banner", "-version"])
        .is_some_and(|o| !lock.debian_ffmpeg_line.is_empty() && first(o).starts_with(&lock.debian_ffmpeg_line))
        && run_out("ffprobe", &["-hide_banner", "-version"]).is_some()
}

fn fc_has(family: &str) -> bool {
    run_out("fc-list", &[&format!(":family={family}")]).is_some_and(|o| !String::from_utf8_lossy(&o.stdout).trim().is_empty())
}

pub(crate) fn system_has_inter() -> bool {
    fc_has("Inter")
}

fn system_has_emoji(lock: &Lock) -> bool {
    lock.emoji.as_ref().is_none_or(|e| fc_has(&e.family))
}

fn libs_installed(home: &Path, lock: &Lock) -> bool {
    lock.libraries.iter().all(|(n, l)| has_sha(&home.join("lib").join(format!("{n}@{}", l.version)).join(l.file()), &l.file_sha256))
}

/// What is installed, without downloading anything. Hashes every file (a few hundred MB: about a second).
fn status(home: &Path, lock: &Lock) -> Value {
    let l = Layout::new(home, lock);
    let s = &lock.ffmpeg;
    let ff_home = has_sha(&l.ffmpeg, &s.ffmpeg.binary_sha256) && has_sha(&l.ffprobe, &s.ffprobe.binary_sha256);
    let ff_sys = !ff_home && system_ffmpeg_is_pinned(lock);
    let font_home = has_sha(&l.font_file, &lock.font.file_sha256);
    let font_sys = !font_home && system_has_inter();
    let emoji_home = matches!((&lock.emoji, &l.emoji_file), (Some(e), Some(f)) if has_sha(f, &e.file_sha256));
    let emoji_sys = !emoji_home && system_has_emoji(lock);
    let src = |home: bool, sys: bool, sysname: &str| {
        if home {
            json!("download")
        } else if sys {
            json!(sysname)
        } else {
            Value::Null
        }
    };
    json!({
        "chromium": { "installed": has_sha(&l.chrome, &lock.chrome.binary_sha256), "path": l.chrome, "version": lock.chrome.version },
        "ffmpeg": {
            "installed": ff_home || ff_sys, "source": src(ff_home, ff_sys, "system (pinned Debian package)"),
            "path": ff_home.then(|| l.ffmpeg_bin.clone()), "version": s.version,
        },
        "fonts": {
            "installed": (font_home || font_sys) && (emoji_home || emoji_sys),
            "source": src(font_home, font_sys, "system (fonts-inter)"),
            "path": font_home.then(|| l.font_file.clone()),
            "emoji": { "installed": emoji_home || emoji_sys, "source": src(emoji_home, emoji_sys, "system"), "path": emoji_home.then(|| l.emoji_file.clone()) },
        },
        "libraries": {
            "installed": libs_installed(home, lock), "source": "download",
            "items": lock.libraries.iter().map(|(n, l)| format!("{n}@{}", l.version)).collect::<Vec<_>>(),
            "path": home.join("lib"),
        },
    })
}

const STAMP: &str = ".mosio-setup.json";

fn read_stamp(home: &Path) -> serde_json::Map<String, Value> {
    std::fs::read_to_string(home.join(STAMP)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn libs_key(lock: &Lock) -> String {
    lock.libraries.values().map(|l| l.file_sha256.as_str()).collect::<Vec<_>>().join(",")
}

/// Cheap "is it there" for every command (no hashing: the stamp records the lock hashes `mosio setup` verified).
fn quick_missing(home: &Path, lock: &Lock) -> Vec<&'static str> {
    let l = Layout::new(home, lock);
    let stamp = read_stamp(home);
    let is = |k: &str, want: &str| stamp.get(k).and_then(Value::as_str) == Some(want);
    let mut missing = Vec::new();
    if !(is("chromium", &lock.chrome.binary_sha256) && l.chrome.exists()) {
        missing.push("chromium");
    }
    let ff_ok = is("ffmpeg", &lock.ffmpeg.ffmpeg.binary_sha256) && l.ffmpeg.exists() && l.ffprobe.exists();
    if !ff_ok && !system_ffmpeg_is_pinned(lock) {
        missing.push("ffmpeg");
    }
    let font_ok = is("fonts", &lock.font.file_sha256) && l.font_file.exists();
    let emoji_ok = match (&lock.emoji, &l.emoji_file) {
        (Some(e), Some(f)) => is("emoji", &e.file_sha256) && f.exists(),
        _ => true,
    };
    if (!font_ok && !system_has_inter()) || (!emoji_ok && !system_has_emoji(lock)) {
        missing.push("fonts");
    }
    if !lock.libraries.is_empty()
        && !(is("libraries", &libs_key(lock))
            && lock.libraries.iter().all(|(n, x)| home.join("lib").join(format!("{n}@{}", x.version)).join(x.file()).exists()))
    {
        missing.push("libraries");
    }
    missing
}

/// Shared libraries `ldd` cannot resolve for the browser (Linux only; empty when it can start or ldd is missing).
fn missing_chrome_libs(chrome: &Path) -> Vec<String> {
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    crate::chrome_libs::missing(chrome).unwrap_or_default()
}

fn apt_hint(libs: &[String]) -> String {
    format!(
        "Chromium needs system libraries that are missing ({}). Install them with:\n  {}",
        libs.join(", "),
        crate::chrome_libs::fix(libs, crate::chrome_libs::Host::detect()).replace('\n', "\n  ")
    )
}

#[derive(Clone, Copy)]
struct Want {
    chromium: bool,
    ffmpeg: bool,
    fonts: bool,
    libraries: bool,
}

/// Install what is missing; an error means nothing partial was kept.
fn ensure(home: &Path, lock: &Lock, want: Want, force: bool, log: &Log) -> std::result::Result<Value, SetupError> {
    std::fs::create_dir_all(home).map_err(|e| SetupError::io(home, e))?;
    let st = if force { Value::Null } else { status(home, lock) };
    let l = Layout::new(home, lock);
    let t0 = Instant::now();
    let mut report = Vec::new();
    let steps: [Step; 4] = [
        ("chromium", want.chromium, &|| install::chromium(home, lock, &l, log)),
        ("ffmpeg", want.ffmpeg, &|| install::ffmpeg(home, lock, &l, log)),
        ("fonts", want.fonts, &|| install::fonts(home, lock, &l, log)),
        ("libraries", want.libraries, &|| install::libraries(home, lock, log)),
    ];
    for (name, wanted, run) in steps {
        if !wanted {
            report.push(json!({ "name": name, "state": "skipped" }));
        } else if st[name]["installed"].as_bool() == Some(true) {
            report.push(json!({ "name": name, "state": "present", "source": st[name]["source"].as_str().unwrap_or("download") }));
        } else {
            let d = run()?;
            report.push(json!({ "name": name, "state": "installed", "bytes": d.bytes, "seconds": (d.seconds * 10.0).round() / 10.0 }));
        }
    }
    // record what is now verified, so later commands can check cheaply
    let after = status(home, lock);
    let mut stamp = read_stamp(home);
    let mut put = |k: &str, v: &str| stamp.insert(k.into(), json!(v));
    if after["chromium"]["installed"] == true {
        put("chromium", &lock.chrome.binary_sha256);
    }
    if after["ffmpeg"]["source"] == "download" {
        put("ffmpeg", &lock.ffmpeg.ffmpeg.binary_sha256);
    }
    if after["fonts"]["source"] == "download" {
        put("fonts", &lock.font.file_sha256);
    }
    if let Some(e) = lock.emoji.as_ref().filter(|_| after["fonts"]["emoji"]["source"] == "download") {
        put("emoji", &e.file_sha256);
    }
    if after["libraries"]["installed"] == true {
        put("libraries", &libs_key(lock));
    }
    let stamp_file = home.join(STAMP);
    std::fs::write(&stamp_file, serde_json::to_string_pretty(&Value::Object(stamp)).unwrap_or_default() + "\n")
        .map_err(|e| SetupError::io(&stamp_file, e))?;
    let libs = if l.chrome.exists() { missing_chrome_libs(&l.chrome) } else { Vec::new() };
    let bytes: u64 = report.iter().filter_map(|r| r["bytes"].as_u64()).sum();
    Ok(json!({
        "components": report, "downloaded_bytes": bytes, "seconds": (t0.elapsed().as_secs_f64() * 10.0).round() / 10.0,
        "missing_system_libraries": libs,
        "paths": { "chrome": l.chrome, "ffmpeg": l.ffmpeg, "ffprobe": l.ffprobe, "fontconfig": l.font_conf },
    }))
}

fn stderr_log(m: &str) {
    eprintln!("{m}");
}

pub(crate) fn run(a: &SetupArgs, cli_lock: Option<&Path>) -> Result<Value> {
    let home = home()?;
    let fail = |e: SetupError| {
        json!({ "ok": false, "code": "E_SETUP", "error": format!("E_SETUP: {e}"),
            "fix": "check the network (HTTPS to storage.googleapis.com, github.com, raw.githubusercontent.com and registry.npmjs.org) and run mosio setup again; nothing partial is kept" })
    };
    let (lock, lock_path) = match load_lock(cli_lock) {
        Ok(l) => l,
        Err(e) => return Ok(fail(e)),
    };
    if a.check {
        let mut st = status(&home, &lock);
        let ok = ["chromium", "ffmpeg", "fonts", "libraries"].iter().all(|k| st[k]["installed"] == true);
        st["ok"] = json!(ok);
        st["mosio_home"] = json!(home);
        return Ok(st);
    }
    let want = Want { chromium: !a.no_browser, ffmpeg: !a.no_ffmpeg, fonts: !a.no_fonts, libraries: !a.no_libraries };
    match ensure(&home, &lock, want, a.force, &stderr_log) {
        Ok(mut r) => {
            // a binary with no lock beside it: keep the one it carries in $MOSIO_HOME, where `mosio doctor` looks
            if lock_path.is_none() {
                let _ = std::fs::write(home.join("toolchain.lock.json"), lock::EMBEDDED);
            }
            let libs: Vec<String> =
                r["missing_system_libraries"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect();
            let ok = libs.is_empty();
            if !ok {
                eprintln!("{}", apt_hint(&libs));
            }
            r["ok"] = json!(ok);
            r["mosio_home"] = json!(home);
            r["next"] = json!(if ok { "mosio doctor" } else { "install the system libraries above, then run mosio doctor" });
            Ok(r)
        }
        Err(e) => Ok(fail(e)),
    }
}

/// The subcommand, skipping the global flags (`--lock FILE`, `--trust-blender`) that may come before it.
fn subcommand(args: &[String]) -> Option<&str> {
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--lock" => {
                it.next();
            }
            "--trust-blender" | "--sandbox" | "--no-sandbox" => {}
            s if s.starts_with("--lock=") => {}
            s => return Some(s),
        }
    }
    None
}

/// Commands that start Chromium, FFmpeg or the render pipeline, so the first run downloads the toolchain for them.
/// An allow-list: every other command (search, registry, add, doctor, log, notes, login, edit, ...) never downloads it.
const NEEDS_TOOLCHAIN: &[&str] = &[
    "render",
    "render-assemble",
    "preview",
    "studio",
    "stills",
    "frames",
    "inspect",
    "inspect3d",
    "review-sheet",
    "text-runs",
    "caps",
    "oracle",
    "media",
    "mcp",
];

fn needs_toolchain(args: &[String]) -> bool {
    let asks_help = args.iter().any(|a| a == "--help" || a == "-h");
    if asks_help || !matches!(subcommand(args), Some(c) if NEEDS_TOOLCHAIN.contains(&c)) {
        return false;
    }
    // Let the command answer first, without a 200 MB download, when it cannot get as far as Chromium: a command line that
    // does not parse (a typo in a flag is E_USAGE), a project folder that is not one (E_NOT_A_PROJECT), a render that
    // runs in Mosio Cloud, or `mcp install` / `uninstall` (install downloads the toolchain itself, after writing the configs)
    let argv = std::iter::once("mosio".to_string()).chain(args.iter().cloned());
    let Ok(cli) = <crate::Cli as clap::Parser>::try_parse_from(argv) else { return false };
    match &cli.cmd {
        crate::Cmd::Render { cloud: true, .. } | crate::Cmd::Render { hub: Some(_), .. } => false,
        crate::Cmd::Mcp(a) if a.cmd.is_some() => false,
        cmd => crate::reads_project(cmd).is_none_or(|p| p.is_file() || p.join("mosio.json").is_file()),
    }
}

/// The npm launcher's first run: a command that needs the browser or FFmpeg downloads the pinned toolchain once.
/// Only under the launcher (`MOSIO_KIT` and `MOSIO_HOME` set by it); other installs run `mosio setup` themselves.
/// Call before any thread starts; the caller adopts the new toolchain afterwards.
pub(crate) fn first_run_fetch() {
    let (Some(home), Some(_)) = (std::env::var_os("MOSIO_HOME").map(PathBuf::from), std::env::var_os("MOSIO_KIT")) else { return };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let needs = needs_toolchain(&args);
    if !needs {
        return;
    }
    let Ok((lock, _)) = load_lock(None) else { return };
    let missing = quick_missing(&home, &lock);
    if missing.is_empty() {
        return;
    }
    if std::env::var("MOSIO_NO_FETCH").as_deref() == Ok("1") {
        eprintln!(
            "mosio: {} not installed in {} and MOSIO_NO_FETCH=1: run `mosio setup` while online.",
            missing.join(", "),
            home.display()
        );
        return;
    }
    eprintln!(
        "mosio: first run: downloading the pinned toolchain ({}) into {}; this happens once (mosio setup --check shows the state)",
        missing.join(", "),
        home.display()
    );
    let has = |n: &str| missing.contains(&n);
    let want = Want { chromium: has("chromium"), ffmpeg: has("ffmpeg"), fonts: has("fonts"), libraries: has("libraries") };
    match ensure(&home, &lock, want, false, &stderr_log) {
        Ok(r) => {
            let libs: Vec<String> =
                r["missing_system_libraries"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect();
            let mb = r["downloaded_bytes"].as_u64().unwrap_or(0) / 1_048_576;
            if libs.is_empty() {
                eprintln!("mosio: toolchain ready ({mb} MB in {}s)", r["seconds"]);
            } else {
                eprintln!("{}", apt_hint(&libs));
                eprintln!(
                    "mosio: toolchain downloaded ({mb} MB in {}s), but Chromium cannot start until the system libraries above are installed",
                    r["seconds"]
                );
            }
        }
        Err(e) => {
            // the one-JSON-document contract holds here too: an agent reads why the command did not run
            let _ = crate::print(&json!({
                "ok": false,
                "code": "E_SETUP",
                "error": format!("E_SETUP: the first-run download of the toolchain failed: {e}"),
                "fix": "check the internet connection, then run `mosio setup` (a cut-off download resumes) and the command again",
            }));
            std::process::exit(2);
        }
    }
}

/// `mosio mcp install`: download the pinned toolchain now, with progress on stderr, so the agent's first render does not
/// (an agent shell that times out mid-download would otherwise start over; a download that was cut off resumes). A failure
/// is a warning: the MCP entries are still written and `mosio setup` can be run again. `MOSIO_NO_FETCH=1` skips it.
pub(crate) fn setup_for_install() {
    if std::env::var("MOSIO_NO_FETCH").as_deref() == Ok("1") {
        return;
    }
    let (Ok(home), Ok((lock, _))) = (home(), load_lock(None)) else { return };
    let missing = quick_missing(&home, &lock);
    if missing.is_empty() {
        return;
    }
    eprintln!(
        "mosio: downloading the pinned toolchain ({}) into {}; a cut-off download resumes when you run `mosio setup` again",
        missing.join(", "),
        home.display()
    );
    let has = |n: &str| missing.contains(&n);
    let want = Want { chromium: has("chromium"), ffmpeg: has("ffmpeg"), fonts: has("fonts"), libraries: has("libraries") };
    match ensure(&home, &lock, want, false, &stderr_log) {
        Ok(r) => eprintln!("mosio: toolchain ready ({} MB in {}s)", r["downloaded_bytes"].as_u64().unwrap_or(0) / 1_048_576, r["seconds"]),
        Err(e) => eprintln!("mosio: warning: toolchain download failed ({e}); run `mosio setup` again, it resumes"),
    }
}

#[cfg(test)]
mod first_run_tests {
    use super::needs_toolchain;
    fn n(a: &[&str]) -> bool {
        needs_toolchain(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }
    #[test]
    fn only_render_like_commands_fetch_the_toolchain() {
        for c in ["search", "registry", "add", "doctor", "log", "notes", "login", "init", "--version", "help", "edit"] {
            assert!(!n(&[c, "x"]), "{c}");
        }
        assert!(!n(&["render", "--help"]));
    }

    #[test]
    fn a_command_that_cannot_reach_chromium_does_not_fetch() {
        // parsing builds the whole command tree, which needs more stack than a test thread has
        std::thread::Builder::new().stack_size(16 * 1024 * 1024).spawn(cannot_reach_chromium).unwrap().join().unwrap();
    }

    fn cannot_reach_chromium() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("video");
        std::fs::create_dir(&project).unwrap();
        let p = project.to_str().unwrap();
        // not a project yet: the command answers E_NOT_A_PROJECT without a download
        assert!(!n(&["render", p]));
        std::fs::write(project.join("mosio.json"), "{}").unwrap();
        assert!(n(&["render", p]), "render");
        assert!(n(&["--lock", "l.json", "preview", p]), "--lock before the command");
        assert!(n(&["--no-sandbox", "preview", p]), "preview");
        // a flag typo is a usage error first; a cloud render needs no local toolchain; mcp install downloads by itself
        assert!(!n(&["render", p, "--bogus"]));
        assert!(!n(&["render", p, "--cloud"]));
        assert!(!n(&["mcp", "install", "--dry-run"]) && n(&["mcp"]));
        // Studio's Home screen (no project) still needs Chromium
        assert!(n(&["studio"]));
    }
}
