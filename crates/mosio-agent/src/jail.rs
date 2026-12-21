//! Local containment with bubblewrap.
//!
//! **Scope: local, single-user containment.** This keeps an agent process (and every Core command that reads
//! agent-controlled files) inside its session workspace on the user's own machine. It is not a hosted
//! multi-tenant sandbox: there is no cgroup quota, seccomp profile or kernel isolation beyond Linux namespaces.
//!
//! A jailed process sees:
//! - the system read-only (`/usr`, `/etc`, the `/bin` `/lib*` links), a private `/tmp`, `/proc`, `/dev`;
//! - read-write: only the directories passed in [`Spec::rw`] (the session workspace, its private HOME, its socket dir);
//! - read-only: [`Spec::ro`] (the mosio binaries, the pinned browser);
//! - no network: `--unshare-net` leaves only loopback. Providers reach the outside through two unix-socket bridges
//!   started by [`run_inside`]: the host's MCP endpoint and an HTTP CONNECT proxy ([`egress_proxy`]) that only
//!   allows the provider's API hosts.
//! - nothing else: not the project, not other sessions' journals or workspaces, not the user's HOME.
//!
//! `--die-with-parent` and the PID namespace mean killing the outer `bwrap` tears down every process inside.

use crate::error::{AResult, AgentError, E_UNSUPPORTED};
use serde_json::json;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

pub const E_SANDBOX_UNAVAILABLE: &str = "E_SANDBOX_UNAVAILABLE";
/// The sandbox (bubblewrap, user and network namespaces) is Linux-only; Windows refuses it by name.
pub const E_JAIL_UNSUPPORTED: &str = "E_JAIL_UNSUPPORTED";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    /// bubblewrap at this path.
    Bwrap(PathBuf),
    /// No containment (explicit opt-out for development hosts without bubblewrap).
    None,
}

