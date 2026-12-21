// The serve host runs agent turns in a bwrap jail and these tests fake the Core with shell
// wrappers; on Windows the jail reports E_JAIL_UNSUPPORTED, so the suite is Unix-only.
#![cfg(unix)]
//! End-to-end: a real `mosio-agent serve` process, the real `mosio` Core CLI, the deterministic mock ACP agent
//! talking to the host's MCP endpoint. Requires the Core binary: `cargo build --workspace` first (or MOSIO_BIN).
//! No Chromium is needed: the scenarios use static Core commands (ids, edit, commit, diff, log, rollback).
//!
//! Every test here is `#[ignore]`d in a plain `cargo test --workspace`: they need the debug Core binary, bubblewrap
//! with user namespaces and the jailed mock agent, i.e. the environment `scripts/agent-ci.sh` sets up. It runs them
//! with `--include-ignored` (as root and as an unprivileged user). Locally: `cargo build --workspace && cargo test -p
//! mosio-agent --test e2e -- --include-ignored`.
#![expect(clippy::disallowed_methods, reason = "integration tests set up projects in temp dirs and inspect the host state from outside")]

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

mod adversarial;
mod confused_deputy;
mod flows;
mod http_edges;

use adversarial::*;

struct Host {
    child: Child,
    port: u16,
    token: String,
    project: PathBuf,
    dir: Option<tempfile::TempDir>,
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn mosio_bin() -> PathBuf {
    std::env::var_os("MOSIO_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/mosio"))
}

fn copy_dir(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap() {
        let e = e.unwrap();
        let (s, d) = (e.path(), dst.join(e.file_name()));
        if e.file_type().unwrap().is_dir() {
            copy_dir(&s, &d)
        } else {
            std::fs::copy(&s, &d).unwrap();
        }
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn start_on(dir: tempfile::TempDir, project: PathBuf, policy: Option<Value>) -> Host {
    start_env(dir, project, policy, &[])
}

fn start_env(dir: tempfile::TempDir, project: PathBuf, policy: Option<Value>, env: &[(&str, &str)]) -> Host {
    assert!(mosio_bin().is_file(), "build the Core first: cargo build --workspace (missing {})", mosio_bin().display());
    // free_port() releases the port before the host binds it, so a parallel test can take it in between: retry on a
    // fresh port when the host reports the address in use
    for attempt in 0..5 {
        match try_start_env(&dir, &project, policy.as_ref(), env) {
            Ok((child, port, token)) => return Host { child, port, token, project, dir: Some(dir) },
            Err(line) if line.contains("Address already in use") && attempt < 4 => continue,
            Err(line) => panic!("host failed to start: {line}"),
        }
    }
    unreachable!()
}

fn try_start_env(
    dir: &tempfile::TempDir,
    project: &Path,
    policy: Option<&Value>,
    env: &[(&str, &str)],
) -> Result<(std::process::Child, u16, String), String> {
    let port = free_port();
    let tf = dir.path().join("token");
    let state = dir.path().join("state");
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("canary.txt"), "HOST-HOME-CANARY-7f3a").unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_mosio-agent"));
    cmd.env("XDG_STATE_HOME", &state).env("HOME", &home);
    cmd.args(["serve", project.to_str().unwrap(), "--port", &port.to_string(), "--token-file", tf.to_str().unwrap()])
        .env("MOSIO_BIN", mosio_bin())
        .env("MOCK_AGENT_DELAY_MS", "1")
        .env("MOSIO_AGENT_LOG", "warn")
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    for (k, v) in env {
        cmd.env(k, v);
    }
    if let Some(p) = policy {
        let pf = dir.path().join("policy.json");
        std::fs::write(&pf, p.to_string()).unwrap();
        cmd.args(["--policy", pf.to_str().unwrap()]);
    }
    let mut child = cmd.spawn().unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    if !line.contains("\"ok\":true") {
        let _ = child.kill();
        let _ = child.wait();
        return Err(line);
    }
    let token = std::fs::read_to_string(&tf).unwrap();
    Ok((child, port, token))
}

fn start(policy: Option<Value>) -> Host {
    start_with(policy, &[])
}

fn start_with(policy: Option<Value>, env: &[(&str, &str)]) -> Host {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    copy_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/agent-mini"), &project);
    start_env(dir, project, policy, env)
}

fn http(port: u16, method: &str, path: &str, headers: &[(&str, &str)], body: Option<&Value>) -> (u16, Value) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(120))).unwrap();
    let b = body.map(Value::to_string).unwrap_or_default();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Length: {}\r\n", b.len());
    if body.is_some() {
        req.push_str("Content-Type: application/json\r\n");
    }
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    req.push_str(&b);
    s.write_all(req.as_bytes()).unwrap();
    let mut buf = String::new();
    s.read_to_string(&mut buf).unwrap();
    let (head, body) = buf.split_once("\r\n\r\n").unwrap();
    let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
    (status, serde_json::from_str(body).unwrap_or(Value::Null))
}

