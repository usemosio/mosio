//! `mosio-agent`: the Mosio Agent Host CLI.
//!
//! ```text
//! mosio-agent serve <project> [--port 7421] [--token-file F] [--ui-dir D]   host API + MCP endpoint
//! mosio-agent providers                                                      discovery (JSON)
//! mosio-agent probe <provider> [--cwd D]                                     ACP initialize handshake only
//! mosio-agent mock-agent                                                     deterministic ACP agent on stdio
//! mosio-agent mcp-stdio --url URL                                            stdio MCP → host HTTP proxy
//! mosio-agent mcp-direct [--project D]                                       direct stdio MCP server for agent CLIs (`mosio mcp`)
//! ```

use clap::{Parser, Subcommand};
use mosio_agent::{acp, api, core::Core, host, jsonrpc::Peer, log, mcp, mock, permission::Policy, provider};
use serde_json::json;
use std::path::PathBuf;
use std::time::Duration;

/// A line on standard output. Whoever read it may be gone (an MCP client that closed, a pipe into `head`): that is
/// no reason to panic, which `println!` does.
macro_rules! say {
    ($($t:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout(), $($t)*);
    }};
}

#[derive(Parser)]
#[command(name = "mosio-agent", version, about = "Mosio Agent Host: ACP client, Mosio MCP tools, sessions, permissions")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the Agent Host for one project
    Serve {
        project: PathBuf,
        #[arg(long, default_value_t = 7421)]
        port: u16,
        /// write the generated host token here (mode 0600); otherwise it is printed once on stdout
        #[arg(long)]
        token_file: Option<PathBuf>,
        /// serve a built Agent UI from this directory
        #[arg(long)]
        ui_dir: Option<PathBuf>,
        /// extra allowed browser origins (default: the host itself and Vite dev ports 5180/5181 on 127.0.0.1)
        #[arg(long = "allow-origin")]
        origins: Vec<String>,
        /// mosio Core binary (default: $MOSIO_BIN, next to this binary, or PATH)
        #[arg(long)]
        mosio_bin: Option<PathBuf>,
        #[arg(long)]
        lock: Option<PathBuf>,
        /// policy JSON file (see permission::Policy)
        #[arg(long)]
        policy: Option<PathBuf>,
        #[arg(long, default_value_t = 1800)]
        turn_timeout_s: u64,
        /// containment for agent processes and Core runs over agent data: bwrap (default, required), auto, none
        #[arg(long, default_value = "bwrap")]
        sandbox: String,
    },
    /// List providers and whether they can run here
    Providers,
    /// Start a provider, run the ACP initialize handshake, print the negotiated capabilities, stop it
    Probe {
        provider: String,
        #[arg(long)]
        cwd: Option<PathBuf>,
    },
    /// Deterministic ACP agent on stdin/stdout (test provider)
    MockAgent,
    /// MCP stdio proxy to a host endpoint (token in MOSIO_MCP_TOKEN)
    McpStdio {
        #[arg(long)]
        url: String,
    },
    /// Direct MCP server on stdio for an agent CLI working in a project directory (started by `mosio mcp`)
    McpDirect {
        /// project directory (default: the current directory)
        #[arg(long)]
        project: Option<PathBuf>,
        /// mosio Core binary (default: $MOSIO_BIN, next to this binary, or PATH)
        #[arg(long)]
        mosio_bin: Option<PathBuf>,
        #[arg(long)]
        lock: Option<PathBuf>,
        /// allow an empty directory to become a new project (otherwise it must already hold a mosio.json)
        #[arg(long)]
        allow_new: bool,
    },
    /// Inside a bubblewrap jail: bridge loopback ports to unix sockets, then run the provider (internal)
    JailRun {
        /// 127.0.0.1:PORT=/path/to.sock
        #[arg(long = "bridge")]
        bridges: Vec<String>,
        #[arg(last = true, required = true)]
        cmd: Vec<String>,
    },
}