impl Mode {
    /// `bwrap` (default; fails when bubblewrap is missing), `none`, or `auto` (bwrap when present).
    #[expect(clippy::disallowed_methods, reason = "probes fixed system paths for the bwrap binary")]
    pub fn from_flag(flag: &str) -> AResult<Mode> {
        #[cfg(windows)]
        if flag == "bwrap" {
            return Err(AgentError::new(E_JAIL_UNSUPPORTED, "the agent sandbox (bubblewrap) is Linux-only and does not exist on Windows")
                .fix("run with --sandbox none on a machine you trust, or run the Agent Host on Linux"));
        }
        let found = ["/usr/bin/bwrap", "/bin/bwrap", "/usr/local/bin/bwrap"].iter().map(PathBuf::from).find(|p| p.is_file());
        match (flag, found) {
            ("none", _) => Ok(Mode::None),
            ("bwrap" | "auto", Some(p)) => Ok(Mode::Bwrap(p)),
            ("auto", None) => Ok(Mode::None),
            ("bwrap", None) => Err(AgentError::new(E_SANDBOX_UNAVAILABLE, "bubblewrap (bwrap) is not installed")
                .fix("install bubblewrap (apt install bubblewrap), or run with --sandbox none on a trusted development machine")),
            (other, _) => Err(AgentError::new(E_UNSUPPORTED, format!("unknown sandbox mode {other:?}"))),
        }
    }
    pub fn name(&self) -> &'static str {
        match self {
            Mode::Bwrap(_) => "bwrap",
            Mode::None => "none",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Spec {
    pub rw: Vec<PathBuf>,
    pub ro: Vec<PathBuf>,
    pub cwd: PathBuf,
    /// Complete environment (the jail starts from an empty one).
    pub env: Vec<(String, String)>,
}

/// argv that runs `argv` inside the jail (or unchanged with [`Mode::None`]).
#[expect(clippy::disallowed_methods, reason = "inspects fixed system dirs and host-chosen bind sources to build the bwrap argv")]
pub fn wrap(mode: &Mode, spec: &Spec, argv: &[String]) -> Vec<String> {
    let Mode::Bwrap(bwrap) = mode else { return argv.to_vec() };
    let mut a: Vec<String> = vec![bwrap.display().to_string(), "--die-with-parent".into(), "--new-session".into(), "--unshare-all".into()];
    a.extend(["--ro-bind", "/usr", "/usr"].map(String::from));
    for d in ["/bin", "/sbin", "/lib", "/lib32", "/lib64", "/libx32"] {
        let p = Path::new(d);
        match std::fs::read_link(p) {
            Ok(target) => a.extend(["--symlink".into(), target.display().to_string(), d.into()]),
            Err(_) if p.is_dir() => a.extend(["--ro-bind".into(), d.into(), d.into()]),
            Err(_) => {}
        }
    }
    a.extend(["--ro-bind", "/etc", "/etc", "--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"].map(String::from));
    for p in &spec.ro {
        // `/usr` and `/etc` are already visible read-only; bwrap cannot bind onto a symlink (e.g. /usr/local/bin/npx),
        // so other paths are bound at their canonical location.
        let p = std::fs::canonicalize(p).unwrap_or_else(|_| p.clone());
        if p.starts_with("/usr") || p.starts_with("/etc") {
            continue;
        }
        a.extend(["--ro-bind-try".into(), p.display().to_string(), p.display().to_string()]);
    }
    for p in &spec.rw {
        a.extend(["--bind".into(), p.display().to_string(), p.display().to_string()]);
    }
    a.extend(["--chdir".into(), spec.cwd.display().to_string(), "--clearenv".into()]);
    for (k, v) in &spec.env {
        a.extend(["--setenv".into(), k.clone(), v.clone()]);
    }
    a.push("--".into());
    a.extend(argv.iter().cloned());
    a
}

/// Environment for anything running in the jail: minimal, private HOME, no host config.
pub fn base_env(home: &Path) -> Vec<(String, String)> {
    let h = home.display().to_string();
    let mut env = vec![
        ("PATH".into(), "/usr/local/bin:/usr/bin:/bin".into()),
        ("HOME".into(), h.clone()),
        ("XDG_CONFIG_HOME".into(), format!("{h}/.config")),
        ("XDG_CACHE_HOME".into(), format!("{h}/.cache")),
        ("XDG_DATA_HOME".into(), format!("{h}/.local/share")),
        ("XDG_STATE_HOME".into(), format!("{h}/.local/state")),
        ("TMPDIR".into(), "/tmp".into()),
        ("LANG".into(), std::env::var("LANG").unwrap_or_else(|_| "C.UTF-8".into())),
    ];
    if let Ok(t) = std::env::var("TERM") {
        env.push(("TERM".into(), t));
    }
    env
}

// ------------------------------------------------------------------------------------------- host-side bridges

/// Unix socket paths are limited to 107 bytes (`sun_path`), and the session run dir under a deep
/// `$XDG_STATE_HOME` (a long user name, a nested temp dir) exceeds that. Long paths are reached through the parent
/// directory's `/proc/self/fd/N` link instead; keep the returned guard alive while binding or connecting.
#[cfg(target_os = "linux")]
#[expect(clippy::disallowed_methods, reason = "opens the host-owned run dir that holds the bridge socket")]
pub fn sock_addr(path: &Path) -> std::io::Result<(Option<std::fs::File>, PathBuf)> {
    if path.as_os_str().len() < 100 {
        return Ok((None, path.to_path_buf()));
    }
    use std::os::fd::AsRawFd;
    let (parent, name) = (path.parent().unwrap_or(Path::new(".")), path.file_name().unwrap_or_default());
    let dir = std::fs::File::open(parent)?;
    let short = Path::new(&format!("/proc/self/fd/{}", dir.as_raw_fd())).join(name);
    Ok((Some(dir), short))
}

/// Without /proc (macOS, `sun_path` is 104 bytes there) a path that does not fit is an error naming the fix.
#[cfg(not(target_os = "linux"))]
pub fn sock_addr(path: &Path) -> std::io::Result<(Option<std::fs::File>, PathBuf)> {
    if path.as_os_str().len() < 100 {
        return Ok((None, path.to_path_buf()));
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        format!("the socket path {} is too long for a Unix socket; set XDG_STATE_HOME to a shorter directory", path.display()),
    ))
}

#[cfg(unix)]
#[expect(clippy::disallowed_methods, reason = "binds a bridge socket in the host-owned run dir (short /proc/self/fd path)")]
fn bind_unix(sock: &Path) -> std::io::Result<tokio::net::UnixListener> {
    let _ = std::fs::remove_file(sock);
    let (_guard, addr) = sock_addr(sock)?;
    tokio::net::UnixListener::bind(addr)
}

#[cfg(unix)]
#[expect(clippy::disallowed_methods, reason = "connects to a bridge socket in the host-owned run dir")]
async fn connect_unix(sock: &Path) -> std::io::Result<tokio::net::UnixStream> {
    let (_guard, addr) = sock_addr(sock)?;
    tokio::net::UnixStream::connect(addr).await
}

fn host_of(authority: &str) -> (&str, &str) {
    match authority.rsplit_once(':') {
        Some((h, p)) => (h.trim_start_matches('[').trim_end_matches(']'), p),
        None => (authority, "443"),
    }
}

/// `host:port` entries; a bare host allows port 443.
pub fn allowed(allow: &[String], authority: &str) -> bool {
    let (h, p) = host_of(authority);
    allow.iter().any(|a| {
        let (ah, ap) = if a.contains(':') { host_of(a) } else { (a.as_str(), "443") };
        ah.eq_ignore_ascii_case(h) && ap == p
    })
}

/// Windows: the bridges exist only for the Linux jail.
#[cfg(windows)]
fn no_jail() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::Unsupported, "E_JAIL_UNSUPPORTED: the jail bridges are Linux-only")
}

