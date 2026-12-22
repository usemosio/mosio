//! `mosio login` / `mosio logout` / `mosio whoami`: sign the CLI in to Mosio Cloud (or any OAuth issuer that offers
//! the device grant). Login is optional: nothing local needs it, only features that talk to the cloud.
//!
//! The flow is the OAuth 2.0 Device Authorization Grant (RFC 8628) against the issuer's authorization server metadata
//! (RFC 8414: `device_authorization_endpoint`, `token_endpoint`, and when present `userinfo_endpoint` and
//! `revocation_endpoint`). PKCE (RFC 7636, S256) is added when the metadata lists it in
//! `code_challenge_methods_supported`. The token goes to the credentials file the Hub client already reads
//! (`~/.config/mosio/credentials.json`, mode 0600), keyed by the issuer's `host[:port]`, as an object with the access
//! token, the refresh token and when the access token ends. Tokens are never printed or logged.

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Mosio Cloud's OAuth issuer, used when `--issuer` and `MOSIO_ISSUER` say nothing. Mosio Cloud mounts OAuth at
/// `/api/auth` on the app host; its REST API is at that host's origin (see `cloud_origin`). mosio.me itself is the site
/// and the registry, not the cloud.
pub const DEFAULT_ISSUER: &str = "https://app.mosio.me/api/auth";
const DEFAULT_CLIENT_ID: &str = "mosio-cli";
/// `offline_access` asks for a refresh token; `videos:read` and `videos:create` are what the cloud's REST `/v1` (the
/// cloud tools of `mosio mcp`) and the Hub's `hub-access` check, so a plain `mosio login` is enough for both.
const DEFAULT_SCOPE: &str = "openid profile email offline_access videos:read videos:create registry:publish";
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
/// An access token this close to its end is refreshed before use.
const REFRESH_MARGIN_S: u64 = 60;
const NOT_LOGGED_IN: &str = "E_NOT_LOGGED_IN: not signed in to Mosio Cloud; run `mosio login` first, or set MOSIO_API_KEY (agents/CI)";
/// What `whoami` says when nobody is signed in.
const NOT_LOGGED_IN_HINT: &str = "not signed in; run `mosio login` first, or set MOSIO_API_KEY (agents/CI)";

#[derive(clap::Args)]
pub struct LoginArgs {
    /// the OAuth issuer (default: $MOSIO_ISSUER, else Mosio Cloud)
    #[arg(long)]
    pub issuer: Option<String>,
    /// the client id registered for the CLI
    #[arg(long, default_value = DEFAULT_CLIENT_ID)]
    pub client_id: String,
    /// space-separated scopes to ask for
    #[arg(long, default_value = DEFAULT_SCOPE)]
    pub scope: String,
    /// retired with the Hub (prints a notice; goes away in the next release)
    #[arg(long, hide = true)]
    pub hub: Option<String>,
    /// OAuth resource to authorize (default: the issuer's Cloud MCP URL, as `mosio mcp install` writes it; Mosio Cloud
    /// only gives a token its REST API and MCP server accept for that resource)
    #[arg(long)]
    pub resource: Option<String>,
}

#[derive(clap::Args)]
pub struct IssuerArgs {
    /// the OAuth issuer (default: $MOSIO_ISSUER, else Mosio Cloud)
    #[arg(long)]
    pub issuer: Option<String>,
}

// ------------------------------------------------------------------------------------------------------ helpers

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn random_bytes<const N: usize>() -> Result<[u8; N]> {
    let mut b = [0u8; N];
    crate::platform::fill_random(&mut b).context("E_INTERNAL: no randomness")?;
    Ok(b)
}

/// `host[:port]` of an http(s) URL: the key of the credentials file.
pub(crate) fn host_of(url: &str) -> String {
    url.split_once("://").map_or(url, |x| x.1).split('/').next().unwrap_or("").to_string()
}

fn is_loopback(url: &str) -> bool {
    let host = host_of(url);
    let name = host.rsplit_once(':').filter(|(_, p)| p.bytes().all(|b| b.is_ascii_digit())).map_or(host.as_str(), |x| x.0);
    matches!(name, "127.0.0.1" | "localhost" | "[::1]")
}