/// Subcommand name for the error-report `command` tag (never an argument value).
fn command_name(c: &Cmd) -> &'static str {
    match c {
        Cmd::MockAgent => "mock-agent",
        Cmd::McpStdio { .. } => "mcp-stdio",
        Cmd::McpDirect { .. } => "mcp-direct",
        Cmd::JailRun { .. } => "jail-run",
        Cmd::Providers => "providers",
        Cmd::Probe { .. } => "probe",
        Cmd::Serve { .. } => "serve",
    }
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    let cli = Cli::parse();
    // Windows has no PR_SET_PDEATHSIG: a kill-on-close job ends every Core and provider child with this process
    #[cfg(windows)]
    if let Err(e) = mosio_winfs::process::kill_children_on_exit() {
        log::warn("host.job_unavailable", json!({ "error": e.to_string() }));
    }
    // Opt-in error reporting (a DSN from the environment or the build; nothing runs without one); one event is sent only on a failure.
    let _telemetry = mosio_telemetry::init("mosio-agent", mosio_telemetry::release_version!());
    mosio_telemetry::install_panic_hook();
    mosio_telemetry::set_command(command_name(&cli.cmd));
    let r = match cli.cmd {
        Cmd::MockAgent => mock::run().await,
        Cmd::McpStdio { url } => mcp::stdio_proxy(&url).await,
        Cmd::McpDirect { project, mosio_bin, lock, allow_new } => {
            let project = match project {
                Some(p) => p,
                None => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            };
            mosio_agent::direct::serve_stdio(&project, Core::discover(mosio_bin, lock), allow_new).await
        }
        Cmd::JailRun { bridges, cmd } => {
            let b: Vec<(String, PathBuf)> =
                bridges.iter().filter_map(|x| x.split_once('=').map(|(a, p)| (a.to_string(), PathBuf::from(p)))).collect();
            match mosio_agent::jail::run_inside(b, cmd).await {
                Ok(code) => return std::process::ExitCode::from(code.clamp(0, 255) as u8),
                Err(e) => Err(e),
            }
        }
        Cmd::Providers => {
            let all = provider::load_all();
            say!(
                "{}",
                serde_json::to_string_pretty(&json!({ "providers": all.iter().map(provider::discover).collect::<Vec<_>>() }))
                    .unwrap_or_default()
            );
            Ok(())
        }
        Cmd::Probe { provider: id, cwd } => probe(&id, cwd).await,
        Cmd::Serve { project, port, token_file, ui_dir, origins, mosio_bin, lock, policy, turn_timeout_s, sandbox } => {
            serve(project, port, token_file, ui_dir, origins, mosio_bin, lock, policy, turn_timeout_s, sandbox).await
        }
    };
    match r {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            let msg = format!("{e:#}");
            let code = msg
                .split(':')
                .next()
                .filter(|c| c.starts_with("E_") && c.chars().all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '_'))
                .unwrap_or("E_INTERNAL");
            say!("{}", json!({ "ok": false, "code": code, "error": msg }));
            // only internal/unexpected codes (see mosio_telemetry::allow); the error text is never sent
            mosio_telemetry::report_failure(code);
            std::process::ExitCode::from(2)
        }
    }
}

async fn probe(id: &str, cwd: Option<PathBuf>) -> anyhow::Result<()> {
    let spec = provider::find(&provider::load_all(), id)?;
    let cwd = cwd.unwrap_or(std::env::current_dir()?);
    let t0 = std::time::Instant::now();
    // Diagnostic: unjailed, throwaway HOME and socket dir.
    // unique, 0700, created exclusively and removed when dropped (never a guessable name in the shared temp dir)
    let tmp_guard = {
        let mut b = tempfile::Builder::new();
        b.prefix("mosio-probe-");
        // Windows: the per-user temp dir is already private to the user
        #[cfg(unix)]
        b.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700));
        b.tempdir()?
    };
    let tmp = tmp_guard.path().to_path_buf();
    let (home, run) = (tmp.join("home"), tmp.join("run"));
    let cx = provider::SpawnCtx {
        jail: &mosio_agent::jail::Mode::None,
        workspace: &cwd,
        home: &home,
        run: &run,
        mcp_port: 0,
        egress_extra: vec![],
        on_egress: std::sync::Arc::new(|_: &str, _: bool| {}),
    };
    let (mut proc, out, inp) = provider::spawn(&spec, &cx, &[])?;
    let (peer, _inbox) = Peer::start(out, inp, None);
    let r = peer.request("initialize", acp::initialize_params(mosio_telemetry::release_version!()), Some(Duration::from_secs(180))).await;
    let ms = t0.elapsed().as_millis() as u64;
    let tail: Vec<String> = proc.stderr_tail.lock().map(|t| t.iter().cloned().collect()).unwrap_or_default();
    proc.terminate(Duration::from_secs(3)).await;
    drop(tmp_guard);
    match r.and_then(|v| acp::parse_initialize(&v).map(|c| (c, v))) {
        Ok((caps, raw)) => {
            say!(
                "{}",
                serde_json::to_string_pretty(
                    &json!({ "ok": true, "provider": id, "initialize_ms": ms, "capabilities": caps, "raw": mosio_agent::redact::json(&raw) })
                )?
            );
            Ok(())
        }
        Err(e) => {
            say!("{}", serde_json::to_string_pretty(&json!({ "ok": false, "provider": id, "error": e, "stderr_tail": tail }))?);
            Ok(())
        }
    }
}

