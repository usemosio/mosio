//! `mosio login` / `logout` / `whoami` against a local mock authorization server (fixtures in tests/fixtures/oauth).
//! No real service is contacted and no real token is involved.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::TcpListener;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

fn fixture(name: &str, base: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/oauth").join(name);
    std::fs::read_to_string(p).unwrap().replace("{BASE}", base)
}

#[derive(Debug, Clone)]
struct Req {
    method: String,
    path: String,
    auth: Option<String>,
    form: Vec<(String, String)>,
}

impl Req {
    fn get(&self, k: &str) -> Option<&str> {
        self.form.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str())
    }
}

/// A mock authorization server on a loopback port. Device-grant token answers are served from a queue.
struct Mock {
    base: String,
    log: Arc<Mutex<Vec<Req>>>,
}

struct Script {
    metadata: Box<dyn Fn(&str) -> String + Send>,
    /// answers (status, body) to successive device-code token requests
    device_tokens: VecDeque<(u16, Value)>,
}

fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

fn read_request(s: &mut std::net::TcpStream) -> Option<Req> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        let n = s.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break p + 4;
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let len: usize =
        head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap())).unwrap_or(0);
    while buf.len() < head_end + len {
        let n = s.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let mut first = head.lines().next()?.split_whitespace();
    let (method, path) = (first.next()?.to_string(), first.next()?.to_string());
    let auth =
        head.lines().find_map(|l| l.strip_prefix("Authorization: ").or_else(|| l.strip_prefix("authorization: "))).map(str::to_string);
    let body = String::from_utf8_lossy(&buf[head_end..head_end + len]).to_string();
    let form =
        body.split('&').filter(|p| !p.is_empty()).filter_map(|p| p.split_once('=')).map(|(k, v)| (unescape(k), unescape(v))).collect();
    Some(Req { method, path, auth, form })
}

impl Mock {
    fn start(script: Script) -> Mock {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let log: Arc<Mutex<Vec<Req>>> = Default::default();
        let (b, lg) = (base.clone(), log.clone());
        let script = Arc::new(Mutex::new(script));
        let challenge: Arc<Mutex<Option<String>>> = Default::default();
        std::thread::spawn(move || {
            for stream in l.incoming() {
                let Ok(mut s) = stream else { break };
                let Some(req) = read_request(&mut s) else { continue };
                lg.lock().unwrap().push(req.clone());
                let (status, body) = match (req.method.as_str(), req.path.as_str()) {
                    ("GET", p) if p.starts_with("/.well-known/oauth-authorization-server") => (200, (script.lock().unwrap().metadata)(&b)),
                    ("POST", "/oauth/device") => {
                        *challenge.lock().unwrap() = req.get("code_challenge").map(String::from);
                        (200, fixture("device_response.json", &b))
                    }
                    ("POST", "/oauth/token") if req.get("grant_type") == Some("refresh_token") => {
                        if req.get("refresh_token") == Some("fixture-refresh-token-1") {
                            (200, fixture("token_refreshed.json", &b))
                        } else {
                            (400, json!({ "error": "invalid_grant" }).to_string())
                        }
                    }
                    ("POST", "/oauth/token") => {
                        let (st, mut v) =
                            script.lock().unwrap().device_tokens.pop_front().unwrap_or((400, json!({ "error": "expired_token" })));
                        if st == 200
                            && let Some(c) = challenge.lock().unwrap().clone()
                        {
                            // PKCE: the verifier must hash to the challenge the device request carried
                            let ok = req.get("code_verifier").is_some_and(|v| URL_SAFE_NO_PAD.encode(Sha256::digest(v.as_bytes())) == c);
                            if !ok {
                                v = json!({ "error": "invalid_grant", "error_description": "pkce" });
                                (400, v.to_string())
                            } else {
                                (st, v.to_string())
                            }
                        } else {
                            (st, v.to_string())
                        }
                    }
                    ("GET", "/oauth/userinfo") => {
                        if req.auth.as_deref().is_some_and(|a| a.starts_with("Bearer fixture-access-token-")) {
                            (200, fixture("userinfo.json", &b))
                        } else {
                            (401, "{}".into())
                        }
                    }
                    ("POST", "/oauth/revoke") => (200, "{}".into()),
                    _ => (404, "{}".into()),
                };
                let resp = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes());
            }
        });
        Mock { base, log }
    }

    fn requests(&self, path: &str) -> Vec<Req> {
        self.log.lock().unwrap().iter().filter(|r| r.path == path).cloned().collect()
    }
}