/// https, or http to this machine (for a local authorization server); the tokens never cross a plain network.
pub(crate) fn check_url(url: &str, what: &str) -> Result<()> {
    if url.starts_with("https://") || (url.starts_with("http://") && is_loopback(url)) {
        return Ok(());
    }
    bail!("E_LOGIN_INSECURE: {what} {url} must be an https URL (http only for localhost)")
}

/// RFC 3986 percent-encoding of everything but the unreserved characters (a form value or one path segment).
pub(crate) fn percent_encode(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') { (b as char).to_string() } else { format!("%{b:02X}") }
        })
        .collect()
}

fn form_encode(pairs: &[(&str, &str)]) -> String {
    let esc = percent_encode;
    pairs.iter().map(|(k, v)| format!("{}={}", esc(k), esc(v))).collect::<Vec<_>>().join("&")
}

/// The header a Mosio Cloud credential goes in: a workspace API key ([`API_KEY_PREFIX`]) in `x-api-key`, a login token as
/// `Authorization: Bearer`.
pub(crate) fn auth_header(credential: &str) -> (&'static str, String) {
    if credential.starts_with(API_KEY_PREFIX) {
        ("x-api-key", credential.to_string())
    } else {
        ("Authorization", format!("Bearer {credential}"))
    }
}

pub(crate) struct Http {
    agent: ureq::Agent,
}

impl Http {
    pub(crate) fn new() -> Http {
        Self::with_timeout(Duration::from_secs(30))
    }

    pub(crate) fn with_timeout(timeout: Duration) -> Http {
        let cfg = mosio_telemetry::net::agent_config()
            .http_status_as_error(false)
            .timeout_recv_response(Some(timeout))
            .timeout_connect(Some(timeout.min(Duration::from_secs(15))))
            // a token request must not be replayed at another host
            .max_redirects(0)
            .user_agent(crate::remote::user_agent())
            .build();
        Http { agent: ureq::Agent::new_with_config(cfg) }
    }

    fn read(resp: ureq::http::Response<ureq::Body>) -> Result<(u16, Value)> {
        let status = resp.status().as_u16();
        let text = resp.into_body().read_to_string().map_err(|e| anyhow!("E_LOGIN_NETWORK: {e}"))?;
        Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
    }

    /// `PUT` raw bytes to a presigned URL (an upload slot the cloud handed out); no token is sent. Returns the status.
    pub(crate) fn put_bytes(&self, url: &str, bytes: &[u8]) -> Result<u16> {
        let resp = self
            .agent
            .put(url)
            .header("Content-Type", "application/octet-stream")
            .send(bytes)
            .map_err(|e| anyhow!("E_REGISTRY_UPLOAD: uploading to the storage failed: {e}"))?;
        Ok(resp.status().as_u16())
    }

    /// `PUT` a body of `len` bytes to a presigned URL, streamed as it is read (never held in memory), with exactly the
    /// headers the cloud handed out with the URL; no token is sent. Returns the status. An error never names the URL:
    /// it can write the object until it ends.
    pub(crate) fn put_stream(&self, url: &str, headers: &[(String, String)], body: &mut dyn std::io::Read, len: u64) -> Result<u16> {
        let mut r = self.agent.put(url);
        for (k, v) in headers {
            r = r.header(k.as_str(), v.as_str());
        }
        let resp = r.header("Content-Length", &len.to_string()).send(ureq::SendBody::from_reader(body)).map_err(|e| {
            let mut m = e.to_string().replace(url, "<upload URL>");
            if let Some((_, q)) = url.split_once('?').filter(|(_, q)| !q.is_empty()) {
                m = m.replace(q, "<signature>");
            }
            anyhow!("E_CLOUD_UPLOAD: sending the file to the storage failed: {m}")
        })?;
        Ok(resp.status().as_u16())
    }

    /// `GET` the bytes behind a signed download URL the cloud handed out (no token is sent), at most `max` bytes. An
    /// error never names the URL: its signature reads the object until it ends.
    pub(crate) fn get_bytes(&self, url: &str, max: u64) -> Result<(u16, Vec<u8>)> {
        let hide = |e: String| {
            let mut m = e.replace(url, "<download URL>");
            if let Some((_, q)) = url.split_once('?').filter(|(_, q)| !q.is_empty()) {
                m = m.replace(q, "<signature>");
            }
            m
        };
        let resp =
            self.agent.get(url).call().map_err(|e| anyhow!("E_CLOUD_NETWORK: downloading a file failed: {}", hide(e.to_string())))?;
        let status = resp.status().as_u16();
        let bytes = resp
            .into_body()
            .with_config()
            .limit(max)
            .read_to_vec()
            .map_err(|e| anyhow!("E_CLOUD_NETWORK: downloading a file failed: {}", hide(e.to_string())))?;
        Ok((status, bytes))
    }