#[expect(clippy::too_many_arguments, reason = "mirrors the CLI flags / proposal fields one to one")]
#[expect(clippy::disallowed_methods, reason = "operator CLI: the project dir, token file and policy file are paths the user passed")]
async fn serve(
    project: PathBuf,
    port: u16,
    token_file: Option<PathBuf>,
    ui_dir: Option<PathBuf>,
    origins: Vec<String>,
    mosio_bin: Option<PathBuf>,
    lock: Option<PathBuf>,
    policy: Option<PathBuf>,
    turn_timeout_s: u64,
    sandbox: String,
) -> anyhow::Result<()> {
    let jail = mosio_agent::jail::Mode::from_flag(&sandbox)
        .map_err(|e| anyhow::anyhow!("{}: {}{}", e.code, e.message, e.fix.map(|f| format!(" ({f})")).unwrap_or_default()))?;
    if jail == mosio_agent::jail::Mode::None {
        log::warn(
            "sandbox.disabled",
            json!({ "warning": "agents run without containment (--sandbox none); use only on a trusted development machine" }),
        );
    }
    // A new project starts as an empty (or missing) directory: the agent creates it (`create_project`) and the files
    // arrive through an approved proposal. A non-empty directory without a manifest is refused, so the host never
    // copies an arbitrary folder (a home directory, say) into an agent workspace.
    if !project.exists() {
        std::fs::create_dir_all(&project)?;
    }
    let project = std::fs::canonicalize(&project)?;
    if !project.join("mosio.json").is_file() {
        let stray = std::fs::read_dir(&project)?.filter_map(Result::ok).any(|e| e.file_name() != ".mosio");
        anyhow::ensure!(!stray, "{} has no mosio.json and is not empty; use a Mosio project or an empty directory", project.display());
        log::info("project.empty", json!({ "project": project, "next": "an agent can start it with create_project" }));
    }
    let policy: Policy = match policy {
        Some(p) => serde_json::from_slice(&std::fs::read(p)?)?,
        None => Policy::default(),
    };
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    let addr = listener.local_addr()?;
    // The host is a local tool with a powerful API: there is no option to listen elsewhere, and this keeps it so.
    anyhow::ensure!(addr.ip().is_loopback(), "refusing to serve on non-loopback address {addr}");
    let base = format!("http://127.0.0.1:{}", addr.port());
    let cfg = host::HostConfig {
        project: project.clone(),
        core: Core::discover(mosio_bin, lock).with_jail(jail.clone()),
        jail,
        egress_extra: std::env::var("MOSIO_AGENT_EGRESS_ALLOW_EXTRA")
            .map(|v| v.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect())
            .unwrap_or_default(),
        kill_grace: Duration::from_secs(3),
        tool_approval_ttl: Duration::from_secs(45),
        policy,
        budget: Default::default(),
        providers: provider::load_all(),
        mcp_base_url: base.clone(),
        request_timeout: Duration::from_secs(180),
        turn_timeout: Duration::from_secs(turn_timeout_s),
        cancel_grace: Duration::from_secs(15),
    };
    let h = host::Host::new(cfg);
    let recovered = h.recover();
    let token = format!("{}", uuid::Uuid::new_v4().simple());
    mosio_agent::redact::register(&token);
    match &token_file {
        Some(f) => {
            std::fs::write(f, &token)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(f, std::fs::Permissions::from_mode(0o600))?;
            }
        }
        None => say!("{}", json!({ "token": token })),
    }
    let mut allowed = vec![base.clone(), format!("http://localhost:{}", addr.port())];
    for p in [5180, 5181] {
        allowed.push(format!("http://127.0.0.1:{p}"));
        allowed.push(format!("http://localhost:{p}"));
    }
    allowed.extend(origins);
    let st = api::ApiState {
        mcp: mosio_agent::mcp::service(h.clone()),
        host: h.clone(),
        token,
        allowed_origins: allowed,
        allowed_hosts: api::loopback_hosts(addr.port()),
        ui_dir,
    };
    // Proposals a previous process left mid-apply are resolved first. Startup waits up to 60 s; after that the API
    // serves while the host refuses (retryably) only the calls that could see a half-applied project.
    let mut rec = h.start_recovery();
    match tokio::time::timeout(Duration::from_secs(60), &mut rec).await {
        Ok(Ok(n)) if n > 0 => log::info("host.recovered_proposals", json!({ "count": n })),
        Ok(_) => {}
        Err(_) => log::warn("host.recovery_slow", json!({ "note": "serving while interrupted applies are still being resolved" })),
    }
    log::info("host.listening", json!({ "url": base, "project": project, "recovered_interrupted_sessions": recovered }));
    say!("{}", json!({ "ok": true, "url": base, "project": project }));
    #[cfg(unix)]
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    axum::serve(listener, api::router(st))
        .with_graceful_shutdown(async move {
            #[cfg(unix)]
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = term.recv() => {}
            }
            // Windows: Ctrl-C and Ctrl-Break both arrive as ctrl_c
            #[cfg(windows)]
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    // A project transaction (apply, revert) never stops half way on a graceful shutdown.
    if !h.drain(Duration::from_secs(300)).await {
        log::info("host.shutdown", json!({ "warning": "a project transaction was still running after 300 s" }));
    }
    Ok(())
}
