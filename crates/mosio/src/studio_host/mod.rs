//! The Studio host in Rust: `mosio studio --host rust`. Serves the built Studio and `/__studio/api/*`, and runs one
//! bridge per opened project, the only Studio host (the Node host was removed).
//!
//! `run` is cli.ts: the same flags and environment, the single JSON line `{ok,url,token[,project]}` when listening,
//! `E_PORT_BUSY`, `--open`, and cleanup (focus files, bridges) on SIGINT/SIGTERM. Remote mode (behind a TLS reverse
//! proxy, without a login: docs/studio/REMOTE.md) and the Agent panel proxy are served here too.

pub mod agent;
pub mod api;
pub mod bridge;
pub mod core;
pub mod engine;
pub mod host;
pub mod hosterr;
pub mod hostfs;
pub mod hostproto;
pub mod iface;
pub mod net;
pub mod ojson;
pub mod preview;
pub mod proto;
pub mod rpc;
pub mod scaffold;
pub mod settings;
pub mod web;

use host::{BridgeLauncher, RealLauncher, StudioHost, StudioOptions, Telemetry};
use ojson::J;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// a start-up failure: the JSON line for stderr and the exit code
#[derive(Debug)]
pub struct CliFail {
    pub code: i32,
    pub line: String,
}

fn fail(code: i32, v: J) -> CliFail {
    CliFail { code, line: v.compact() }
}

fn bad_args(msg: String) -> CliFail {
    fail(2, crate::jobj![("ok", false), ("code", "E_BAD_ARGS"), ("error", msg)])
}

/// the parsed command line (cli.ts `values`)
#[derive(Debug)]
pub struct Cli {
    pub port: u16,
    pub open: Option<String>,
    pub workspace: PathBuf,
    pub templates: PathBuf,
    pub state: PathBuf,
    pub dist: PathBuf,
    pub allow_origin: Vec<String>,
    pub token: Option<String>,
    pub allow_core_override: bool,
    pub mcp_command: Option<String>,
    /// `--agent-url` / `STUDIO_AGENT_URL` when it names something other than the default
    pub agent_url: Option<String>,
    pub agent_token_file: PathBuf,
    /// remote mode (no login): the public names, the port range, the bind address
    pub remote: Option<Arc<net::PublicNet>>,
    /// what the operator should read before the host starts (printed on stderr as `{"ok":true,"warning":...}`)
    pub warnings: Vec<String>,
}

const VALUE_FLAGS: [&str; 17] = [
    "port",
    "open",
    "workspace",
    "templates",
    "state",
    "dist",
    "allow-origin",
    "token",
    "agent-url",
    "agent-token-file",
    "mcp-command",
    // remote mode
    "public-url",
    "public-subdomain-pattern",
    "bind",
    "port-range",
    "auth-secret-file",
    "trusted-proxy",
];
const BOOL_FLAGS: [&str; 3] = ["allow-core-override", "insecure-http", "no-login"];
const ENV_NOTE: &str = " (these flags also come from STUDIO_PUBLIC_URL, STUDIO_PUBLIC_SUBDOMAIN_PATTERN, STUDIO_NO_LOGIN=1, STUDIO_TRUSTED_PROXY in the environment)";

/// the public names and what the operator should read about them
type RemoteSetup = (Arc<net::PublicNet>, Vec<String>);

fn remote_error(msg: impl Into<String>) -> CliFail {
    fail(2, crate::jobj![("ok", false), ("error", msg.into())])
}