    fn get(&self, url: &str, bearer: Option<&str>) -> Result<(u16, Value)> {
        let mut r = self.agent.get(url).header("Accept", "application/json");
        if let Some(t) = bearer {
            r = r.header("Authorization", &format!("Bearer {t}"));
        }
        Self::read(r.call().map_err(|e| anyhow!("E_LOGIN_NETWORK: {url}: {e}"))?)
    }

    /// A JSON request to a service with the login token (`GET`, `DELETE`, `POST`, `PATCH`); a workspace API key
    /// ([`API_KEY_PREFIX`], from [`cloud_credential`]) goes in `x-api-key` instead, as Mosio Cloud's REST API reads it.
    pub(crate) fn json(&self, method: &str, url: &str, bearer: &str, body: Option<&Value>) -> Result<(u16, Value)> {
        self.json_with(method, url, bearer, body, &[])
    }

    /// [`Http::json`] with more request headers (for example `Idempotency-Key`).
    pub(crate) fn json_with(
        &self,
        method: &str,
        url: &str,
        bearer: &str,
        body: Option<&Value>,
        extra: &[(&str, &str)],
    ) -> Result<(u16, Value)> {
        let (name, auth) = auth_header(bearer);
        let resp = match method {
            "GET" | "DELETE" => {
                let mut r = if method == "GET" { self.agent.get(url) } else { self.agent.delete(url) };
                r = r.header("Accept", "application/json").header(name, &auth);
                for (k, v) in extra {
                    r = r.header(*k, *v);
                }
                r.call()
            }
            m => {
                let mut r = if m == "PATCH" { self.agent.patch(url) } else { self.agent.post(url) };
                r = r.header("Accept", "application/json").header(name, &auth).header("Content-Type", "application/json");
                for (k, v) in extra {
                    r = r.header(*k, *v);
                }
                r.send(body.map_or_else(|| "{}".to_string(), Value::to_string).as_bytes())
            }
        };
        Self::read(resp.map_err(|e| anyhow!("E_CLOUD_NETWORK: {url}: {e}"))?)
    }

    /// `GET` a signed download URL (no token is sent) into `out`, at most `max` bytes, streamed. Returns the status and
    /// the bytes written (none unless the status is 200). An error never names the URL: its signature reads the object.
    pub(crate) fn get_to_writer(&self, url: &str, max: u64, out: &mut dyn std::io::Write) -> Result<(u16, u64)> {
        let hide = |e: String| {
            let mut m = e.replace(url, "<download URL>");
            if let Some((_, q)) = url.split_once('?').filter(|(_, q)| !q.is_empty()) {
                m = m.replace(q, "<signature>");
            }
            m
        };
        let resp =
            self.agent.get(url).call().map_err(|e| anyhow!("E_CLOUD_NETWORK: downloading a file failed: {}", hide(e.to_string())))?;
        let status = resp.status().as_u16();
        if status != 200 {
            return Ok((status, 0));
        }
        let mut body = resp.into_body();
        let mut reader = body.with_config().limit(max).reader();
        let n = std::io::copy(&mut reader, out)
            .map_err(|e| anyhow!("E_CLOUD_NETWORK: downloading a file failed (or it is over {max} bytes): {}", hide(e.to_string())))?;
        Ok((status, n))
    }

    fn post_form(&self, url: &str, pairs: &[(&str, &str)]) -> Result<(u16, Value)> {
        let body = form_encode(pairs);
        let r = self
            .agent
            .post(url)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .header("Accept", "application/json")
            .send(body.as_bytes())
            .map_err(|e| anyhow!("E_LOGIN_NETWORK: {url}: {e}"))?;
        Self::read(r)
    }
}

// ------------------------------------------------------------------------------------------------------ metadata

/// What the flow needs from RFC 8414 metadata.
#[derive(Debug, Clone)]
pub struct Metadata {
    pub issuer: String,
    pub device_endpoint: String,
    pub token_endpoint: String,
    pub userinfo_endpoint: Option<String>,
    pub revocation_endpoint: Option<String>,
    pub pkce_s256: bool,
}