#[cfg(windows)]
pub async fn egress_proxy(_sock: PathBuf, _allow: Vec<String>, _on: impl Fn(&str, bool) + Send + Sync + 'static) -> std::io::Result<()> {
    Err(no_jail())
}

#[cfg(windows)]
pub async fn forward_unix_to_tcp(_sock: PathBuf, _target: String) -> std::io::Result<()> {
    Err(no_jail())
}

#[cfg(windows)]
pub async fn run_inside(_bridges: Vec<(String, PathBuf)>, _argv: Vec<String>) -> anyhow::Result<i32> {
    Err(no_jail().into())
}

/// HTTP CONNECT proxy on a unix socket. Only `CONNECT host:port` to an allowed authority is tunnelled; every
/// decision is reported through `on_decision(authority, allowed)`.
#[cfg(unix)]
pub async fn egress_proxy(
    sock: PathBuf,
    allow: Vec<String>,
    on_decision: impl Fn(&str, bool) + Send + Sync + 'static,
) -> std::io::Result<()> {
    let l = bind_unix(&sock)?;
    let on = std::sync::Arc::new(on_decision);
    let allow = std::sync::Arc::new(allow);
    loop {
        let (mut s, _) = l.accept().await?;
        let (on, allow) = (on.clone(), allow.clone());
        tokio::spawn(async move {
            let mut r = BufReader::new(&mut s);
            let mut line = String::new();
            if r.read_line(&mut line).await.is_err() {
                return;
            }
            loop {
                let mut h = String::new();
                match r.read_line(&mut h).await {
                    Ok(0) | Err(_) => return,
                    Ok(_) if h == "\r\n" || h == "\n" => break,
                    Ok(_) => {}
                }
            }
            let mut parts = line.split_whitespace();
            let (method, authority) = (parts.next().unwrap_or(""), parts.next().unwrap_or("").to_string());
            let ok = method.eq_ignore_ascii_case("CONNECT") && allowed(&allow, &authority);
            on(&authority, ok);
            if !ok {
                let _ = s.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n").await;
                return;
            }
            match tokio::net::TcpStream::connect(&authority).await {
                Ok(mut up) => {
                    if s.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").await.is_ok() {
                        let _ = tokio::io::copy_bidirectional(&mut s, &mut up).await;
                    }
                }
                Err(_) => {
                    let _ = s.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n").await;
                }
            }
        });
    }
}

/// Forward a unix socket to a host TCP address (the jail's only route to the MCP endpoint).
#[cfg(unix)]
pub async fn forward_unix_to_tcp(sock: PathBuf, target: String) -> std::io::Result<()> {
    let l = bind_unix(&sock)?;
    loop {
        let (mut s, _) = l.accept().await?;
        let t = target.clone();
        tokio::spawn(async move {
            if let Ok(mut up) = tokio::net::TcpStream::connect(t).await {
                let _ = tokio::io::copy_bidirectional(&mut s, &mut up).await;
            }
        });
    }
}

