//! Mosio CLI. Every command prints one JSON document on stdout (agent-first).
//! Errors carry a stable `code` and a `fix` where one is known.

mod agent_status;
mod agents_md;
mod align;
mod align_infer;
mod artifact;
mod audio;
mod audio_duck;
mod beats;
mod binid;
mod blender;
mod browser_pool;
mod bscene;
mod cache;
mod camera_inspect;
mod canary;
mod caps;
mod captions;
mod cdp;
mod childenv;
mod chrome_libs;
mod chunk;
mod cli;
mod compile;
mod composite;
mod craft;
mod cutout;
mod cutout_infer;
mod cutout_lut;
mod cutout_math;
mod daemon;
#[cfg(test)]
mod dedupe_report;
mod doctor;
mod doctor_gpu;
mod durable;
mod editfile;
mod encode;
mod export;
mod ffjob;
mod focus;
mod fontname;
mod framing;
mod fsck;
#[cfg(feature = "git-bridge")]
mod git_bridge;
mod gltf;
mod gpu_pick;
mod grade;
mod keyenv;
mod keyframes;
mod kit_cmd;
mod track;
#[cfg(not(feature = "git-bridge"))]
mod git_bridge {
    //! Stand-in for a build without the `git-bridge` feature.
    use serde_json::Value;
    use std::path::{Path, PathBuf};

    pub const DEFAULT_INLINE_CAP: u64 = 5 << 20;

    #[derive(Clone, Copy)]
    pub struct Media;

    impl Media {
        pub fn parse(_: &str) -> anyhow::Result<Media> {
            Ok(Media)
        }
    }

    pub struct ExportOpts {
        pub refs: Vec<String>,
        pub media: Media,
        pub inline_cap: u64,
        pub author_map: Option<PathBuf>,
    }

    fn off() -> anyhow::Error {
        anyhow::anyhow!("E_GIT_DISABLED: this mosio was built without the git-bridge cargo feature")
    }

    pub fn export(_: &Path, _: &Path, _: &ExportOpts) -> anyhow::Result<Value> {
        Err(off())
    }

    pub fn import(_: &Path, _: &Path) -> anyhow::Result<Value> {
        Err(off())
    }

    pub fn text(_: &Value) -> String {
        String::new()
    }
}
mod cloud;
#[cfg(target_os = "linux")]
mod cloudrun;
mod font_probe;
#[cfg(test)]
mod hardening_tests;
mod hub_client;
mod hub_cloud;
mod hub_presign;
mod hub_projects;
mod hub_render;
mod hub_review;
mod hub_serve;
mod hybrid;
mod hyperframes;
mod inspect;
mod inspect3d;
mod libstore;
mod lifecycle;
mod lint;
mod login;
mod mcp;
mod media;
mod media_cli;
mod media_edit;
mod media_upload;
mod merge;
mod mergebase;
mod migrate2;
mod models;
mod motion_blur;
mod normalize;
mod notes;
mod oracle;
mod overrides3d;
mod pack;
mod palette;
mod parts;
mod physics;
mod placeholder;
mod platform;
mod project;
mod raster;
#[cfg(target_os = "macos")]
mod reaper;
mod refs;
mod regbuild;
mod registry;
mod regns;
mod regpublish;
mod regrank;
mod regskill;
mod remote;
mod remote_serve;
mod render;
mod review;
mod review_sheet;
mod revision;
#[cfg(test)]
mod robustness_tests;
mod safefs;
mod sandbox;
mod scene_audio;
mod scene_edit;
mod scene_layout;
mod seccomp;
mod server;
mod setup;
mod sfx;
mod share;
mod silences;
mod store;
mod studio;
mod studio_host;
mod sync;
mod takes;
mod task;
mod tighten;
mod timing;
mod tmpspace;
mod transcript;
mod tree;
#[cfg(unix)]
mod unixfd;
mod userns;
mod videos;

use crate::lifecycle::LockRecover;
use anyhow::{Context, Result, bail};
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

pub(crate) use cli::*;