/// RFC 8414 §3.1: the well-known path goes between the host and the issuer's own path.
pub fn metadata_url(issuer: &str) -> String {
    let (scheme_host, path) = match issuer.split_once("://") {
        Some((s, rest)) => match rest.split_once('/') {
            Some((h, p)) => (format!("{s}://{h}"), format!("/{p}")),
            None => (format!("{s}://{rest}"), String::new()),
        },
        None => (issuer.to_string(), String::new()),
    };
    format!("{scheme_host}/.well-known/oauth-authorization-server{path}")
}

fn str_of(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from)
}

fn fetch_metadata(http: &Http, issuer: &str) -> Result<Metadata> {
    let url = metadata_url(issuer);
    let (status, v) = http.get(&url, None)?;
    if status != 200 || !v.is_object() {
        bail!("E_LOGIN_METADATA: {url} answered HTTP {status}, not the authorization server metadata (RFC 8414)");
    }
    // RFC 8414 §3.3: the issuer in the document must be the one asked for (a document served for another issuer is refused)
    let said = str_of(&v, "issuer").unwrap_or_default();
    if said.trim_end_matches('/') != issuer.trim_end_matches('/') {
        bail!("E_LOGIN_METADATA: the metadata names issuer {said:?}, not {issuer:?}");
    }
    if let Some(g) = v.get("grant_types_supported").and_then(Value::as_array)
        && !g.iter().any(|x| x == DEVICE_GRANT)
    {
        bail!("E_LOGIN_UNSUPPORTED: {issuer} does not offer the device authorization grant");
    }
    let need = |k: &str| {
        str_of(&v, k).ok_or_else(|| {
            anyhow!("E_LOGIN_UNSUPPORTED: {issuer} has no {k} in its metadata (the device authorization grant is not offered)")
        })
    };
    let m = Metadata {
        issuer: issuer.to_string(),
        device_endpoint: need("device_authorization_endpoint")?,
        token_endpoint: need("token_endpoint")?,
        userinfo_endpoint: str_of(&v, "userinfo_endpoint"),
        revocation_endpoint: str_of(&v, "revocation_endpoint"),
        pkce_s256: v.get("code_challenge_methods_supported").and_then(Value::as_array).is_some_and(|a| a.iter().any(|x| x == "S256")),
    };
    check_url(&m.device_endpoint, "device_authorization_endpoint")?;
    check_url(&m.token_endpoint, "token_endpoint")?;
    Ok(m)
}

// ----------------------------------------------------------------------------------------------- credentials file

/// `$XDG_CONFIG_HOME/mosio/credentials.json`, else `~/.config/mosio/credentials.json`.
pub fn credentials_path() -> Option<PathBuf> {
    let cfg = match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(x) => PathBuf::from(x),
        None => crate::platform::user_home()?.join(".config"),
    };
    Some(cfg.join("mosio/credentials.json"))
}

fn load_file(file: &Path) -> Result<Map<String, Value>> {
    let Ok(meta) = std::fs::metadata(file) else { return Ok(Map::new()) };
    if crate::platform::readable_by_others(&meta) {
        bail!("E_REMOTE_AUTH: {} is readable by other users; run chmod 600 on it (it holds access tokens)", file.display());
    }
    match serde_json::from_slice(&std::fs::read(file)?) {
        Ok(Value::Object(m)) => Ok(m),
        _ => bail!("E_REMOTE_AUTH: {} is not a JSON object of host to token", file.display()),
    }
}

/// Write the whole file at once with mode 0600 (a temp file next to it, then a rename). Windows: the file lives in
/// the user's profile, whose ACL already keeps other users out.
fn save_file(file: &Path, m: &Map<String, Value>) -> Result<()> {
    use std::io::Write;
    let dir = file.parent().context("E_INTERNAL: credentials path has no directory")?;
    let mut db = std::fs::DirBuilder::new();
    db.recursive(true);
    let mut oo = std::fs::OpenOptions::new();
    oo.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        db.mode(0o700);
        oo.mode(0o600);
    }
    db.create(dir)?;
    let tmp = dir.join(format!(".credentials.{}.tmp", std::process::id()));
    let mut f = oo.open(&tmp)?;
    f.write_all(serde_json::to_string_pretty(&Value::Object(m.clone()))?.as_bytes())?;
    f.sync_all()?;
    std::fs::rename(&tmp, file).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })?;
    Ok(())
}