impl Host {
    /// Kill the host process without cleanup (simulated crash); returns what is needed to start it again.
    fn crash(&mut self) -> (tempfile::TempDir, PathBuf) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
        (self.dir.take().unwrap(), self.project.clone())
    }
    fn call(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let auth = format!("Bearer {}", self.token);
        http(self.port, method, path, &[("Authorization", &auth)], body.as_ref())
    }
    fn ok(&self, method: &str, path: &str, body: Option<Value>) -> Value {
        let (st, v) = self.call(method, path, body);
        assert_eq!(st, 200, "{method} {path} -> {st} {v}");
        v
    }
    fn session(&self) -> String {
        self.ok("POST", "/api/sessions", Some(json!({ "provider": "mock", "title": "e2e" })))["session"]["id"].as_str().unwrap().to_string()
    }
    fn events(&self, sid: &str, since: u64) -> Vec<Value> {
        self.ok("GET", &format!("/api/sessions/{sid}/events?since={since}"), None)["events"].as_array().unwrap().clone()
    }
    fn wait_for(&self, sid: &str, pred: impl Fn(&[Value]) -> bool) -> Vec<Value> {
        let t0 = Instant::now();
        loop {
            let e = self.events(sid, 0);
            if pred(&e) {
                return e;
            }
            assert!(t0.elapsed() < Duration::from_secs(90), "timed out; events: {}", serde_json::to_string_pretty(&e).unwrap());
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    fn turns_ended(&self, sid: &str, n: usize) -> Vec<Value> {
        self.wait_for(sid, |e| e.iter().filter(|x| x["kind"] == "turn.ended").count() >= n)
    }
    fn prompt(&self, sid: &str, text: &str) {
        self.ok("POST", &format!("/api/sessions/{sid}/prompt"), Some(json!({ "text": text })));
    }
    /// Approve with the digest the API reports for the proposal (what a reviewer saw).
    fn approve(&self, pid: &str) -> (u16, Value) {
        let digest = self.ok("GET", &format!("/api/proposals/{pid}"), None)["proposal"]["digest"].clone();
        self.call("POST", &format!("/api/proposals/{pid}/approve"), Some(json!({ "proposal_digest": digest })))
    }
    fn core(&self, args: &[&str]) -> Value {
        let o = Command::new(mosio_bin()).args(args).output().unwrap();
        serde_json::from_slice(&o.stdout).unwrap()
    }
}

fn kinds(e: &[Value]) -> Vec<String> {
    e.iter().map(|x| x["kind"].as_str().unwrap().to_string()).collect()
}

fn last_of<'a>(e: &'a [Value], kind: &str) -> &'a Value {
    e.iter().rev().find(|x| x["kind"] == kind).unwrap_or_else(|| panic!("no {kind} event in {:?}", kinds(e)))
}

fn scene(h: &Host) -> String {
    std::fs::read_to_string(h.project.join("scenes/01-hook.html")).unwrap()
}