/// Remote mode from the flags: `None` when no remote flag or variable is given. There is no login: the Studio name and
/// every preview name must sit behind an IP allowlist or an SSO gateway, so `--no-login` is required.
fn resolve_remote(
    last: &dyn Fn(&str) -> Option<String>,
    flags: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    port: u16,
    agent_port: u16,
) -> Result<Option<RemoteSetup>, CliFail> {
    let flag = |n: &str| flags.iter().any(|f| f == n);
    let envv = |n: &str| env(n).filter(|v| !v.is_empty());
    let public_url = last("public-url").or_else(|| envv("STUDIO_PUBLIC_URL")).filter(|v| !v.is_empty());
    let pattern = last("public-subdomain-pattern").or_else(|| envv("STUDIO_PUBLIC_SUBDOMAIN_PATTERN")).filter(|v| !v.is_empty());
    let secret = last("auth-secret-file").or_else(|| envv("STUDIO_AUTH_SECRET_FILE")).filter(|v| !v.is_empty());
    let trusted = last("trusted-proxy").is_some() || envv("STUDIO_TRUSTED_PROXY").is_some();
    let no_login = flag("no-login") || env("STUDIO_NO_LOGIN").as_deref() == Some("1");
    let given = public_url.is_some()
        || pattern.is_some()
        || secret.is_some()
        || trusted
        || no_login
        || flag("insecure-http")
        || ["bind", "port-range"].iter().any(|n| last(n).is_some());
    if !given {
        return Ok(None);
    }
    let (Some(public_url), Some(pattern)) = (public_url, pattern) else {
        return Err(remote_error(format!(
            "remote mode needs --public-url and --public-subdomain-pattern together (--bind, --port-range, --no-login, --trusted-proxy and --insecure-http only apply to it){ENV_NOTE}"
        )));
    };
    if secret.is_some() {
        return Err(remote_error(
            "--auth-secret-file: the Studio login was removed. Put an IP allowlist or an SSO gateway in front of the Studio name and every preview name, and start with --no-login (docs/studio/REMOTE.md)",
        ));
    }
    if !no_login {
        return Err(remote_error(
            "remote mode needs --no-login: the host has no login of its own, so an IP allowlist or an SSO gateway must guard the Studio name and every preview name (docs/studio/REMOTE.md)",
        ));
    }
    let bind = last("bind");
    let range = last("port-range");
    let net = net::PublicNet::new(&net::PublicNetOptions {
        public_url: &public_url,
        subdomain_pattern: &pattern,
        bind: bind.as_deref(),
        port_range: range.as_deref(),
        insecure_http: flag("insecure-http"),
    })
    .map_err(|e| remote_error(e.to_string()))?;
    let (from, to) = net.port_range;
    if (from..=to).contains(&port) {
        return Err(remote_error("--port must be outside --port-range (the range is for bridges and preview origins)"));
    }
    if (from..=to).contains(&agent_port) {
        return Err(remote_error(format!("--port-range {from}-{to} contains the agent host's port {agent_port}")));
    }
    let mut warnings = vec![format!(
        "LOGIN DISABLED (--no-login): anyone who reaches {} gets the page, its API token and host-level power. An IP allowlist or SSO gateway must guard the Studio name AND every preview name (docs/studio/REMOTE.md)",
        net.public_origin
    )];
    if trusted {
        warnings.push("--trusted-proxy has no effect: there is no login to rate-limit".into());
    }
    if net.previews_share_site {
        warnings.push("preview names share a registrable domain with the Studio name: scene documents run on sibling subdomains of Studio (same site). Use --public-subdomain-pattern on a separate domain (docs/studio/REMOTE.md)".into());
    }
    if !net.https {
        warnings.push("plain http public URL: test setups only".into());
    }
    Ok(Some((Arc::new(net), warnings)))
}

fn absolute(p: &str) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| PathBuf::from(p))
}