fn token_entry(m: &Metadata, client_id: &str, scope: &str, tok: &Value, previous_refresh: Option<&str>) -> Result<Value> {
    let access = str_of(tok, "access_token").ok_or_else(|| anyhow!("E_LOGIN_TOKEN: the token response has no access_token"))?;
    let mut e = Map::new();
    e.insert("issuer".into(), json!(m.issuer));
    e.insert("client_id".into(), json!(client_id));
    e.insert("token_endpoint".into(), json!(m.token_endpoint));
    if let Some(u) = &m.userinfo_endpoint {
        e.insert("userinfo_endpoint".into(), json!(u));
    }
    if let Some(u) = &m.revocation_endpoint {
        e.insert("revocation_endpoint".into(), json!(u));
    }
    e.insert("access_token".into(), json!(access));
    // a refresh response may leave the refresh token out: keep the one we have
    if let Some(r) = str_of(tok, "refresh_token").or_else(|| previous_refresh.map(String::from)) {
        e.insert("refresh_token".into(), json!(r));
    }
    if let Some(s) = tok.get("expires_in").and_then(Value::as_u64) {
        e.insert("expires_at".into(), json!(now() + s));
    }
    e.insert("scope".into(), json!(str_of(tok, "scope").unwrap_or_else(|| scope.to_string())));
    Ok(Value::Object(e))
}

/// The entry for `host` as an object (a plain-string entry, an older or hand-made token, has no refresh data).
fn entry_of(m: &Map<String, Value>, host: &str) -> Option<Value> {
    match m.get(host)? {
        Value::Object(o) => Some(Value::Object(o.clone())),
        _ => None,
    }
}

// ------------------------------------------------------------------------------------------------------ login

/// The base of Mosio Cloud's REST routes (`/v1/...`, `/api/registry/...`) for an issuer: Mosio Cloud mounts OAuth at
/// `/api/auth` and the rest at the origin, so that suffix is dropped; any other issuer is the base as it is.
pub(crate) fn cloud_origin(issuer: &str) -> &str {
    issuer.strip_suffix("/api/auth").unwrap_or(issuer)
}

pub(crate) fn pick_issuer(arg: Option<&str>) -> Result<String> {
    let env = std::env::var("MOSIO_ISSUER").ok();
    let i = arg.or(env.as_deref()).filter(|s| !s.trim().is_empty()).unwrap_or(DEFAULT_ISSUER).trim().trim_end_matches('/').to_string();
    check_url(&i, "the issuer")?;
    Ok(i)
}

/// What to show the person who signs in.
struct Prompt<'a> {
    user_code: &'a str,
    uri: &'a str,
    uri_complete: Option<&'a str>,
}

/// Polling pace. `MOSIO_LOGIN_FAST=1` reads the server's seconds as milliseconds (tests against a local server only).
fn unit() -> Duration {
    if std::env::var_os("MOSIO_LOGIN_FAST").is_some() { Duration::from_millis(1) } else { Duration::from_secs(1) }
}