/// `mosio merge-file`: merge one file from three files on disk.
fn merge_file_cmd(path: &str, base: &str, ours: &str, theirs: &str, out: &Path, resolve: &[String]) -> Result<Value> {
    let read = |p: &str| -> Result<Option<Vec<u8>>> {
        if p == "-" {
            return Ok(None);
        }
        let len = std::fs::metadata(p).with_context(|| format!("cannot read {p}"))?.len();
        anyhow::ensure!(len <= 64 * 1024 * 1024, "E_MERGE_TOO_BIG: {p} is {len} bytes; merge-file takes at most 64 MiB");
        Ok(Some(std::fs::read(p).with_context(|| format!("cannot read {p}"))?))
    };
    match merge::merge_file(path, read(base)?, read(ours)?, read(theirs)?, resolve.to_vec())? {
        Ok(Some(bytes)) => {
            std::fs::write(out, &bytes).with_context(|| format!("cannot write {}", out.display()))?;
            Ok(
                json!({ "ok": true, "merge": "clean", "path": path, "digest": blake3::hash(&bytes).to_hex().to_string(), "bytes": bytes.len() }),
            )
        }
        Ok(None) => Ok(json!({ "ok": true, "merge": "clean", "path": path, "deleted": true })),
        Err((conflicts, clean)) => Err(merge::MergeConflict(
            json!({ "ok": false, "ours": ours, "theirs": theirs, "base": [base], "conflicts": conflicts, "clean": clean }),
        )
        .into()),
    }
}

fn main() -> ExitCode {
    // before any thread starts: use the FFmpeg and fonts that `mosio setup` put in $MOSIO_HOME, if any
    doctor::adopt_home_toolchain();
    // the npm launcher's first run downloads what the command needs, then this process uses it
    setup::first_run_fetch();
    doctor::adopt_home_toolchain();
    // the inference helper of `mosio media cutout` (a re-exec of this binary; binary frames on stdin/stdout, no JSON)
    if std::env::args().nth(1).as_deref() == Some("__infer") {
        let args: Vec<String> = std::env::args().skip(2).collect();
        return ExitCode::from(cutout_infer::main(&args) as u8);
    }
    // the acoustic-model helper of the word aligner (same shape: a re-exec, binary frames on stdin/stdout)
    if std::env::args().nth(1).as_deref() == Some("__ctc") {
        let args: Vec<String> = std::env::args().skip(2).collect();
        return ExitCode::from(align_infer::main(&args) as u8);
    }
    // Keep the one-JSON-document contract even on a panic (in any thread): print once, then let it unwind.
    static PANICKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    std::panic::set_hook(Box::new(|info| {
        if !PANICKED.swap(true, std::sync::atomic::Ordering::SeqCst) {
            // a panic whose message carries a typed code (e.g. E_RATIONAL from checked arithmetic) keeps it
            let msg = info
                .payload()
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| info.payload().downcast_ref::<&str>().copied())
                .unwrap_or("");
            let code = msg
                .split(':')
                .next()
                .filter(|c| c.starts_with("E_") && c.chars().all(|ch| ch.is_ascii_uppercase() || ch == '_'))
                .unwrap_or("E_PANIC");
            let _ = print(&json!({ "ok": false, "code": code, "error": info.to_string() }));
        }
    }));
    // Opt-in error reporting (a DSN from the environment or the build; nothing runs without one). After the hook above: the
    // telemetry panic hook runs it first, then sends one event (at most 2 s).
    let telemetry = mosio_telemetry::init("mosio", mosio_telemetry::release_version!());
    // a one-time notice on stderr (only when reporting is on and a person is at a terminal; one stat of a marker otherwise)
    mosio_telemetry::notice::maybe_show(telemetry.is_active(), &std::env::args_os().skip(1).collect::<Vec<_>>());
    mosio_telemetry::install_panic_hook();
    // before any child is spawned: on Windows this is the job that ends every child when mosio exits
    platform::init();
    if let Err(e) = lifecycle::install_signal_handlers() {
        let _ = print(&json!({ "ok": false, "code": "E_INTERNAL", "error": format!("installing signal handlers: {e:#}") }));
        return ExitCode::from(2);
    }
    // the render daemon (`MOSIO_DAEMON=1`): serve a project's renders, or hand this render to the project's daemon
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|a| a == daemon::SERVE_ARG) {
        return match args.next() {
            Some(project) => daemon::serve(std::path::Path::new(&project)),
            None => ExitCode::from(2),
        };
    }
    if let Some(code) = daemon::client() {
        return code;
    }
    ExitCode::from(outcome(run()))
}