fn standard() -> Script {
    Script {
        metadata: Box::new(|b| fixture("metadata.json", b)),
        device_tokens: VecDeque::from([
            (400, json!({ "error": "authorization_pending" })),
            (400, json!({ "error": "slow_down" })),
            (200, serde_json::from_str(include_str!("fixtures/oauth/token_success.json")).unwrap()),
        ]),
    }
}

struct Env {
    dir: tempfile::TempDir,
}

impl Env {
    fn new() -> Env {
        Env { dir: tempfile::tempdir().unwrap() }
    }
    fn creds(&self) -> PathBuf {
        self.dir.path().join("mosio/credentials.json")
    }
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_mosio"))
            .args(args)
            .env("XDG_CONFIG_HOME", self.dir.path())
            .env("HOME", self.dir.path())
            .env("MOSIO_LOGIN_FAST", "1")
            .env_remove("MOSIO_ISSUER")
            .env_remove("MOSIO_REMOTE_TOKEN")
            .output()
            .unwrap()
    }
    fn file(&self) -> Value {
        serde_json::from_slice(&std::fs::read(self.creds()).unwrap()).unwrap()
    }
}

fn host(base: &str) -> &str {
    base.strip_prefix("http://").unwrap()
}

/// The `code` of a failed command (errors are JSON on stdout, exit status 2).
fn code_of(o: &Output) -> String {
    assert!(!o.status.success(), "should have failed: {}", String::from_utf8_lossy(&o.stdout));
    out(o)["code"].as_str().unwrap_or_default().to_string()
}

fn out(o: &Output) -> Value {
    serde_json::from_slice(&o.stdout).unwrap_or_else(|_| panic!("stdout is not JSON: {}", String::from_utf8_lossy(&o.stdout)))
}