pub fn login(a: &LoginArgs) -> Result<Value> {
    let hub = a.hub.as_deref().map(crate::hub_cloud::trusted_origin).transpose()?;
    let issuer = pick_issuer(a.issuer.as_deref())?;
    let http = Http::new();
    let meta = fetch_metadata(&http, &issuer)?;

    let verifier = URL_SAFE_NO_PAD.encode(random_bytes::<32>()?);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    // without a resource Mosio Cloud answers with an opaque token that REST, MCP and the Hub all refuse
    let resource = a.resource.clone().unwrap_or_else(|| crate::mcp::cloud_mcp_url(&issuer));
    check_url(&resource, "the resource")?;
    let mut form = vec![("client_id", a.client_id.as_str()), ("scope", a.scope.as_str()), ("resource", resource.as_str())];
    if meta.pkce_s256 {
        form.push(("code_challenge", challenge.as_str()));
        form.push(("code_challenge_method", "S256"));
    }
    let (status, d) = http.post_form(&meta.device_endpoint, &form)?;
    if status != 200 {
        bail!("E_LOGIN_DEVICE: the device authorization request was refused (HTTP {status}{})", err_text(&d));
    }
    let (Some(device_code), Some(user_code), Some(uri)) =
        (str_of(&d, "device_code"), str_of(&d, "user_code"), str_of(&d, "verification_uri"))
    else {
        bail!("E_LOGIN_DEVICE: the device authorization response lacks device_code, user_code or verification_uri");
    };
    let expires_in = d.get("expires_in").and_then(Value::as_u64).unwrap_or(600);
    let mut interval = d.get("interval").and_then(Value::as_u64).unwrap_or(5).max(1);
    let complete = str_of(&d, "verification_uri_complete");
    announce(&Prompt { user_code: &user_code, uri: &uri, uri_complete: complete.as_deref() });

    let deadline = std::time::Instant::now() + unit() * u32::try_from(expires_in).unwrap_or(u32::MAX);
    loop {
        std::thread::sleep(unit() * u32::try_from(interval).unwrap_or(5));
        if std::time::Instant::now() >= deadline {
            bail!("E_LOGIN_EXPIRED: the code expired before it was approved; run `mosio login` again");
        }
        let mut form = vec![("grant_type", DEVICE_GRANT), ("device_code", device_code.as_str()), ("client_id", a.client_id.as_str())];
        if meta.pkce_s256 {
            form.push(("code_verifier", verifier.as_str()));
        }
        let (status, t) = http.post_form(&meta.token_endpoint, &form)?;
        if status == 200 {
            let mut entry = token_entry(&meta, &a.client_id, &a.scope, &t, None)?;
            if let Some(hub) = &hub {
                entry["hub_origin"] = json!(hub);
            }
            let file = credentials_path().context("E_LOGIN_STORE: no HOME or XDG_CONFIG_HOME to keep the credentials in")?;
            let mut all = load_file(&file)?;
            all.insert(host_of(&issuer), entry.clone());
            save_file(&file, &all)?;
            let account = account_of(&http, &entry);
            let mut result = summary(&entry, account);
            if let Some(hub) = &hub {
                result["hub"] = json!(hub);
            }
            return Ok(result);
        }
        match str_of(&t, "error").as_deref() {
            Some("authorization_pending") => {}
            Some("slow_down") => interval += 5,
            // a rate limit in front of the token endpoint is a request to poll slower, not a refusal: the person may
            // already have approved, and a later poll (once the limit's window has passed) still gets the token
            _ if status == 429 => interval = (interval + 5).min(60),
            Some("access_denied") => bail!("E_LOGIN_DENIED: the sign-in was denied on the approval page"),
            Some("expired_token") => bail!("E_LOGIN_EXPIRED: the code expired before it was approved; run `mosio login` again"),
            _ => bail!("E_LOGIN_TOKEN: the token request failed (HTTP {status}{})", err_text(&t)),
        }
    }
}

fn err_text(v: &Value) -> String {
    match (str_of(v, "error"), str_of(v, "error_description")) {
        (Some(e), Some(d)) => format!(", {e}: {d}"),
        (Some(e), None) => format!(", {e}"),
        _ => String::new(),
    }
}

/// The instructions go to stderr: stdout carries only the final JSON.
fn announce(p: &Prompt) {
    eprintln!("Open {} in any browser and enter the code: {}", p.uri, p.user_code);
    if let Some(c) = p.uri_complete {
        eprintln!("Or open this link directly: {c}");
    }
    eprintln!("Waiting for you to approve (Ctrl-C to cancel)...");
}

fn summary(entry: &Value, account: Value) -> Value {
    json!({ "ok": true, "logged_in": true, "issuer": entry["issuer"], "account": account,
        "scope": entry["scope"], "expires_at": entry.get("expires_at"), "refreshable": entry.get("refresh_token").is_some() })
}

// ---------------------------------------------------------------------------------------------- refresh, account

fn is_stale(entry: &Value) -> bool {
    entry.get("expires_at").and_then(Value::as_u64).is_some_and(|t| t <= now() + REFRESH_MARGIN_S)
}