/// cli.ts flag parsing. `env` reads the environment; `repo` is the kit (defaults for templates and dist).
pub fn parse_cli(args: &[String], env: &dyn Fn(&str) -> Option<String>, repo: &Path) -> Result<Cli, CliFail> {
    let mut values: Vec<(String, String)> = Vec::new();
    let mut flags: Vec<String> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let Some(body) = a.strip_prefix("--").filter(|b| !b.is_empty()) else {
            return Err(bad_args(format!("Unexpected argument '{a}'")));
        };
        let (name, inline) = match body.split_once('=') {
            Some((n, v)) => (n, Some(v.to_string())),
            None => (body, None),
        };
        if VALUE_FLAGS.contains(&name) {
            let v = match inline {
                Some(v) => v,
                None => it.next().cloned().ok_or_else(|| bad_args(format!("Option '--{name} <value>' argument missing")))?,
            };
            values.push((name.to_string(), v));
        } else if BOOL_FLAGS.contains(&name) {
            if inline.is_some() {
                return Err(bad_args(format!("Option '--{name}' does not take an argument")));
            }
            flags.push(name.to_string());
        } else {
            return Err(bad_args(format!("Unknown option '--{name}'")));
        }
    }
    let last = |n: &str| values.iter().rev().find(|(k, _)| k == n).map(|(_, v)| v.clone());
    let home = env("HOME").map_or_else(|| PathBuf::from("."), PathBuf::from);
    let port_s = last("port").or_else(|| env("STUDIO_PORT")).unwrap_or_else(|| "4310".into());
    let port: u16 = port_s.trim().parse().map_err(|_| bad_args(format!("--port: '{port_s}' is not a port number")))?;
    let agent_url = last("agent-url").or_else(|| env("STUDIO_AGENT_URL")).filter(|v| !v.is_empty());
    let agent_port = agent::Upstream::parse(agent_url.as_deref().unwrap_or(agent::DEFAULT_AGENT_URL)).map_err(bad_args)?.connect.1;
    let remote = resolve_remote(&last, &flags, env, port, agent_port)?;
    let state_default =
        env("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map_or_else(|| home.join(".config"), PathBuf::from).join("mosio-studio");
    let pick = |flag: &str, env_name: Option<&str>, default: PathBuf| match last(flag).or_else(|| env_name.and_then(env)) {
        Some(v) => absolute(&v),
        None => absolute(&default.to_string_lossy()),
    };
    let state = pick("state", Some("STUDIO_STATE_DIR"), state_default);
    Ok(Cli {
        port,
        open: last("open"),
        workspace: pick("workspace", Some("STUDIO_WORKSPACE"), home.join("Mosio Projects")),
        templates: pick("templates", None, repo.join("fixtures")),
        agent_url: agent_url.filter(|u| u != agent::DEFAULT_AGENT_URL),
        agent_token_file: last("agent-token-file")
            .or_else(|| env("STUDIO_AGENT_TOKEN_FILE"))
            .filter(|v| !v.is_empty())
            .map_or_else(|| state.join(agent::AGENT_TOKEN_FILE_NAME), |v| absolute(&v)),
        warnings: remote.as_ref().map(|(_, w)| w.clone()).unwrap_or_default(),
        remote: remote.map(|(n, _)| n),
        state,
        dist: pick("dist", None, repo.join("apps/studio/dist")),
        allow_origin: values.iter().filter(|(k, _)| k == "allow-origin").map(|(_, v)| v.clone()).collect(),
        token: last("token").or_else(|| env("STUDIO_TOKEN")).filter(|t| !t.is_empty()),
        allow_core_override: flags.iter().any(|f| f == "allow-core-override"),
        mcp_command: last("mcp-command").or_else(|| env("STUDIO_MCP_COMMAND")).filter(|t| !t.is_empty()),
    })
}

/// `encodeURIComponent`
pub fn encode_uri_component(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// a running host
pub struct Running {
    pub host: Arc<StudioHost>,
    pub server: api::HostServer,
    pub url: String,
    pub token: String,
    pub project: Option<String>,
    pub remote: Option<Arc<net::PublicNet>>,
}

impl Running {
    /// the single JSON line of a started host: `{ok, url, token[, project]}`; in remote mode the token is not printed
    /// (logs are not a secret store; it is served to the page): `{ok, url, remote, login, listen, portRange[, project]}`
    pub fn line(&self) -> String {
        if let Some(n) = &self.remote {
            let mut o = crate::jobj![
                ("ok", true),
                ("url", self.url.clone()),
                ("remote", true),
                ("login", false),
                ("listen", format!("{}:{}", n.bind, self.server.port)),
                ("portRange", format!("{}-{}", n.port_range.0, n.port_range.1))
            ];
            if let Some(p) = &self.project {
                o.set("project", J::Str(p.clone()));
            }
            return o.compact();
        }
        let mut o = crate::jobj![("ok", true), ("url", self.url.clone()), ("token", self.token.clone())];
        if let Some(p) = &self.project {
            o.set("project", J::Str(p.clone()));
        }
        o.compact()
    }

    /// clear the focus files, close the bridges, stop listening
    pub fn stop(&mut self) {
        self.host.close();
        self.server.stop();
    }
}

/// What `run` needs to know besides the command line: where the kit is, which binary is the Core, the lock file.
pub struct Env<'a> {
    pub kit: &'a Path,
    pub mosio_bin: &'a Path,
    pub lock: Option<&'a Path>,
}

