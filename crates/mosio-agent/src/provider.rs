//! Agent Provider Adapter: how to start an ACP agent, which environment it may see, and what is known about it.
//!
//! All providers speak ACP v1 over stdio; there is no per-provider protocol code. A provider is data: a command,
//! an environment allowlist and notes on licensing and authentication. Behaviour differences are handled through
//! capability negotiation in `acp.rs`. Local subprocesses are the only transport implemented; [`Transport`] leaves
//! room for a remote transport (ACP's Streamable HTTP/WebSocket transport is still a Draft RFD).

use crate::error::{AResult, AgentError, E_PROVIDER_SPAWN, E_UNKNOWN_PROVIDER};
use crate::redact;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, BufReader};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Transport {
    /// Spawn `command` locally; ACP over its stdin/stdout.
    Stdio,
    /// Reserved: remote ACP endpoint. Not implemented (ACP remote transport is a Draft RFD).
    Remote { url: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderSpec {
    pub id: String,
    pub name: String,
    pub transport: Transport,
    /// Program and arguments. `{self}` is replaced with the path of the running mosio-agent binary.
    pub command: Vec<String>,
    /// Host environment variables passed through when set (provider credentials, proxies). Nothing else leaks.
    #[serde(default)]
    pub env_pass: Vec<String>,
    /// Fixed environment for the provider.
    #[serde(default)]
    pub env_set: Vec<(String, String)>,
    pub license: String,
    pub auth: String,
    pub notes: String,
    /// Deterministic test provider.
    #[serde(default)]
    pub test_only: bool,
    /// Hosts (`host` = port 443, or `host:port`) the jailed provider may reach through the egress proxy.
    #[serde(default)]
    pub egress_allow: Vec<String>,
}

pub fn builtin() -> Vec<ProviderSpec> {
    vec![
        ProviderSpec {
            id: "mock".into(),
            name: "Mosio mock agent".into(),
            transport: Transport::Stdio,
            command: vec!["{self}".into(), "mock-agent".into()],
            env_pass: vec![
                "MOCK_AGENT_DELAY_MS".into(),
                "MOCK_AGENT_MCP".into(),
                "MOCK_AGENT_REQUIRE_AUTH".into(),
                "MOCK_AGENT_API_KEY".into(),
            ],
            env_set: vec![],
            license: "Mosio (this repository)".into(),
            auth: "none".into(),
            notes: "Deterministic ACP v1 agent for tests and the playground; calls Mosio tools over MCP.".into(),
            test_only: true,
            egress_allow: vec![],
        },
        ProviderSpec {
            id: "codex".into(),
            name: "Codex (codex-acp)".into(),
            transport: Transport::Stdio,
            command: vec!["npx".into(), "-y".into(), "@agentclientprotocol/codex-acp@2.11.0".into()],
            env_pass: vec!["CODEX_API_KEY".into(), "OPENAI_API_KEY".into(), "HTTPS_PROXY".into(), "NPM_CONFIG_CACHE".into()],
            // Hide the ChatGPT browser login: hosted/automated use must use API keys.
            env_set: vec![("NO_BROWSER".into(), "1".into())],
            license: "Apache-2.0 (adapter and @openai/codex)".into(),
            auth: "API key (CODEX_API_KEY or OPENAI_API_KEY). ChatGPT sign-in only on the user's own machine, never in hosted Mosio."
                .into(),
            notes: "Advertises loadSession, resume, list, close; MCP over stdio and http; usage_update without cost.".into(),
            test_only: false,
            egress_allow: vec!["api.openai.com".into(), "chatgpt.com".into(), "registry.npmjs.org".into()],
        },
        ProviderSpec {
            id: "claude".into(),
            name: "Claude Agent (claude-agent-acp)".into(),
            transport: Transport::Stdio,
            command: vec!["npx".into(), "-y".into(), "@agentclientprotocol/claude-agent-acp@0.111.0".into(), "--hide-claude-auth".into()],
            env_pass: vec!["ANTHROPIC_API_KEY".into(), "HTTPS_PROXY".into(), "NPM_CONFIG_CACHE".into()],
            env_set: vec![],
            license: "Adapter Apache-2.0; wraps the proprietary Claude Agent SDK / Claude Code (Anthropic Commercial Terms)".into(),
            auth: "ANTHROPIC_API_KEY. Consumer Claude plans must not be routed through Mosio (--hide-claude-auth).".into(),
            notes: "Advertises loadSession, resume, list, close; MCP over stdio/http/sse; usage_update with cost.".into(),
            test_only: false,
            egress_allow: vec!["api.anthropic.com".into(), "registry.npmjs.org".into()],
        },
        ProviderSpec {
            id: "opencode".into(),
            name: "OpenCode".into(),
            transport: Transport::Stdio,
            command: vec!["opencode".into(), "acp".into()],
            env_pass: vec!["OPENAI_API_KEY".into(), "ANTHROPIC_API_KEY".into(), "OPENROUTER_API_KEY".into(), "HTTPS_PROXY".into()],
            env_set: vec![],
            license: "MIT".into(),
            auth: "Provider keys via opencode configuration (terminal auth method `opencode auth login`).".into(),
            notes: "Native ACP; MCP over stdio and http; usage_update with cost.".into(),
            test_only: false,
            egress_allow: vec!["api.openai.com".into(), "api.anthropic.com".into(), "openrouter.ai".into()],
        },
    ]
}

/// Built-ins, then entries from `$MOSIO_AGENT_PROVIDERS` (a JSON array of specs) overriding by id.
#[expect(clippy::disallowed_methods, reason = "reads the operator-chosen MOSIO_AGENT_PROVIDERS file")]
pub fn load_all() -> Vec<ProviderSpec> {
    let mut all = builtin();
    if let Some(p) = std::env::var_os("MOSIO_AGENT_PROVIDERS")
        && let Ok(extra) = std::fs::read(&p)
            .map_err(|e| e.to_string())
            .and_then(|b| serde_json::from_slice::<Vec<ProviderSpec>>(&b).map_err(|e| e.to_string()))
    {
        for s in extra {
            all.retain(|x| x.id != s.id);
            all.push(s);
        }
    }
    all
}

pub fn find(all: &[ProviderSpec], id: &str) -> AResult<ProviderSpec> {
    all.iter().find(|p| p.id == id).cloned().ok_or_else(|| AgentError::new(E_UNKNOWN_PROVIDER, format!("no provider {id:?}")))
}

#[expect(clippy::disallowed_methods, reason = "resolves a provider program on the operator PATH")]
fn resolve_program(p: &str) -> Option<PathBuf> {
    if p == "{self}" {
        return std::env::current_exe().ok();
    }
    let path = Path::new(p);
    if path.is_absolute() {
        return path.is_file().then(|| path.to_path_buf());
    }
    std::env::var_os("PATH").and_then(|paths| std::env::split_paths(&paths).map(|d| d.join(p)).find(|c| c.is_file()))
}

/// Discovery: is the provider runnable here, and which credentials are present (names only, never values)?
pub fn discover(spec: &ProviderSpec) -> serde_json::Value {
    let program = spec.command.first().map(String::as_str).unwrap_or("");
    let found = resolve_program(program);
    let creds: Vec<&String> = spec.env_pass.iter().filter(|k| redact::is_secret_env(k) && std::env::var_os(k).is_some()).collect();
    let needs_creds = spec.env_pass.iter().any(|k| redact::is_secret_env(k));
    serde_json::json!({
        "id": spec.id, "name": spec.name, "license": spec.license, "auth": spec.auth, "notes": spec.notes, "test_only": spec.test_only,
        "transport": spec.transport,
        "command": spec.command,
        "available": found.is_some() && matches!(spec.transport, Transport::Stdio),
        "program": found,
        "credentials_present": creds,
        "credentials_required": needs_creds,
        "unavailable_reason": if found.is_none() { Some(format!("{program} not found on PATH")) } else { None },
    })
}

/// A running provider process (the outer `bwrap` when jailed: killing it tears down the whole jail).
pub struct Process {
    pub child: tokio::process::Child,
    pub pid: Option<u32>,
    /// Last lines of stderr (redacted), for crash reports.
    pub stderr_tail: Arc<Mutex<VecDeque<String>>>,
    /// Host-side bridge tasks (MCP forwarder, egress proxy); aborted with the process.
    pub bridges: Vec<tokio::task::JoinHandle<()>>,
}

#[cfg(unix)]
const SIGTERM: i32 = libc::SIGTERM;
#[cfg(unix)]
const SIGKILL: i32 = libc::SIGKILL;
// Windows: no process groups to signal; `terminate` and `kill_now` end the provider by handle (start_kill)
#[cfg(windows)]
const SIGTERM: i32 = 15;
#[cfg(windows)]
const SIGKILL: i32 = 9;

impl Process {
    #[cfg_attr(windows, expect(clippy::unused_self, reason = "no process groups on Windows"))]
    fn signal_group(&self, sig: i32) {
        #[cfg(windows)]
        let _ = sig;
        #[cfg(unix)]
        if let Some(pid) = self.pid {
            // SAFETY: kill(2) on the process group we created with process_group(0); no memory is shared.
            unsafe {
                libc::kill(-(pid as i32), sig);
            }
        }
    }

    /// SIGTERM the group, wait `grace`, then SIGKILL the group and reap.
    pub async fn terminate(&mut self, grace: std::time::Duration) {
        for b in self.bridges.drain(..) {
            b.abort();
        }
        if matches!(self.child.try_wait(), Ok(Some(_))) {
            self.signal_group(SIGKILL); // stray group members of an exited leader
            return;
        }
        self.signal_group(SIGTERM);
        if tokio::time::timeout(grace, self.child.wait()).await.is_err() {
            self.signal_group(SIGKILL);
            let _ = self.child.start_kill();
            let _ = self.child.wait().await;
        } else {
            self.signal_group(SIGKILL);
        }
    }

    /// Synchronous best effort for drop paths: SIGKILL the group.
    pub fn kill_now(&mut self) {
        for b in self.bridges.drain(..) {
            b.abort();
        }
        self.signal_group(SIGKILL);
        let _ = self.child.start_kill();
    }
}

/// Called with each egress decision (authority, allowed).
pub type EgressHook = Arc<dyn Fn(&str, bool) + Send + Sync>;

/// Where a session's provider runs.
pub struct SpawnCtx<'a> {
    pub jail: &'a crate::jail::Mode,
    pub workspace: &'a Path,
    pub home: &'a Path,
    pub run: &'a Path,
    /// Host MCP port (the jail exposes the same port on its loopback).
    pub mcp_port: u16,
    /// Extra egress authorities from the operator (`MOSIO_AGENT_EGRESS_ALLOW_EXTRA`, comma separated).
    pub egress_extra: Vec<String>,
    /// Egress decisions, for the journal and audit log.
    pub on_egress: EgressHook,
}

/// Port of the egress proxy on the jail's loopback.
pub const EGRESS_PORT: u16 = 18_080;

#[expect(clippy::disallowed_methods, reason = "waits for the bridge sockets in the host-owned run dir")]
pub fn spawn(
    spec: &ProviderSpec,
    cx: &SpawnCtx<'_>,
    extra_env: &[(String, String)],
) -> AResult<(Process, tokio::process::ChildStdout, tokio::process::ChildStdin)> {
    if !matches!(spec.transport, Transport::Stdio) {
        return Err(AgentError::new(crate::error::E_UNSUPPORTED, "remote ACP transport is not implemented"));
    }
    let program = spec.command.first().ok_or_else(|| AgentError::new(E_PROVIDER_SPAWN, "empty command"))?;
    let exe = resolve_program(program)
        .ok_or_else(|| AgentError::new(E_PROVIDER_SPAWN, format!("{program} not found")).fix("install the provider or adjust PATH"))?;
    let me = std::env::current_exe().map_err(|e| AgentError::new(E_PROVIDER_SPAWN, e.to_string()))?;
    for d in [cx.workspace, cx.home, cx.run] {
        crate::store::mkdir_private(d)?;
    }
    // Environment: private HOME (no user config, no credential files), allowlisted credentials by name.
    let mut env = crate::jail::base_env(cx.home);
    for k in &spec.env_pass {
        if let Ok(v) = std::env::var(k) {
            if redact::is_secret_env(k) {
                redact::register(&v);
            }
            env.push((k.clone(), v));
        }
    }
    env.extend(spec.env_set.iter().cloned());
    env.extend(extra_env.iter().cloned());
    let mut argv: Vec<String> = std::iter::once(exe.display().to_string()).chain(spec.command[1..].iter().cloned()).collect();
    let mut bridges = Vec::new();
    if let crate::jail::Mode::Bwrap(_) = cx.jail {
        let proxy = format!("http://127.0.0.1:{EGRESS_PORT}");
        for k in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"] {
            env.push((k.into(), proxy.clone()));
        }
        env.push(("NO_PROXY".into(), "127.0.0.1,localhost".into()));
        env.push(("no_proxy".into(), "127.0.0.1,localhost".into()));
        env.push(("NODE_USE_ENV_PROXY".into(), "1".into()));
        let (mcp_sock, egress_sock) = (cx.run.join("mcp.sock"), cx.run.join("egress.sock"));
        let mut allow = spec.egress_allow.clone();
        allow.extend(cx.egress_extra.iter().cloned());
        let on = cx.on_egress.clone();
        let es = egress_sock.clone();
        bridges.push(tokio::spawn(async move {
            let _ = crate::jail::egress_proxy(es, allow, move |a, ok| on(a, ok)).await;
        }));
        let ms = mcp_sock.clone();
        let target = format!("127.0.0.1:{}", cx.mcp_port);
        bridges.push(tokio::spawn(async move {
            let _ = crate::jail::forward_unix_to_tcp(ms, target).await;
        }));
        let mut inner = vec![
            me.display().to_string(),
            "jail-run".into(),
            "--bridge".into(),
            format!("127.0.0.1:{}={}", cx.mcp_port, mcp_sock.display()),
            "--bridge".into(),
            format!("127.0.0.1:{EGRESS_PORT}={}", egress_sock.display()),
            "--".into(),
        ];
        inner.extend(argv.iter().map(|a| if a == "{self}" { me.display().to_string() } else { a.clone() }));
        let ro = vec![me.clone(), exe];
        let spec_j = crate::jail::Spec {
            rw: vec![cx.workspace.into(), cx.home.into(), cx.run.into()],
            ro,
            cwd: cx.workspace.into(),
            env: env.clone(),
        };
        argv = crate::jail::wrap(cx.jail, &spec_j, &inner);
        env.clear();
    } else {
        argv = argv.into_iter().map(|a| if a == "{self}" { me.display().to_string() } else { a }).collect();
    }
    // Wait until the bridge sockets exist before the provider can try to use them.
    for _ in 0..100 {
        if bridges.is_empty() || (cx.run.join("mcp.sock").exists() && cx.run.join("egress.sock").exists()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let mut cmd = tokio::process::Command::new(&argv[0]);
    cmd.args(&argv[1..]).current_dir(cx.workspace).env_clear();
    for (k, v) in &env {
        cmd.env(k, v);
    }
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);
    crate::core::set_parent_death_signal(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| AgentError::new(E_PROVIDER_SPAWN, format!("cannot start {}: {e}", spec.id)))?;
    let stdout = child.stdout.take().expect("piped");
    let stdin = child.stdin.take().expect("piped");
    let stderr = child.stderr.take().expect("piped");
    let tail = Arc::new(Mutex::new(VecDeque::with_capacity(64)));
    let t2 = tail.clone();
    let id = spec.id.clone();
    tokio::spawn(async move {
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(l)) = lines.next_line().await {
            let l = redact::text(&l);
            crate::log::debug("provider.stderr", serde_json::json!({ "provider": id, "line": l }));
            let mut t = t2.lock().unwrap_or_else(|e| e.into_inner());
            if t.len() == 64 {
                t.pop_front();
            }
            t.push_back(l);
        }
    });
    let pid = child.id();
    Ok((Process { child, pid, stderr_tail: tail, bridges }, stdout, stdin))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_are_well_formed_and_mock_is_test_only() {
        let all = builtin();
        assert!(find(&all, "mock").unwrap().test_only);
        assert!(find(&all, "nope").is_err());
        for p in &all {
            assert!(!p.command.is_empty());
            // credentials are passed by name, never embedded
            assert!(p.env_set.iter().all(|(k, _)| !redact::is_secret_env(k)));
        }
        let d = discover(&find(&all, "mock").unwrap());
        assert_eq!(d["available"], true);
    }
}