/// Exchange the refresh token for a new access token and store it. The refresh token may rotate.
fn refresh(http: &Http, file: &Path, host: &str, entry: &Value) -> Result<Value> {
    let (Some(rt), Some(ep), Some(cid)) = (str_of(entry, "refresh_token"), str_of(entry, "token_endpoint"), str_of(entry, "client_id"))
    else {
        bail!("E_LOGIN_EXPIRED: the sign-in expired and cannot be renewed; run `mosio login` again");
    };
    check_url(&ep, "token_endpoint")?;
    let (status, t) =
        http.post_form(&ep, &[("grant_type", "refresh_token"), ("refresh_token", rt.as_str()), ("client_id", cid.as_str())])?;
    if status != 200 {
        bail!("E_LOGIN_EXPIRED: the sign-in expired and cannot be renewed (HTTP {status}{}); run `mosio login` again", err_text(&t));
    }
    let m = Metadata {
        issuer: str_of(entry, "issuer").unwrap_or_default(),
        device_endpoint: String::new(),
        token_endpoint: ep,
        userinfo_endpoint: str_of(entry, "userinfo_endpoint"),
        revocation_endpoint: str_of(entry, "revocation_endpoint"),
        pkce_s256: false,
    };
    let mut fresh = token_entry(&m, &cid, &str_of(entry, "scope").unwrap_or_default(), &t, Some(&rt))?;
    if let Some(hub) = entry.get("hub_origin") {
        fresh["hub_origin"] = hub.clone();
    }
    let mut all = load_file(file)?;
    all.insert(host.to_string(), fresh.clone());
    save_file(file, &all)?;
    Ok(fresh)
}

/// The access token to send to `base` (an issuer or a service on the same host), refreshed first when it is about to
/// end. `None` when the credentials file has no object entry for the host (the caller then uses its own lookup).
pub fn access_token_for(file: &Path, base: &str) -> Result<Option<String>> {
    let host = host_of(base);
    let all = load_file(file)?;
    let Some(entry) = entry_of(&all, &host) else { return Ok(None) };
    let entry = if is_stale(&entry) { refresh(&Http::new(), file, &host, &entry)? } else { entry };
    Ok(str_of(&entry, "access_token"))
}

/// Who the token belongs to: the userinfo endpoint (OIDC) when the issuer has one, else the unverified claims of a JWT
/// access token (display only), else nothing.
fn account_of(http: &Http, entry: &Value) -> Value {
    let token = str_of(entry, "access_token").unwrap_or_default();
    if let Some(u) = str_of(entry, "userinfo_endpoint")
        && check_url(&u, "userinfo_endpoint").is_ok()
        && let Ok((200, v)) = http.get(&u, Some(&token))
        && v.is_object()
    {
        return pick(&v);
    }
    token
        .split('.')
        .nth(1)
        .and_then(|p| URL_SAFE_NO_PAD.decode(p.trim_end_matches('=')).or_else(|_| STANDARD.decode(p)).ok())
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .map_or(Value::Null, |v| pick(&v))
}

fn pick(v: &Value) -> Value {
    let mut o = Map::new();
    for k in ["sub", "email", "name", "preferred_username"] {
        if let Some(s) = v.get(k).and_then(Value::as_str) {
            o.insert(k.into(), json!(s));
        }
    }
    Value::Object(o)
}

pub fn whoami(a: &IssuerArgs) -> Result<Value> {
    let issuer = pick_issuer(a.issuer.as_deref())?;
    let file = credentials_path().context("E_LOGIN_STORE: no HOME or XDG_CONFIG_HOME")?;
    let host = host_of(&issuer);
    let all = load_file(&file)?;
    let Some(entry) = entry_of(&all, &host) else {
        return Ok(json!({ "ok": true, "logged_in": false, "issuer": issuer, "hint": NOT_LOGGED_IN_HINT }));
    };
    let http = Http::new();
    let entry = if is_stale(&entry) { refresh(&http, &file, &host, &entry)? } else { entry };
    Ok(summary(&entry, account_of(&http, &entry)))
}

pub fn logout(a: &IssuerArgs) -> Result<Value> {
    let issuer = pick_issuer(a.issuer.as_deref())?;
    let file = credentials_path().context("E_LOGIN_STORE: no HOME or XDG_CONFIG_HOME")?;
    let host = host_of(&issuer);
    let mut all = load_file(&file)?;
    let Some(old) = all.remove(&host) else {
        return Ok(json!({ "ok": true, "logged_in": false, "removed": false, "issuer": issuer }));
    };
    save_file(&file, &all)?;
    // best effort (RFC 7009): the local credentials are gone either way
    let mut revoked = false;
    if let (Some(ep), Some(cid)) = (str_of(&old, "revocation_endpoint"), str_of(&old, "client_id"))
        && check_url(&ep, "revocation_endpoint").is_ok()
    {
        let http = Http::new();
        for (kind, key) in [("refresh_token", "refresh_token"), ("access_token", "access_token")] {
            if let Some(t) = str_of(&old, key)
                && let Ok((200, _)) = http.post_form(&ep, &[("token", t.as_str()), ("token_type_hint", kind), ("client_id", cid.as_str())])
            {
                revoked = true;
            }
        }
    }
    Ok(json!({ "ok": true, "logged_in": false, "removed": true, "revoked": revoked, "issuer": issuer }))
}