/// A command's exit status; a failure is printed as one JSON document (`ok: false`, a typed `code`, a `fix` when
/// there is one). 130 for a cancel, 2 for any other error, 1 for a command that ran and answered `ok: false`.
pub(crate) fn outcome(r: Result<bool>) -> u8 {
    match r {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(e) => {
            let mut code = render::error_code(&e).unwrap_or_else(|| "E_INTERNAL".into());
            // a signal that also reached Chromium/FFmpeg can surface as a crash or encode error first;
            // once the process was asked to stop, the outcome is a cancel (never a retryable crash code)
            if lifecycle::global().is_cancelled() {
                code = "E_CANCELLED".into();
            }
            let mut out = json!({ "ok": false, "code": code, "error": format!("{e:#}") });
            if let Some(se) = e.chain().find_map(|x| x.downcast_ref::<remote::SyncError>()) {
                if let Some(d) = &se.details {
                    out["details"] = d.clone();
                }
                if se.code == "E_SYNC_DIVERGED" {
                    out["fix"] = json!(
                        "mosio fetch, then combine the two histories (pull fast-forwards; merging diverged takes is by hand for now), then push again; --force overwrites the remote take"
                    );
                }
            } else if let Some(c) = e.chain().find_map(|x| x.downcast_ref::<revision::Conflict>()) {
                out["details"] = json!(c);
                out["fix"] = json!("refresh (mosio status / log), re-apply the change on the current tree, retry with the new token");
            } else if let Some(m) = e.chain().find_map(|x| x.downcast_ref::<merge::MergeConflict>()) {
                // the conflicts are the answer: top-level, as `mosio merge --dry-run` prints them
                for k in ["ours", "theirs", "base", "conflicts", "clean", "fallback"] {
                    if let Some(v) = m.0.get(k) {
                        out[k] = v.clone();
                    }
                }
                out["fix"] = json!(
                    "answer each conflict with --resolve <key>=ours|theirs|<json> (the key is in the conflict), or edit one side and merge again"
                );
            } else if let Some(u) = e.chain().find_map(|x| x.downcast_ref::<userns::UsernsBlocked>()) {
                out["fix"] = json!(u.fix);
            } else if let Some(c) = e.downcast_ref::<media_edit::Conflict>() {
                out["details"] = json!({ "kind": c.kind, "base": c.base, "current": c.current });
                out["fix"] = json!(
                    "re-read the project (mosio status gives the current tree), re-apply the edit on it, retry with the new --base-tree/--base-rev"
                );
            }
            if out.get("fix").is_none()
                && let Some(f) = default_fix(&code)
            {
                out["fix"] = json!(f);
            }
            let _ = print(&out);
            // only internal/unexpected codes (see mosio_telemetry::allow); the error text is never sent
            mosio_telemetry::report_failure(&code);
            // 130 = conventional "terminated by SIGINT"; also used for SIGTERM-driven cancellation
            if code == "E_CANCELLED" { 130 } else { 2 }
        }
    }
}