// ------------------------------------------------------------------------------------------- inside the jail

/// `mosio-agent jail-run --bridge 127.0.0.1:PORT=SOCK … -- cmd args…`: inside the network namespace, listen on
/// loopback ports and forward each connection to a bind-mounted unix socket, then run the provider with inherited
/// stdio and exit with its status.
#[cfg(unix)]
pub async fn run_inside(bridges: Vec<(String, PathBuf)>, argv: Vec<String>) -> anyhow::Result<i32> {
    for (listen, sock) in bridges {
        let l = tokio::net::TcpListener::bind(&listen).await?;
        tokio::spawn(async move {
            while let Ok((mut c, _)) = l.accept().await {
                let sock = sock.clone();
                tokio::spawn(async move {
                    if let Ok(mut u) = connect_unix(&sock).await {
                        let _ = tokio::io::copy_bidirectional(&mut c, &mut u).await;
                    }
                });
            }
        });
    }
    let (prog, args) = argv.split_first().ok_or_else(|| anyhow::anyhow!("jail-run: missing command"))?;
    let status = tokio::process::Command::new(prog).args(args).kill_on_drop(true).status().await?;
    Ok(status.code().unwrap_or(1))
}

pub fn decision_event(authority: &str, ok: bool) -> serde_json::Value {
    json!({ "authority": authority, "allowed": ok })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_matches_host_and_port() {
        let a = vec!["api.anthropic.com".to_string(), "127.0.0.1:9000".to_string()];
        assert!(allowed(&a, "api.anthropic.com:443"));
        assert!(!allowed(&a, "api.anthropic.com:80"));
        assert!(!allowed(&a, "evil.example:443"));
        assert!(allowed(&a, "127.0.0.1:9000"));
        assert!(!allowed(&a, "127.0.0.1:9001"));
    }

    // Linux only: elsewhere a long path is refused (see the non-Linux `sock_addr`; tested below)
    #[cfg(target_os = "linux")]
    #[tokio::test]
    #[expect(clippy::disallowed_methods, reason = "test builds a deep socket dir in a temp dir")]
    async fn long_socket_paths_work() {
        let t = tempfile::tempdir().unwrap();
        let deep = t.path().join("a".repeat(60)).join("b".repeat(60));
        std::fs::create_dir_all(&deep).unwrap();
        let sock = deep.join("egress.sock");
        assert!(sock.as_os_str().len() > 108);
        let l = bind_unix(&sock).unwrap();
        let accept = tokio::spawn(async move { l.accept().await.map(|_| ()) });
        connect_unix(&sock).await.unwrap();
        accept.await.unwrap().unwrap();
        assert!(sock.exists(), "the socket is at its real path");
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn long_socket_paths_are_refused_with_the_fix() {
        let p = Path::new("/").join("a".repeat(120)).join("egress.sock");
        let e = sock_addr(&p).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput);
        assert!(e.to_string().contains("XDG_STATE_HOME"), "{e}");
        assert!(sock_addr(Path::new("/tmp/s.sock")).unwrap().0.is_none());
    }

    #[test]
    fn wrap_binds_only_what_is_asked() {
        let spec =
            Spec { rw: vec!["/ws".into()], ro: vec!["/opt/mosio".into()], cwd: "/ws".into(), env: vec![("HOME".into(), "/home/x".into())] };
        let a = wrap(&Mode::Bwrap("/usr/bin/bwrap".into()), &spec, &["/opt/mosio".into(), "x".into()]);
        let s = a.join(" ");
        assert!(s.contains("--unshare-all") && s.contains("--die-with-parent") && s.contains("--clearenv"));
        assert!(s.contains("--bind /ws /ws") && s.contains("--ro-bind-try /opt/mosio /opt/mosio"));
        assert!(!s.contains("--share-net"));
        assert_eq!(wrap(&Mode::None, &spec, &["a".into()]), vec!["a".to_string()]);
    }
}