#[test]
fn login_whoami_logout_through_the_device_grant() {
    let m = Mock::start(standard());
    let e = Env::new();
    // an entry for another host, in the older plain-string form, must survive
    std::fs::create_dir_all(e.creds().parent().unwrap()).unwrap();
    std::fs::write(e.creds(), r#"{"hub.example": "plain-token"}"#).unwrap();
    #[cfg(unix)] // Windows has no Unix modes; the credentials file is private to the user profile
    std::fs::set_permissions(e.creds(), std::fs::Permissions::from_mode(0o600)).unwrap();

    let resource = format!("{}/mcp", m.base);
    let o = e.run(&["login", "--issuer", &m.base, "--resource", &resource]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v = out(&o);
    assert_eq!(v["ok"], true);
    assert_eq!(v["account"]["email"], "dina@example.test");
    assert_eq!(v["refreshable"], true);
    // what the person is told goes to stderr, in English like the rest of the CLI, with the code; stdout carries no token
    let (so, se) = (String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert!(se.contains("BCDF-2345") && se.contains("Open ") && se.contains("enter the code"), "{se}");
    assert!(!so.contains("fixture-access-token") && !se.contains("fixture-access-token") && !se.contains("fixture-refresh-token"));

    // the device request asked for PKCE S256 and the scopes; the file is private and keeps the other entry
    let d = &m.requests("/oauth/device")[0];
    assert_eq!(d.get("code_challenge_method"), Some("S256"));
    assert_eq!(d.get("client_id"), Some("mosio-cli"));
    assert!(d.get("scope").unwrap().contains("offline_access"));
    assert_eq!(d.get("resource"), Some(resource.as_str()));
    #[cfg(unix)] // Windows has no Unix modes; the credentials file is private to the user profile
    assert_eq!(std::fs::metadata(e.creds()).unwrap().permissions().mode() & 0o777, 0o600);
    let f = e.file();
    assert_eq!(f["hub.example"], "plain-token");
    assert_eq!(f[host(&m.base)]["access_token"], "fixture-access-token-1");
    assert_eq!(f[host(&m.base)]["refresh_token"], "fixture-refresh-token-1");
    // three polls: pending, slow_down, success
    assert_eq!(m.requests("/oauth/token").len(), 3);

    // the Hub client's own token lookup reads the new entry
    let w = out(&e.run(&["whoami", "--issuer", &m.base]));
    assert_eq!(w["logged_in"], true);
    assert_eq!(w["account"]["sub"], "user-123");
    assert!(!w.to_string().contains("fixture-"), "whoami never prints a token");

    let l = out(&e.run(&["logout", "--issuer", &m.base]));
    assert_eq!((l["removed"].clone(), l["revoked"].clone()), (json!(true), json!(true)));
    assert_eq!(m.requests("/oauth/revoke").len(), 2, "refresh and access token revoked");
    let f = e.file();
    assert!(f.get(host(&m.base)).is_none());
    assert_eq!(f["hub.example"], "plain-token");
    let w = out(&e.run(&["whoami", "--issuer", &m.base]));
    assert_eq!(w["logged_in"], false);
    assert!(w["hint"].as_str().unwrap().contains("mosio login"));
}

#[test]
fn pkce_is_left_out_when_the_issuer_does_not_list_it() {
    let mut s = standard();
    s.metadata = Box::new(|b| {
        let mut v: Value = serde_json::from_str(&fixture("metadata.json", b)).unwrap();
        v.as_object_mut().unwrap().remove("code_challenge_methods_supported");
        v.to_string()
    });
    let m = Mock::start(s);
    let e = Env::new();
    assert!(e.run(&["login", "--issuer", &m.base]).status.success());
    assert!(m.requests("/oauth/device")[0].get("code_challenge").is_none());
    assert!(m.requests("/oauth/token").iter().all(|r| r.get("code_verifier").is_none()));
}

#[test]
fn a_plain_login_asks_for_the_cloud_mcp_resource_and_the_videos_scopes() {
    let m = Mock::start(standard());
    let e = Env::new();
    assert!(e.run(&["login", "--issuer", &m.base]).status.success());
    let d = &m.requests("/oauth/device")[0];
    // what Mosio Cloud needs to issue a token its REST API, MCP server and Hub accept
    assert_eq!(d.get("resource"), Some(format!("{}/mcp", m.base).as_str()));
    let scopes: Vec<&str> = d.get("scope").unwrap().split(' ').collect();
    assert!(scopes.contains(&"videos:read") && scopes.contains(&"videos:create"), "{scopes:?}");
}

#[test]
fn an_expired_token_is_refreshed_and_the_new_refresh_token_is_kept() {
    let m = Mock::start(standard());
    let e = Env::new();
    assert!(e.run(&["login", "--issuer", &m.base]).status.success());
    // the access token has ended
    let mut f = e.file();
    f[host(&m.base)]["expires_at"] = json!(1);
    std::fs::write(e.creds(), f.to_string()).unwrap();
    let w = out(&e.run(&["whoami", "--issuer", &m.base]));
    assert_eq!(w["logged_in"], true, "{w}");
    let refresh: Vec<_> = m.requests("/oauth/token").into_iter().filter(|r| r.get("grant_type") == Some("refresh_token")).collect();
    assert_eq!(refresh.len(), 1);
    assert_eq!(refresh[0].get("refresh_token"), Some("fixture-refresh-token-1"));
    let f = e.file();
    assert_eq!(f[host(&m.base)]["access_token"], "fixture-access-token-2");
    assert_eq!(f[host(&m.base)]["refresh_token"], "fixture-refresh-token-2");
    assert!(f[host(&m.base)]["expires_at"].as_u64().unwrap() > 1_000_000);
    #[cfg(unix)] // Windows has no Unix modes; the credentials file is private to the user profile
    assert_eq!(std::fs::metadata(e.creds()).unwrap().permissions().mode() & 0o777, 0o600);
    // userinfo was asked with the new token
    assert_eq!(m.requests("/oauth/userinfo").last().unwrap().auth.as_deref(), Some("Bearer fixture-access-token-2"));
}

#[test]
fn a_refused_refresh_says_to_log_in_again() {
    let m = Mock::start(standard());
    let e = Env::new();
    assert!(e.run(&["login", "--issuer", &m.base]).status.success());
    let mut f = e.file();
    f[host(&m.base)]["expires_at"] = json!(1);
    f[host(&m.base)]["refresh_token"] = json!("revoked-one");
    std::fs::write(e.creds(), f.to_string()).unwrap();
    let o = e.run(&["whoami", "--issuer", &m.base]);
    assert_eq!(code_of(&o), "E_LOGIN_EXPIRED");
}

#[test]
fn a_rate_limited_poll_slows_down_and_still_gets_the_token() {
    // Cloud's limiter answers 429 without an OAuth error once a long wait has used up the token endpoint's allowance
    let mut s = standard();
    s.device_tokens = VecDeque::from([
        (400, json!({ "error": "authorization_pending" })),
        (429, json!({ "message": "Too many requests. Please try again later." })),
        (429, json!({ "message": "Too many requests. Please try again later." })),
        (200, serde_json::from_str(include_str!("fixtures/oauth/token_success.json")).unwrap()),
    ]);
    let m = Mock::start(s);
    let e = Env::new();
    let o = e.run(&["login", "--issuer", &m.base]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(out(&o)["ok"], true);
    assert_eq!(m.requests("/oauth/token").len(), 4);
    assert_eq!(e.file()[host(&m.base)]["access_token"], "fixture-access-token-1");
}

#[test]
fn denied_and_expired_codes_fail_with_their_own_code() {
    for (err, code) in [("access_denied", "E_LOGIN_DENIED"), ("expired_token", "E_LOGIN_EXPIRED")] {
        let mut s = standard();
        s.device_tokens = VecDeque::from([(400, json!({ "error": err }))]);
        let m = Mock::start(s);
        let e = Env::new();
        let o = e.run(&["login", "--issuer", &m.base]);
        assert_eq!(code_of(&o), code, "{err}");
        assert!(!e.creds().exists(), "nothing is stored on failure");
    }
}

#[test]
fn metadata_for_another_issuer_or_without_the_device_grant_is_refused() {
    let mut s = standard();
    s.metadata = Box::new(|_| fixture("metadata.json", "http://127.0.0.1:1"));
    let m = Mock::start(s);
    let o = Env::new().run(&["login", "--issuer", &m.base]);
    assert_eq!(code_of(&o), "E_LOGIN_METADATA");

    let mut s = standard();
    s.metadata = Box::new(|b| {
        let mut v: Value = serde_json::from_str(&fixture("metadata.json", b)).unwrap();
        v.as_object_mut().unwrap().remove("device_authorization_endpoint");
        v.to_string()
    });
    let m = Mock::start(s);
    let o = Env::new().run(&["login", "--issuer", &m.base]);
    assert_eq!(code_of(&o), "E_LOGIN_UNSUPPORTED");
}

#[test]
fn a_plain_http_issuer_off_this_machine_is_refused_before_any_request() {
    let o = Env::new().run(&["login", "--issuer", "http://auth.example.test"]);
    assert_eq!(code_of(&o), "E_LOGIN_INSECURE");
}

#[test]
fn nothing_local_needs_a_login() {
    // whoami without credentials is an answer, not a failure; logout with none removes nothing
    let e = Env::new();
    let w = e.run(&["whoami", "--issuer", "http://127.0.0.1:9"]);
    assert!(w.status.success());
    assert_eq!(out(&w)["logged_in"], false);
    let l = e.run(&["logout", "--issuer", "http://127.0.0.1:9"]);
    assert_eq!(out(&l)["removed"], false);
}