/// The next command for the failures people meet most, when the error itself did not name one.
fn default_fix(code: &str) -> Option<&'static str> {
    Some(match code {
        "E_NOT_A_PROJECT" => "run `mosio init <dir>` to create a project, or cd into the folder that has mosio.json",
        "E_MANIFEST" => "fix mosio.json; `mosio check <dir>` lists what is wrong",
        "E_LOCK_NOT_FOUND" => "run `mosio setup` to install the toolchain, or pass --lock FILE / set MOSIO_LOCK",
        "E_BROWSER_MISSING" | "E_BROWSER_MISMATCH" => "run `mosio setup`, then `mosio doctor` to check the toolchain",
        "E_BROWSER_LIBS" => "run `mosio doctor`: it lists the missing system libraries and the command that installs them",
        "E_FFMPEG_MISSING" => "install FFmpeg (`mosio setup` does it), then run `mosio doctor` to check",
        "E_NOT_LOGGED_IN" => "run `mosio login`, or set MOSIO_API_KEY for agents/CI",
        "E_LOGIN_EXPIRED" => "run `mosio login`",
        "E_PROJECT_EXISTS" => "pick another folder, or keep working on this project (`mosio status <dir>` shows it)",
        "E_REMOTE_UNKNOWN" => {
            "for the copy in your Mosio Cloud workspace use `mosio pull <dir> --cloud` (after `mosio render --share`); for another copy of the project, `mosio remote add <dir> NAME URL` first"
        }
        "E_KIT_LOGIN" => "run `mosio login` (or set MOSIO_API_KEY); every other `mosio kit` command works offline",
        "E_LOGIN_NETWORK" | "E_CLOUD_NETWORK" => "check the internet connection and run the command again",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_failures_name_the_next_command() {
        for c in [
            "E_NOT_A_PROJECT",
            "E_MANIFEST",
            "E_LOCK_NOT_FOUND",
            "E_BROWSER_MISSING",
            "E_BROWSER_LIBS",
            "E_FFMPEG_MISSING",
            "E_NOT_LOGGED_IN",
            "E_PROJECT_EXISTS",
            "E_REMOTE_UNKNOWN",
            "E_KIT_LOGIN",
        ] {
            assert!(default_fix(c).is_some_and(|f| f.contains("mosio")), "{c}");
        }
        assert!(default_fix("E_INTERNAL").is_none());
    }

    #[test]
    fn init_creates_a_valid_format_1_project() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("demo");
        let v = init_cmd(&dir, None, 1280, 720, 30, 4, true).unwrap();
        assert_eq!((v["format"].as_u64(), v["revision"].is_string()), (Some(1), true));
        let p = project::Project::load(&dir).unwrap();
        assert_eq!((p.mosio, p.name.as_str(), p.scenes[0].frames), (1, "demo", 120));
        assert!(p.check(&dir, true).errors.is_empty(), "{:?}", p.check(&dir, true).errors);
        assert!(init_cmd(&dir, None, 1280, 720, 30, 4, true).unwrap_err().to_string().starts_with("E_PROJECT_EXISTS"));
        assert!(init_cmd(&d.path().join("odd"), None, 1281, 720, 30, 4, true).is_err());
    }

    #[test]
    fn migrate_changes_only_the_version_and_records_a_revision() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.html"), "<html></html>").unwrap();
        let text = "{\n  \"mosio\" : 0,\n  \"name\": \"t\", \"width\": 2, \"height\": 2, \"fps\": 30,\n  \"scenes\": [{\"id\": \"a\", \"src\": \"a.html\", \"frames\": 3}]\n}\n";
        std::fs::write(d.path().join("mosio.json"), text).unwrap();
        let dry = migrate_cmd(d.path(), true, &revision::Base::default()).unwrap();
        assert_eq!(dry["changes"], json!([{ "line": 2, "from": "  \"mosio\" : 0,", "to": "  \"mosio\" : 1," }]));
        assert_eq!(std::fs::read_to_string(d.path().join("mosio.json")).unwrap(), text);
        let done = migrate_cmd(d.path(), false, &revision::Base::default()).unwrap();
        assert_eq!(done["migrated"], true);
        assert_eq!(std::fs::read_to_string(d.path().join("mosio.json")).unwrap(), text.replace("\"mosio\" : 0", "\"mosio\" : 1"));
        assert_eq!(revision::Store::open(d.path()).unwrap().head().as_deref(), done["revision"].as_str());
        assert_eq!(migrate_cmd(d.path(), false, &revision::Base::default()).unwrap()["migrated"], false);
    }

    #[test]
    fn frame_lists_accept_ranges_and_reject_bad_input() {
        assert_eq!(parse_frames("0,3..6,9", 10).unwrap(), vec![0, 3, 4, 5, 9]);
        assert_eq!(parse_frames("all", 3).unwrap(), vec![0, 1, 2]);
        assert!(parse_frames("5..3", 10).is_err(), "reversed range");
        assert!(parse_frames("10", 10).is_err(), "out of range");
    }

    #[test]
    fn user_values_may_start_with_a_hyphen() {
        // Parsing the whole derived command tree needs a few MiB in a debug build (the parser's frames grow with every
        // subcommand), more than the 2 MiB a test thread gets. The binary parses on the 8 MiB main thread, so give this
        // test a bounded 16 MiB stack of its own instead of raising RUST_MIN_STACK for every test.
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                for argv in [
                    &["mosio", "edit", "p", "text", "a/title", "-20% today"][..],
                    &["mosio", "edit", "p", "style", "a/title", "top", "-10px"],
                    &["mosio", "edit", "p", "text", "a/title", "--", "--literal"],
                    &["mosio", "commit", "p", "-m", "-wip"],
                    &["mosio", "search", "--type", "recipe"],
                    &["mosio", "registry", "search", "--limit", "5", "--page", "2"],
                ] {
                    assert!(Cli::try_parse_from(argv).is_ok(), "{argv:?}");
                }
                let Cmd::Edit { op: EditOp::Style { value, .. }, .. } =
                    Cli::try_parse_from(["mosio", "edit", "p", "style", "x", "top", "-10px"]).unwrap().cmd
                else {
                    panic!()
                };
                assert_eq!(value, "-10px");
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn render_fast_is_opt_in_and_leaves_the_encoder_open() {
        // clap's derived parser needs more than the test thread's stack (as in the test above)
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let parse = |argv: &[&str]| match Cli::try_parse_from(argv).unwrap().cmd {
                    Cmd::Render { r, .. } => (r.fast, r.encoder),
                    _ => panic!("not a render"),
                };
                assert_eq!(parse(&["mosio", "render", "p"]), (false, None));
                assert_eq!(parse(&["mosio", "render", "p", "--fast"]), (true, None));
                assert_eq!(parse(&["mosio", "render", "p", "--fast", "--encoder", "libx264"]), (true, Some("libx264".into())));
                assert_eq!(parse(&["mosio", "render", "p", "--encoder", "vaapi"]).1.as_deref(), Some("vaapi"));
                assert!(Cli::try_parse_from(["mosio", "render", "p", "--encoder", "cuda"]).is_err());
                let engine = |argv: &[&str]| match Cli::try_parse_from(argv).unwrap().cmd {
                    Cmd::Render { engine, .. } => (engine.engine, engine.gl),
                    _ => panic!("not a render"),
                };
                assert_eq!(engine(&["mosio", "render", "p"]), (None, None));
                assert_eq!(engine(&["mosio", "render", "p", "--engine", "auto", "--gl", "cpu"]), (Some(Engine::Auto), Some(Gl::Cpu)));
                assert!(Cli::try_parse_from(["mosio", "render", "p", "--engine", "servo"]).is_err());
                assert!(Cli::try_parse_from(["mosio", "render", "p", "--engine", "auto", "--cloud"]).is_err());
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn capture_mode_is_validated() {
        let mut r = RenderArgs {
            preset: "default".into(),
            encoder: None,
            fast: false,
            workers: None,
            timeout_ms: 1000,
            delays: vec![],
            capture: Some("jpeg:80".into()),
            quality: Some("fast".into()),
            render_quality: "final".into(),
        };
        // --capture wins over --quality
        assert_eq!(opts(&r, true, false).unwrap().capture, "jpeg:80");
        r.capture = Some("jpeg:0".into());
        assert!(opts(&r, true, false).is_err());
        r.capture = Some("webp".into());
        assert!(opts(&r, true, false).is_err());
        r.capture = Some("canvas".into());
        let e = opts(&r, true, false).unwrap_err().to_string();
        assert!(e.contains("canvas-experimental"), "{e}");
        r.capture = None;
        let o = opts(&r, true, false).unwrap();
        assert_eq!((o.capture.as_str(), o.capture_requested.as_str()), (crate::cli::DRAFT_CAPTURE, "fast"));
        r.quality = Some("master".into());
        assert_eq!(opts(&r, true, false).unwrap().capture, crate::cli::MASTER_CAPTURE);
        r.quality = Some("lossless".into());
        assert_eq!(opts(&r, true, false).unwrap().capture, "png", "--quality lossless is the lossless reference");
        r.capture = Some("png".into());
        assert_eq!(opts(&r, true, false).unwrap().capture, "png", "--capture png stays the lossless reference");
        r.capture = None;
        // neither: png (stills, frames and previews); `mosio render` applies its own default
        r.quality = None;
        assert_eq!(opts(&r, true, false).unwrap().capture, "png");
    }

    #[test]
    fn error_code_survives_added_context() {
        let e = anyhow::anyhow!("E_ASSET_DECODE: scene 's': broken.png").context("rendering scene s");
        assert_eq!(render::error_code(&e).as_deref(), Some("E_ASSET_DECODE"));
        assert_eq!(render::error_code(&anyhow::anyhow!("plain failure: no code")), None);
    }
}

// plants symlinks: Unix only
#[cfg(all(test, unix))]
mod revision_out_tests {
    use super::*;

    #[test]
    fn the_default_revision_output_never_follows_a_link() {
        let d = std::env::temp_dir().join(format!("mosio-revout-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let elsewhere = d.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let p = d.join("p");
        std::fs::create_dir_all(&p).unwrap();
        assert!(revision_out_dir(&p, "0123456789abcdef").unwrap().ends_with("out/revisions/0123456789abcdef"));
        std::fs::remove_dir_all(p.join("out")).unwrap();
        // out -> elsewhere
        std::os::unix::fs::symlink(&elsewhere, p.join("out")).unwrap();
        assert!(revision_out_dir(&p, "0123456789abcdef").is_err());
        assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
        // out/revisions -> elsewhere
        std::fs::remove_file(p.join("out")).unwrap();
        std::fs::create_dir_all(p.join("out")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, p.join("out/revisions")).unwrap();
        assert!(revision_out_dir(&p, "0123456789abcdef").is_err());
        assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&d);
    }
}
