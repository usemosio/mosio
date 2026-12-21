//! The project's named remotes, remote URLs and the tokens for HTTP remotes.

use super::*;

// ----------------------------------------------------------------------------------------------- remote config

pub const REMOTES_FILE: &str = ".mosio/remotes.json";
pub(super) const REMOTES_SCHEMA: &str = "mosio.remotes/1";

/// `name -> url` of the remotes a project knows.
pub fn remotes(project: &Path) -> Result<BTreeMap<String, String>> {
    let Some(b) = revision::read_small(project, REMOTES_FILE, 1 << 20) else { return Ok(BTreeMap::new()) };
    let v: Value = serde_json::from_slice(&b).context("E_REMOTE_CONFIG: .mosio/remotes.json is not JSON")?;
    let mut out = BTreeMap::new();
    for (n, r) in v["remotes"].as_object().into_iter().flatten() {
        let url = r["url"].as_str().context("E_REMOTE_CONFIG: .mosio/remotes.json has a remote without a url")?;
        out.insert(n.clone(), url.to_string());
    }
    Ok(out)
}

pub(super) fn save_remotes(project: &Path, map: &BTreeMap<String, String>) -> Result<()> {
    let r: serde_json::Map<String, Value> = map.iter().map(|(n, u)| (n.clone(), json!({ "url": u }))).collect();
    let doc = json!({ "schema": REMOTES_SCHEMA, "remotes": r });
    revision::atomic_write(project, &project.join(REMOTES_FILE), &serde_json::to_vec_pretty(&doc)?)
}

pub fn check_remote_name(name: &str) -> Result<()> {
    if refs::check_ref_name(name).is_err() {
        return Err(sync_err(
            "E_REMOTE_NAME",
            format!("{name:?} is not a valid remote name (lower-case letters, digits, '.', '_' and '-'; at most 64 characters)"),
        ));
    }
    Ok(())
}

pub fn remote_add(project: &Path, name: &str, url: &str) -> Result<Value> {
    check_remote_name(name)?;
    parse_url(url)?;
    let mut map = remotes(project)?;
    if map.contains_key(name) {
        return Err(sync_err("E_REMOTE_EXISTS", format!("there is already a remote named {name:?} (mosio remote rm first)")));
    }
    // a relative path is stored as an absolute one: the project may be used from another directory
    let stored = match parse_url(url)? {
        Target::File(p) => {
            let abs = if p.is_absolute() { p } else { std::env::current_dir()?.join(p) };
            abs.to_string_lossy().into_owned()
        }
        Target::Http(u) => {
            remember_token_host(&u);
            u
        }
    };
    map.insert(name.to_string(), stored.clone());
    save_remotes(project, &map)?;
    Ok(json!({ "ok": true, "remote": name, "url": stored }))
}

pub fn remote_rm(project: &Path, name: &str) -> Result<Value> {
    let mut map = remotes(project)?;
    if map.remove(name).is_none() {
        return Err(unknown(name));
    }
    save_remotes(project, &map)?;
    // its remote-tracking refs go with it
    let _ = std::fs::remove_dir_all(project.join(".mosio/refs/remotes").join(name));
    Ok(json!({ "ok": true, "removed": name }))
}

pub fn remote_list(project: &Path) -> Result<Value> {
    let map = remotes(project)?;
    let rows: Vec<Value> = map.iter().map(|(n, u)| json!({ "name": n, "url": u })).collect();
    Ok(json!({ "ok": true, "remotes": rows }))
}

pub fn unknown(name: &str) -> anyhow::Error {
    sync_err("E_REMOTE_UNKNOWN", format!("there is no remote named {name:?} (mosio remote list; mosio remote add PROJECT NAME URL)"))
}

/// The URL of remote `name` of `project`; `None` picks `origin`, or the only remote there is.
pub fn resolve(project: &Path, name: Option<&str>) -> Result<(String, String)> {
    let map = remotes(project)?;
    match name {
        Some(n) => map.get(n).map(|u| (n.to_string(), u.clone())).ok_or_else(|| unknown(n)),
        None => {
            if let Some(u) = map.get("origin") {
                return Ok(("origin".into(), u.clone()));
            }
            let mut it = map.iter();
            match (it.next(), it.next()) {
                (Some((n, u)), None) => Ok((n.clone(), u.clone())),
                (None, _) => Err(sync_err("E_REMOTE_UNKNOWN", "this project has no remote (mosio remote add PROJECT NAME URL)")),
                _ => Err(sync_err("E_REMOTE_UNKNOWN", "this project has several remotes and none is called origin; name one")),
            }
        }
    }
}

/// Where a remote URL points.
#[derive(Debug, PartialEq)]
pub enum Target {
    File(PathBuf),
    Http(String),
}