/// Start the host (listening, `--open` done); the caller prints the line and waits.
pub fn start(
    cli: Cli,
    e: &Env,
    getenv: &dyn Fn(&str) -> Option<String>,
    launcher: Option<Arc<dyn BridgeLauncher>>,
) -> Result<Running, CliFail> {
    let repo = getenv("STUDIO_REPO").filter(|v| !v.is_empty()).map_or_else(|| e.kit.to_path_buf(), |v| absolute(&v));
    let mosio_bin = getenv("MOSIO_BIN").filter(|v| !v.is_empty()).map_or_else(|| e.mosio_bin.to_path_buf(), |v| absolute(&v));
    let lock = getenv("MOSIO_LOCK")
        .filter(|v| !v.is_empty())
        .map(|v| absolute(&v))
        .or_else(|| e.lock.map(Path::to_path_buf))
        .or_else(|| Some(repo.join("toolchain.lock.json")).filter(|p| p.is_file()));
    let core_commit = getenv("MOSIO_CORE_COMMIT").filter(|v| !v.is_empty());
    let sentry_env = getenv("STUDIO_SENTRY_ENV").filter(|v| !v.is_empty()).unwrap_or_else(|| "production".into());
    let telemetry = getenv("STUDIO_SENTRY_FRONTEND_DSN").filter(|v| !v.is_empty()).map(|dsn| Telemetry {
        dsn,
        environment: sentry_env,
        release: core_commit.as_ref().map(|c| format!("mosio@{c}")),
    });
    let token = cli.token.clone().unwrap_or_else(|| host::random_hex(24));
    let mut allowed = match &cli.remote {
        Some(n) => vec![n.public_origin.clone()],
        None => vec![format!("http://127.0.0.1:{}", cli.port), format!("http://localhost:{}", cli.port)],
    };
    allowed.extend(cli.allow_origin.iter().cloned());
    let lib_dir =
        Some(getenv("MOSIO_HOME").filter(|v| !v.is_empty()).map_or_else(|| repo.join(".mosio-home/lib"), |h| absolute(&h).join("lib")));
    let launcher = launcher.unwrap_or_else(|| {
        Arc::new(RealLauncher {
            lock: lock.clone(),
            runtime_js_path: repo.join("crates/mosio/src/runtime.js"),
            lib_dir,
            allowed_origins: allowed,
            core_commit: core_commit.clone(),
            timeout: None,
            remote: cli.remote.clone(),
        })
    });
    let host = Arc::new(StudioHost::new(
        StudioOptions {
            mosio_bin,
            lock,
            templates_dir: cli.templates.clone(),
            workspace_dir: cli.workspace.clone(),
            state_dir: cli.state.clone(),
            repo_dir: repo,
            core_commit,
            telemetry,
            allow_core_override: cli.allow_core_override,
            mcp_command: cli.mcp_command.clone(),
            remote: cli.remote.is_some(),
            template_filter: None,
        },
        launcher,
    ));
    let saved = host.clone();
    let agent = agent::AgentProxy::new(
        cli.agent_url.as_deref(),
        Arc::new(move || saved.saved_agent_url()),
        cli.agent_token_file.clone(),
        token.clone(),
    )
    .map_err(bad_args)?;
    if !cli.dist.join("index.html").is_file() {
        return Err(fail(
            1,
            crate::jobj![
                ("ok", false),
                ("code", "E_STUDIO_NOT_BUILT"),
                (
                    "error",
                    format!(
                        "no built Studio in {} (needs index.html): run `npm ci && npm run build:studio` in the Mosio checkout, or re-run scripts/install.sh; the npm package does not contain the Studio sources",
                        cli.dist.display()
                    )
                )
            ],
        ));
    }
    let serve_options = api::ServeOptions {
        dist_dir: cli.dist.clone(),
        token: token.clone(),
        port: cli.port,
        extra_origins: cli.allow_origin.clone(),
        remote: cli.remote.clone(),
        agent: Arc::new(agent),
    };
    let server = api::serve(host.clone(), serve_options).map_err(|err| {
        if err.kind() == std::io::ErrorKind::AddrInUse {
            fail(
                1,
                crate::jobj![
                    ("ok", false),
                    ("code", "E_PORT_BUSY"),
                    (
                        "error",
                        format!(
                            "port {} is in use (another Studio or program holds it); pick another with --port N, or stop the other one",
                            cli.port
                        )
                    )
                ],
            )
        } else {
            fail(1, crate::jobj![("ok", false), ("code", "E_INTERNAL"), ("error", err.to_string())])
        }
    })?;
    let mut running = Running { host, url: server.url(), server, token, project: None, remote: cli.remote.clone() };
    // --open: start the project's bridge now and record it in recents, so the UI opens ?project=<dir> without asking
    if let Some(dir) = &cli.open {
        match running.host.open(&absolute(dir).to_string_lossy(), true) {
            Ok(o) => {
                let id = o.get("projectId").and_then(J::as_str).map(str::to_string);
                running.url = format!("{}/?project={}", running.server.url(), encode_uri_component(id.as_deref().unwrap_or("")));
                running.project = id;
            }
            Err(err) => {
                running.stop();
                return Err(fail(
                    1,
                    crate::jobj![("ok", false), ("code", if err.is_typed() { err.code() } else { "E_OPEN" }), ("error", err.message())],
                ));
            }
        }
    }
    Ok(running)
}