/// Whether the credentials file holds a login (not a hand-made token) for the issuer. Offline: nothing is refreshed.
pub fn has_login(issuer: Option<&str>) -> bool {
    let (Ok(issuer), Some(file)) = (pick_issuer(issuer), credentials_path()) else { return false };
    load_file(&file).ok().and_then(|m| entry_of(&m, &host_of(&issuer))).is_some_and(|e| str_of(&e, "access_token").is_some())
}

/// For a cloud feature: the access token, or the instruction to log in.
pub fn require_token(issuer: Option<&str>) -> Result<String> {
    let issuer = pick_issuer(issuer)?;
    let file = credentials_path().context(NOT_LOGGED_IN)?;
    access_token_for(&file, &issuer)?.ok_or_else(|| anyhow!(NOT_LOGGED_IN))
}

/// How a Mosio Cloud workspace API key starts (the cloud's default key prefix).
pub(crate) const API_KEY_PREFIX: &str = "ms_";

/// The credential for Mosio Cloud's REST API: a workspace API key in `MOSIO_API_KEY` (for agents and CI that cannot
/// finish the browser step of `mosio login`), else the login token. Never printed.
pub fn cloud_credential(issuer: Option<&str>) -> Result<String> {
    match std::env::var("MOSIO_API_KEY").ok().map(|k| k.trim().to_string()).filter(|k| !k.is_empty()) {
        Some(k) if k.starts_with(API_KEY_PREFIX) => Ok(k),
        Some(_) => bail!("E_NOT_LOGGED_IN: MOSIO_API_KEY is not a Mosio Cloud API key (it starts with {API_KEY_PREFIX})"),
        None => require_token(issuer),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_api_key_goes_in_x_api_key_and_a_login_token_is_a_bearer() {
        assert_eq!(auth_header("ms_abc"), ("x-api-key", "ms_abc".to_string()));
        assert_eq!(auth_header("eyJhbGciOi"), ("Authorization", "Bearer eyJhbGciOi".to_string()));
    }

    #[test]
    fn metadata_url_follows_rfc_8414() {
        assert_eq!(metadata_url("https://a.example"), "https://a.example/.well-known/oauth-authorization-server");
        assert_eq!(metadata_url("https://a.example/tenant/1"), "https://a.example/.well-known/oauth-authorization-server/tenant/1");
    }

    #[test]
    fn only_https_or_loopback_urls_are_accepted() {
        assert!(check_url("https://a.example/x", "t").is_ok());
        assert!(check_url("http://127.0.0.1:8080/x", "t").is_ok());
        assert!(check_url("http://localhost/x", "t").is_ok());
        assert!(check_url("http://a.example/x", "t").unwrap_err().to_string().starts_with("E_LOGIN_INSECURE"));
        assert!(check_url("http://127.0.0.1.evil.example/x", "t").is_err());
    }

    #[test]
    fn forms_are_percent_encoded() {
        assert_eq!(form_encode(&[("a", "x y&z"), ("b", "~-._")]), "a=x%20y%26z&b=~-._");
    }

    #[test]
    fn staleness_uses_the_margin() {
        assert!(is_stale(&json!({ "expires_at": now() + 10 })));
        assert!(!is_stale(&json!({ "expires_at": now() + 3600 })));
        assert!(!is_stale(&json!({})), "no expiry given: use it until the server says otherwise");
    }

    #[test]
    fn the_account_is_read_from_jwt_claims_without_a_userinfo_endpoint() {
        let payload = URL_SAFE_NO_PAD.encode(br#"{"sub":"u1","email":"a@b.example","extra":"x"}"#);
        let entry = json!({ "access_token": format!("h.{payload}.s") });
        let v = account_of(&Http::new(), &entry);
        assert_eq!(v, json!({ "sub": "u1", "email": "a@b.example" }));
        assert_eq!(account_of(&Http::new(), &json!({ "access_token": "opaque" })), Value::Null);
    }
}