pub fn parse_url(url: &str) -> Result<Target> {
    let bad = |why: &str| sync_err("E_REMOTE_URL", format!("{url:?}: {why}"));
    if url.is_empty() {
        return Err(bad("empty"));
    }
    if let Some(rest) = url.strip_prefix("file://") {
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        if !rest.starts_with('/') {
            return Err(bad("a file:// URL needs an absolute path (file:///srv/store)"));
        }
        return Ok(Target::File(PathBuf::from(rest)));
    }
    if url.starts_with("http://") || url.starts_with("https://") {
        let after = url.split_once("://").map_or("", |x| x.1);
        let authority = after.split('/').next().unwrap_or("");
        if authority.is_empty() || authority.contains('@') {
            return Err(bad("no host, or a user name or password in the URL (use MOSIO_REMOTE_TOKEN for the token)"));
        }
        if url.contains(['?', '#']) || url.bytes().any(|b| b <= b' ') {
            return Err(bad("no query, fragment or spaces"));
        }
        return Ok(Target::Http(url.trim_end_matches('/').to_string()));
    }
    if url.contains("://") {
        return Err(bad("only paths, file://, http:// and https:// remotes are supported"));
    }
    Ok(Target::File(PathBuf::from(url)))
}

/// Open a remote. `create` lets a push make a missing store directory.
pub fn open(url: &str, create: bool) -> Result<Box<dyn Remote>> {
    Ok(match parse_url(url)? {
        Target::File(p) => Box::new(FileRemote::open(&p, create)?.with_limits(Limits::from_env()?)),
        Target::Http(u) => Box::new(HttpRemote::new(&u)?),
    })
}

/// Open the remote a project names in `.mosio/remotes.json`: as [`open`], except that `MOSIO_REMOTE_TOKEN` goes to an
/// http(s) remote only when the user chose its host ([`token_for_project_remote`]).
pub fn open_project(url: &str, create: bool) -> Result<Box<dyn Remote>> {
    Ok(match parse_url(url)? {
        Target::Http(u) => {
            let (token, held_back) = token_for_project_remote(&u)?;
            Box::new(HttpRemote::with_token(&u, token)?.token_held_back(held_back))
        }
        Target::File(_) => open(url, create)?,
    })
}

// ------------------------------------------------------------------------------------------------- credentials

/// The bearer token for `base` (an http(s) URL): `MOSIO_REMOTE_TOKEN`, else the credentials file of the user's config
/// directory (`$XDG_CONFIG_HOME/mosio/credentials.json`, else `~/.config/mosio/credentials.json`, a JSON object of
/// `host[:port]` to a token or, after `mosio login`, to an object holding the token, which must not be readable by anyone else). Never printed or logged.
pub fn token_for(base: &str) -> Result<Option<String>> {
    match env_token() {
        Some(t) => Ok(Some(t)),
        None => token_from_config(base),
    }
}

fn env_token() -> Option<String> {
    std::env::var("MOSIO_REMOTE_TOKEN").ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

/// The user's config directory: `$XDG_CONFIG_HOME`, else `~/.config`.
fn config_dir() -> Option<PathBuf> {
    match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(x) => Some(PathBuf::from(x)),
        None => crate::platform::user_home().map(|h| h.join(".config")),
    }
}

/// The token for `base` from the user's credentials file (one entry per host, so written for that host).
fn token_from_config(base: &str) -> Result<Option<String>> {
    match config_dir() {
        Some(cfg) => token_from_file(&cfg.join("mosio/credentials.json"), base),
        None => Ok(None),
    }
}

// ------------------------------------------------------------------------------- where MOSIO_REMOTE_TOKEN may go

/// Hosts (`host[:port]`, comma-separated) the user names for `MOSIO_REMOTE_TOKEN`, for scripts and CI.
pub const TOKEN_HOSTS_ENV: &str = "MOSIO_REMOTE_TOKEN_HOST";
/// The hosts the user chose for `MOSIO_REMOTE_TOKEN`, below the config directory: `{"hosts": ["nas.lan:7878"]}`.
const TOKEN_HOSTS_FILE: &str = "mosio/remote-token-hosts.json";

/// `host[:port]` of an http(s) URL, lower-case.
pub(crate) fn host_of(base: &str) -> String {
    base.split_once("://").map_or(base, |x| x.1).split('/').next().unwrap_or("").to_ascii_lowercase()
}