/// Run the Studio host until SIGINT or SIGTERM. A start-up failure prints its JSON line on stderr and exits the
/// process with the code the Node host used (2 for bad flags and remote mode, 1 otherwise).
pub fn run(args: &[String], kit: &Path, mosio_bin: &Path, lock: Option<&Path>) -> anyhow::Result<()> {
    let getenv = |k: &str| std::env::var(k).ok();
    let repo = getenv("STUDIO_REPO").filter(|v| !v.is_empty()).map_or_else(|| kit.to_path_buf(), |v| absolute(&v));
    let exit = |f: CliFail| -> ! {
        eprintln!("{}", f.line);
        std::process::exit(f.code)
    };
    let cli = parse_cli(args, &getenv, &repo).unwrap_or_else(|f| exit(f));
    for w in &cli.warnings {
        eprintln!("{}", crate::jobj![("ok", true), ("warning", w.clone())].compact());
    }
    let mut running = start(cli, &Env { kit, mosio_bin, lock }, &getenv, None).unwrap_or_else(|f| exit(f));
    println!("{}", running.line());
    wait_for_stop();
    running.stop();
    // the process is going away: stop what still runs for it (tests stop hosts without this)
    core::kill_all_children();
    Ok(())
}

/// Block until SIGINT or SIGTERM (Ctrl-C on Windows); the caller then closes the bridges and the listener.
fn wait_for_stop() {
    web::runtime().block_on(async {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{SignalKind, signal};
            match (signal(SignalKind::interrupt()), signal(SignalKind::terminate())) {
                (Ok(mut int), Ok(mut term)) => tokio::select! { _ = int.recv() => {}, _ = term.recv() => {} },
                _ => std::future::pending::<()>().await,
            }
        }
        #[cfg(not(unix))]
        {
            let _ = tokio::signal::ctrl_c().await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use host::OpenedBridge;
    use iface::RpcError;
    use std::collections::HashMap;

    fn env_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let m: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        move |k| m.get(k).cloned()
    }

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    #[cfg(unix)]
    fn flags_and_environment() {
        let kit = Path::new("/kit");
        let c = parse_cli(&[], &env_of(&[("HOME", "/home/u")]), kit).unwrap();
        assert_eq!(c.port, 4310);
        assert_eq!(c.workspace, Path::new("/home/u/Mosio Projects"));
        assert_eq!(c.templates, Path::new("/kit/fixtures"));
        assert_eq!(c.state, Path::new("/home/u/.config/mosio-studio"));
        assert_eq!(c.dist, Path::new("/kit/apps/studio/dist"));
        assert!(!c.allow_core_override && c.token.is_none() && c.open.is_none());
        let e = env_of(&[
            ("HOME", "/h"),
            ("XDG_CONFIG_HOME", "/xdg"),
            ("STUDIO_PORT", "5000"),
            ("STUDIO_WORKSPACE", "/w"),
            ("STUDIO_STATE_DIR", "/s"),
            ("STUDIO_TOKEN", "envtok"),
        ]);
        let c = parse_cli(&args(&["--allow-core-override"]), &e, kit).unwrap();
        assert_eq!(
            (c.port, c.workspace.as_path(), c.state.as_path(), c.token.as_deref()),
            (5000, Path::new("/w"), Path::new("/s"), Some("envtok"))
        );
        assert!(c.allow_core_override);
        let c = parse_cli(
            &args(&[
                "--port",
                "4311",
                "--open=/p",
                "--allow-origin",
                "http://a",
                "--allow-origin=http://b",
                "--token",
                "t",
                "--workspace",
                "/ws",
                "--templates",
                "/t",
                "--state",
                "/st",
                "--dist",
                "/d",
            ]),
            &e,
            kit,
        )
        .unwrap();
        assert_eq!((c.port, c.open.as_deref(), c.token.as_deref()), (4311, Some("/p"), Some("t")));
        assert_eq!(c.allow_origin, vec!["http://a".to_string(), "http://b".to_string()]);
        assert_eq!(
            (c.workspace.as_path(), c.templates.as_path(), c.state.as_path(), c.dist.as_path()),
            (Path::new("/ws"), Path::new("/t"), Path::new("/st"), Path::new("/d"))
        );
        // the Agent panel flags are accepted and ignored
        assert!(parse_cli(&args(&["--agent-url", "http://127.0.0.1:7421", "--agent-token-file=/x"]), &e, kit).is_ok());
        let e = parse_cli(&args(&["--nope"]), &env_of(&[]), kit).unwrap_err();
        assert_eq!(e.code, 2);
        assert!(parse_cli(&args(&["--port"]), &env_of(&[]), kit).is_err());
        assert!(parse_cli(&args(&["--port", "x"]), &env_of(&[]), kit).is_err());
        assert!(parse_cli(&args(&["stray"]), &env_of(&[]), kit).is_err());
    }

    #[test]
    fn remote_mode_needs_both_names_and_no_login() {
        let kit = Path::new("/k");
        let err = |a: &[&str], e: &[(&str, &str)]| parse_cli(&args(a), &env_of(e), kit).unwrap_err();
        // a stray remote flag alone is an error, not a quietly open port
        for a in [
            &["--bind", "0.0.0.0"][..],
            &["--no-login"],
            &["--insecure-http"],
            &["--port-range=4311-4330"],
            &["--public-url", "https://x.example.com"],
        ] {
            let e = err(a, &[]);
            assert_eq!(e.code, 2, "{a:?}");
            assert!(e.line.contains("--public-url and --public-subdomain-pattern together"), "{}", e.line);
        }
        assert_eq!(err(&[], &[("STUDIO_PUBLIC_URL", "https://x.example.com")]).code, 2);
        assert!(parse_cli(&[], &env_of(&[("STUDIO_PUBLIC_URL", "")]), kit).is_ok());
        let names = ["--public-url", "https://studio.example.com", "--public-subdomain-pattern", "p{port}.example-preview.net"];
        // there is no login: the host says so and asks for --no-login
        let e = err(&names, &[]);
        assert!(e.line.contains("needs --no-login"), "{}", e.line);
        let mut with_secret = names.to_vec();
        with_secret.extend(["--auth-secret-file", "/s"]);
        assert!(err(&with_secret, &[]).line.contains("login was removed"));
        // the full flag set of the Cloud sandbox
        let mut ok = names.to_vec();
        ok.extend(["--no-login", "--bind", "127.0.0.1", "--port-range", "4311-4330", "--port", "4310"]);
        let c = parse_cli(&args(&ok), &env_of(&[]), kit).unwrap();
        let n = c.remote.expect("remote mode");
        assert_eq!((n.public_origin.as_str(), n.port_range), ("https://studio.example.com", (4311, 4330)));
        assert!(c.warnings[0].starts_with("LOGIN DISABLED"));
        // the Studio port must stay out of the proxied range, and so must the agent host's
        let mut bad = names.to_vec();
        bad.extend(["--no-login", "--port", "4315"]);
        assert!(err(&bad, &[]).line.contains("outside --port-range"));
        let mut bad = names.to_vec();
        bad.extend(["--no-login", "--agent-url", "http://127.0.0.1:4320"]);
        assert!(err(&bad, &[]).line.contains("contains the agent host's port 4320"));
        // STUDIO_NO_LOGIN counts only as exactly "1"
        assert!(parse_cli(&args(&names), &env_of(&[("STUDIO_NO_LOGIN", "1")]), kit).is_ok());
        assert!(parse_cli(&args(&names), &env_of(&[("STUDIO_NO_LOGIN", "true")]), kit).is_err());
    }

    #[test]
    fn uri_component() {
        assert_eq!(encode_uri_component("/home/u/My Video"), "%2Fhome%2Fu%2FMy%20Video");
        assert_eq!(encode_uri_component("a-b_c.d!~*'()"), "a-b_c.d!~*'()");
        assert_eq!(encode_uri_component("é"), "%C3%A9");
    }

    struct Noop;
    impl BridgeLauncher for Noop {
        fn start(&self, _: &Path, _: &Path) -> Result<OpenedBridge, RpcError> {
            Ok(OpenedBridge {
                url: "http://127.0.0.1:9".into(),
                ws_url: "ws://127.0.0.1:9/rpc".into(),
                token: "b".into(),
                close: Box::new(|| {}),
            })
        }
    }

    #[test]
    fn start_prints_the_line_opens_the_project_and_reports_a_busy_port() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        std::fs::create_dir_all(p.join("dist")).unwrap();
        std::fs::write(p.join("dist/index.html"), "%MOSIO_STUDIO_TOKEN%").unwrap();
        let proj = p.join("My Proj");
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::write(proj.join("mosio.json"), r#"{"mosio":0,"name":"P"}"#).unwrap();
        let kit = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (dist, ws, st, pj) = (p.join("dist"), p.join("ws"), p.join("st"), proj.to_str().unwrap().to_string());
        let a = args(&[
            "--port",
            "0",
            "--token",
            "fixedtoken",
            "--dist",
            dist.to_str().unwrap(),
            "--workspace",
            ws.to_str().unwrap(),
            "--state",
            st.to_str().unwrap(),
            "--open",
            &pj,
        ]);
        let getenv = env_of(&[("HOME", "/nonexistent")]);
        let cli = parse_cli(&a, &getenv, &kit).unwrap();
        let mut r =
            start(cli, &Env { kit: &kit, mosio_bin: Path::new("/nonexistent/mosio"), lock: None }, &getenv, Some(Arc::new(Noop))).unwrap();
        let canon = crate::platform::canonicalize(&proj).unwrap().to_string_lossy().into_owned();
        let line = J::parse(&r.line()).unwrap();
        assert_eq!(line.get("ok"), Some(&J::Bool(true)));
        assert_eq!(line.get("token").and_then(J::as_str), Some("fixedtoken"));
        assert_eq!(line.get("project").and_then(J::as_str), Some(canon.as_str()));
        assert_eq!(
            line.get("url").and_then(J::as_str),
            Some(format!("http://127.0.0.1:{}/?project={}", r.server.port, encode_uri_component(&canon)).as_str())
        );
        assert!(r.line().starts_with(r#"{"ok":true,"url":"#));
        // it is in recents (open: confirmed by being named on the command line)
        assert!(std::fs::read_to_string(st.join("recents.json")).unwrap().contains(&J::from(canon.as_str()).compact()));
        // the same port again: E_PORT_BUSY
        let busy = parse_cli(&args(&["--port", &r.server.port.to_string(), "--dist", dist.to_str().unwrap()]), &getenv, &kit).unwrap();
        let e = start(busy, &Env { kit: &kit, mosio_bin: Path::new("/x"), lock: None }, &getenv, Some(Arc::new(Noop))).err().expect("busy");
        assert_eq!(e.code, 1);
        let j = J::parse(&e.line).unwrap();
        assert_eq!(j.get("code").and_then(J::as_str), Some("E_PORT_BUSY"));
        assert!(
            j.get("error")
                .and_then(J::as_str)
                .unwrap()
                .contains("is in use (another Studio or program holds it); pick another with --port N")
        );
        // --open of something that is not a project: the host stops and says why
        let cli =
            parse_cli(&args(&["--port", "0", "--dist", dist.to_str().unwrap(), "--open", p.join("nope").to_str().unwrap()]), &getenv, &kit)
                .unwrap();
        let e = start(cli, &Env { kit: &kit, mosio_bin: Path::new("/x"), lock: None }, &getenv, Some(Arc::new(Noop)))
            .err()
            .expect("open fails");
        assert_eq!(J::parse(&e.line).unwrap().get("code").and_then(J::as_str), Some("E_NOT_FOUND"));
        r.stop();
    }
}