/// `localhost` or a loopback address, with or without a port.
pub(crate) fn is_loopback_host(host: &str) -> bool {
    let name = match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or(""),
        None => host.rsplit_once(':').map_or(host, |x| x.0),
    };
    name == "localhost" || name.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Whether `MOSIO_REMOTE_TOKEN` may go to `host` without asking: a loopback host, a host in `list` (the value of
/// [`TOKEN_HOSTS_ENV`]), or one recorded in `file` (hosts the user typed in `remote add` or `clone`, or said yes to).
pub(crate) fn token_may_go(host: &str, list: Option<&str>, file: Option<&Path>) -> bool {
    if host.is_empty() {
        return false;
    }
    if is_loopback_host(host) || list.is_some_and(|l| l.split(',').any(|h| h.trim().eq_ignore_ascii_case(host))) {
        return true;
    }
    file.is_some_and(|f| chosen_hosts(f).iter().any(|h| h.eq_ignore_ascii_case(host)))
}

fn chosen_hosts(file: &Path) -> Vec<String> {
    let Ok(b) = std::fs::read(file) else { return Vec::new() };
    let v: Value = serde_json::from_slice(&b).unwrap_or(Value::Null);
    v["hosts"].as_array().into_iter().flatten().filter_map(|h| h.as_str().map(str::to_ascii_lowercase)).collect()
}

/// Add `host` to the hosts file `file` (created with its folder when missing).
pub(crate) fn add_chosen_host(file: &Path, host: &str) -> Result<()> {
    let mut hosts = chosen_hosts(file);
    let host = host.to_ascii_lowercase();
    if host.is_empty() || hosts.contains(&host) {
        return Ok(());
    }
    hosts.push(host);
    hosts.sort();
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&json!({ "hosts": hosts }))?)?;
    std::fs::rename(&tmp, file)?;
    Ok(())
}

/// Record that the user chose the http(s) remote `base` (they typed it: `remote add`, `clone`), so `MOSIO_REMOTE_TOKEN`
/// may go to its host later. Tests never write the user's config.
pub fn remember_token_host(base: &str) {
    let host = host_of(base);
    if cfg!(test) || host.is_empty() || is_loopback_host(&host) {
        return;
    }
    if let Some(dir) = config_dir() {
        let _ = add_chosen_host(&dir.join(TOKEN_HOSTS_FILE), &host);
    }
}

/// The token for the http(s) remote `base` of a project, and whether `MOSIO_REMOTE_TOKEN` was held back.
///
/// The URL comes from `.mosio/remotes.json`, which travels with the project, while `MOSIO_REMOTE_TOKEN` is one secret
/// for whatever remote the user works with. So it goes only to a host the user chose ([`token_may_go`]); for another
/// host mosio asks on a terminal (a yes is remembered), and otherwise sends the credentials file's entry for that host,
/// if there is one, and never the environment token.
pub fn token_for_project_remote(base: &str) -> Result<(Option<String>, bool)> {
    let Some(t) = env_token() else { return Ok((token_from_config(base)?, false)) };
    let host = host_of(base);
    let file = config_dir().map(|d| d.join(TOKEN_HOSTS_FILE));
    if token_may_go(&host, std::env::var(TOKEN_HOSTS_ENV).ok().as_deref(), file.as_deref()) || ask_to_send(&host, file.as_deref()) {
        return Ok((Some(t), false));
    }
    Ok((token_from_config(base)?, true))
}

/// Ask on the terminal whether `MOSIO_REMOTE_TOKEN` may go to `host`; never without a terminal.
fn ask_to_send(host: &str, file: Option<&Path>) -> bool {
    use std::io::IsTerminal;
    if cfg!(test) || host.is_empty() || !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return false;
    }
    eprint!("mosio: this project's remote is {host} (named in .mosio/remotes.json). Send MOSIO_REMOTE_TOKEN to it? [y/N] ");
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line).is_err() {
        return false;
    }
    let yes = matches!(line.trim(), "y" | "Y" | "yes" | "Yes" | "YES");
    if yes && let Some(f) = file {
        let _ = add_chosen_host(f, host);
    }
    yes
}

/// The token for `base` from a credentials file; `None` when there is no file or no entry for the host.
pub fn token_from_file(file: &Path, base: &str) -> Result<Option<String>> {
    let Ok(meta) = std::fs::metadata(file) else { return Ok(None) };
    if crate::platform::readable_by_others(&meta) {
        return Err(sync_err(
            "E_REMOTE_AUTH",
            format!("{} is readable by other users; run chmod 600 on it (it holds access tokens)", file.display()),
        ));
    }
    let v: Value = serde_json::from_slice(&std::fs::read(file)?)
        .map_err(|_| sync_err("E_REMOTE_AUTH", format!("{} is not a JSON object of host to token", file.display())))?;
    let host = base.split_once("://").map_or(base, |x| x.1).split('/').next().unwrap_or("");
    match v.get(host) {
        Some(Value::String(t)) => Ok(Some(t.clone())),
        // written by `mosio login`: an access token that is refreshed when it is about to end
        Some(Value::Object(_)) => crate::login::access_token_for(file, base),
        _ => {
            let Some(origin) = crate::hub_cloud::origin(base) else { return Ok(None) };
            let issuer = v
                .as_object()
                .into_iter()
                .flat_map(|entries| entries.values())
                .find(|entry| entry.get("hub_origin").and_then(Value::as_str) == Some(origin.as_str()))
                .and_then(|entry| entry.get("issuer").and_then(Value::as_str));
            match issuer {
                Some(issuer) => crate::login::access_token_for(file, issuer),
                None => Ok(None),
            }
        }
    }
}
