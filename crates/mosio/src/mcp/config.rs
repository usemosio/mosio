use super::*;

// --------------------------------------------------------------------------------------------- writers

pub(super) fn entry_json(spec: &ServerSpec) -> Value {
    let mut m = Map::new();
    m.insert("type".into(), json!("stdio"));
    m.insert("command".into(), json!(spec.command));
    m.insert("args".into(), json!(spec.args));
    if !spec.env.is_empty() {
        m.insert("env".into(), json!(spec.env));
    }
    Value::Object(m)
}

pub(super) fn parse_json_config(existing: Option<&str>, what: &str) -> Result<Map<String, Value>> {
    match existing.map(str::trim) {
        None | Some("") => Ok(Map::new()),
        Some(t) => match serde_json::from_str::<Value>(t) {
            Ok(Value::Object(m)) => Ok(m),
            Ok(_) => bail!("E_MCP_CONFIG: {what} is not a JSON object; fix or move it, then retry"),
            Err(e) => bail!("E_MCP_CONFIG: {what} is not valid JSON ({e}); fix or move it, then retry"),
        },
    }
}

pub(super) fn render_json(m: Map<String, Value>) -> String {
    format!("{}\n", serde_json::to_string_pretty(&Value::Object(m)).unwrap_or_default())
}

/// Claude Code (`.mcp.json`, `~/.claude.json`) and Cursor (`mcp.json`): add or update `mcpServers.mosio`.
/// Everything else in the file is kept (object keys may be re-ordered; the original is backed up).
pub fn json_install(existing: Option<&str>, spec: &ServerSpec, what: &str) -> Result<(String, Change)> {
    json_set(existing, SERVER, entry_json(spec), what)
}

/// Antigravity (`mcp_config.json`): the documented keys only (command, args, env, timeoutSeconds; no `type`). Its default
/// is 180 s per tool call; a render or an inspect of a long video can take longer.
pub fn antigravity_install(existing: Option<&str>, spec: &ServerSpec, what: &str) -> Result<(String, Change)> {
    let mut e = entry_json(spec);
    if let Value::Object(m) = &mut e {
        m.remove("type");
        m.insert("timeoutSeconds".into(), json!(900));
    }
    json_set(existing, SERVER, e, what)
}

/// The `mosio-cloud` entry: a remote (streamable HTTP) server the client signs in to with OAuth itself.
pub fn cloud_entry_json(client: Client, url: &str) -> Value {
    match client {
        Client::Cursor => json!({ "url": url }),
        // https://antigravity.google/docs/mcp/: a remote server's endpoint is `serverUrl`
        Client::Antigravity => json!({ "serverUrl": url }),
        _ => json!({ "type": "http", "url": url }),
    }
}

/// Add or update `mcpServers.<name>` with `want`.
pub fn json_set(existing: Option<&str>, name: &str, want: Value, what: &str) -> Result<(String, Change)> {
    let mut root = parse_json_config(existing, what)?;
    let servers = root.entry("mcpServers").or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(servers) = servers else { bail!("E_MCP_CONFIG: `mcpServers` in {what} is not an object") };
    let change = match servers.get(name) {
        Some(cur) if *cur == want => Change::Unchanged,
        Some(_) => Change::Updated,
        None if existing.is_none_or(|e| e.trim().is_empty()) => Change::Created,
        None => Change::Added,
    };
    if change == Change::Unchanged {
        return Ok((existing.unwrap_or_default().to_string(), change));
    }
    servers.insert(name.into(), want);
    Ok((render_json(root), change))
}

/// Remove `mcpServers.mosio`. The result is `None` when nothing is left in the file (it can be deleted).
pub fn json_uninstall(existing: &str, what: &str) -> Result<(Option<String>, Change)> {
    json_remove(existing, SERVER, what)
}

/// Remove `mcpServers.<name>`; `None` when nothing is left in the file.
pub fn json_remove(existing: &str, name: &str, what: &str) -> Result<(Option<String>, Change)> {
    let mut root = parse_json_config(Some(existing), what)?;
    let Some(Value::Object(servers)) = root.get_mut("mcpServers") else { return Ok((Some(existing.to_string()), Change::Absent)) };
    if servers.remove(name).is_none() {
        return Ok((Some(existing.to_string()), Change::Absent));
    }
    if servers.is_empty() {
        root.remove("mcpServers");
    }
    Ok(((!root.is_empty()).then(|| render_json(root)), Change::Removed))
}

pub(super) fn toml_table(spec: &ServerSpec) -> toml_edit::Table {
    let mut t = toml_edit::Table::new();
    t["command"] = toml_edit::value(spec.command.as_str());
    let mut args = toml_edit::Array::new();
    for a in &spec.args {
        args.push(a.as_str());
    }
    t["args"] = toml_edit::value(args);
    // a render can run for minutes; Codex's default tool timeout is 60 s
    t["startup_timeout_sec"] = toml_edit::value(30);
    t["tool_timeout_sec"] = toml_edit::value(900);
    if !spec.env.is_empty() {
        let mut e = toml_edit::Table::new();
        for (k, v) in &spec.env {
            e[k.as_str()] = toml_edit::value(v.as_str());
        }
        t["env"] = toml_edit::Item::Table(e);
    }
    t
}

pub(super) fn parse_toml(existing: Option<&str>, what: &str) -> Result<toml_edit::DocumentMut> {
    existing
        .unwrap_or_default()
        .parse::<toml_edit::DocumentMut>()
        .map_err(|e| anyhow::anyhow!("E_MCP_CONFIG: {what} is not valid TOML ({e}); fix or move it, then retry"))
}

/// Codex (`config.toml`): add or update `[mcp_servers.mosio]`; comments, order and other tables are kept.
pub fn toml_install(existing: Option<&str>, spec: &ServerSpec, what: &str) -> Result<(String, Change)> {
    let mut doc = parse_toml(existing, what)?;
    if doc.get("mcp_servers").is_some_and(|i| !i.is_table() && !i.is_inline_table()) {
        bail!("E_MCP_CONFIG: `mcp_servers` in {what} is not a table");
    }
    let servers = doc.entry("mcp_servers").or_insert_with(|| {
        let mut t = toml_edit::Table::new();
        t.set_implicit(true);
        toml_edit::Item::Table(t)
    });
    let Some(servers) = servers.as_table_like_mut() else { bail!("E_MCP_CONFIG: `mcp_servers` in {what} is not a table") };
    let want = toml_table(spec);
    let change = match servers.get(SERVER) {
        Some(cur) => {
            let strs = |i: Option<&toml_edit::Item>| {
                i.and_then(toml_edit::Item::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect::<Vec<_>>())
            };
            let same = cur.as_table_like().is_some_and(|c| {
                c.get("command").and_then(toml_edit::Item::as_str) == Some(spec.command.as_str())
                    && strs(c.get("args")) == Some(spec.args.clone())
                    && c.get("startup_timeout_sec").and_then(toml_edit::Item::as_integer) == Some(30)
                    && c.get("tool_timeout_sec").and_then(toml_edit::Item::as_integer) == Some(900)
                    && env_of(c.get("env")) == spec.env
            });
            if same {
                return Ok((existing.unwrap_or_default().to_string(), Change::Unchanged));
            }
            Change::Updated
        }
        None if existing.is_none_or(|e| e.trim().is_empty()) => Change::Created,
        None => Change::Added,
    };
    // set the keys we own; keys the user added (e.g. `enabled`) stay
    if let Some(cur) = servers.get_mut(SERVER).and_then(toml_edit::Item::as_table_mut) {
        for (k, v) in want.iter() {
            cur.insert(k, v.clone());
        }
        if spec.env.is_empty() {
            cur.remove("env");
        }
    } else {
        servers.insert(SERVER, toml_edit::Item::Table(want));
    }
    Ok((doc.to_string(), change))
}

pub(super) fn env_of(i: Option<&toml_edit::Item>) -> BTreeMap<String, String> {
    i.and_then(toml_edit::Item::as_table_like)
        .map(|t| t.iter().filter_map(|(k, v)| v.as_str().map(|s| (k.to_string(), s.to_string()))).collect())
        .unwrap_or_default()
}

/// Codex: add or update `[mcp_servers.mosio-cloud]` with `url` (a streamable HTTP server; `codex mcp login` signs in).
pub fn toml_cloud_install(existing: Option<&str>, url: &str, what: &str) -> Result<(String, Change)> {
    let mut doc = parse_toml(existing, what)?;
    if doc.get("mcp_servers").is_some_and(|i| !i.is_table() && !i.is_inline_table()) {
        bail!("E_MCP_CONFIG: `mcp_servers` in {what} is not a table");
    }
    let servers = doc.entry("mcp_servers").or_insert_with(|| {
        let mut t = toml_edit::Table::new();
        t.set_implicit(true);
        toml_edit::Item::Table(t)
    });
    let Some(servers) = servers.as_table_like_mut() else { bail!("E_MCP_CONFIG: `mcp_servers` in {what} is not a table") };
    let change = match servers.get(CLOUD_SERVER) {
        Some(cur) if cur.as_table_like().and_then(|c| c.get("url")).and_then(toml_edit::Item::as_str) == Some(url) => {
            return Ok((existing.unwrap_or_default().to_string(), Change::Unchanged));
        }
        Some(_) => Change::Updated,
        None if existing.is_none_or(|e| e.trim().is_empty()) => Change::Created,
        None => Change::Added,
    };
    if let Some(cur) = servers.get_mut(CLOUD_SERVER).and_then(toml_edit::Item::as_table_mut) {
        cur.insert("url", toml_edit::value(url));
    } else {
        let mut t = toml_edit::Table::new();
        t["url"] = toml_edit::value(url);
        servers.insert(CLOUD_SERVER, toml_edit::Item::Table(t));
    }
    Ok((doc.to_string(), change))
}

/// Remove `[mcp_servers.mosio]`; `None` when the file would be empty.
pub fn toml_uninstall(existing: &str, what: &str) -> Result<(Option<String>, Change)> {
    toml_remove(existing, SERVER, what)
}

/// Remove `[mcp_servers.<name>]`; `None` when the file would be empty.
pub fn toml_remove(existing: &str, name: &str, what: &str) -> Result<(Option<String>, Change)> {
    let mut doc = parse_toml(Some(existing), what)?;
    let Some(servers) = doc.get_mut("mcp_servers").and_then(toml_edit::Item::as_table_like_mut) else {
        return Ok((Some(existing.to_string()), Change::Absent));
    };
    if servers.remove(name).is_none() {
        return Ok((Some(existing.to_string()), Change::Absent));
    }
    if servers.is_empty() {
        doc.remove("mcp_servers");
    }
    let s = doc.to_string();
    Ok(((!s.trim().is_empty()).then_some(s), Change::Removed))
}

// ------------------------------------------------------------------------------------------- locations

/// Where a client keeps its MCP config.
pub fn config_path(client: Client, scope: Scope, home: &Path, project: &Path) -> PathBuf {
    match (client, scope) {
        (Client::Claude, Scope::User) => home.join(".claude.json"),
        (Client::Claude, Scope::Project) => project.join(".mcp.json"),
        (Client::Codex, Scope::User) => home.join(".codex/config.toml"),
        (Client::Codex, Scope::Project) => project.join(".codex/config.toml"),
        (Client::Cursor, Scope::User) => home.join(".cursor/mcp.json"),
        (Client::Cursor, Scope::Project) => project.join(".cursor/mcp.json"),
        // https://antigravity.google/docs/mcp/ (the IDE, the app and the `agy` CLI share it)
        (Client::Antigravity, Scope::User) => home.join(".gemini/config/mcp_config.json"),
        (Client::Antigravity, Scope::Project) => project.join(".agents/mcp_config.json"),
    }
}

pub(super) fn on_path(names: &[&str], path_var: Option<&std::ffi::OsStr>) -> bool {
    let Some(p) = path_var else { return false };
    std::env::split_paths(p).any(|d| names.iter().any(|n| crate::platform::is_executable_in(&d, n)))
}

/// Clients found on this machine: their CLI is on PATH or their user config directory exists.
pub fn detect(home: &Path, path_var: Option<&std::ffi::OsStr>) -> Vec<Client> {
    let mut v = Vec::new();
    if on_path(&["claude"], path_var) || home.join(".claude").is_dir() || home.join(".claude.json").is_file() {
        v.push(Client::Claude);
    }
    if on_path(&["codex"], path_var) || home.join(".codex").is_dir() {
        v.push(Client::Codex);
    }
    if on_path(&["cursor", "cursor-agent"], path_var) || home.join(".cursor").is_dir() {
        v.push(Client::Cursor);
    }
    if on_path(&["antigravity", "agy"], path_var)
        || home.join(".gemini/antigravity").is_dir()
        || home.join(".gemini/config/mcp_config.json").is_file()
    {
        v.push(Client::Antigravity);
    }
    v
}

pub fn parse_clients(arg: &str, home: &Path, path_var: Option<&std::ffi::OsStr>, detected_only: bool) -> Result<Vec<Client>> {
    Ok(match arg {
        "claude" => vec![Client::Claude],
        "codex" => vec![Client::Codex],
        "cursor" => vec![Client::Cursor],
        "antigravity" => vec![Client::Antigravity],
        "all" if detected_only => detect(home, path_var),
        "all" => vec![Client::Claude, Client::Codex, Client::Cursor, Client::Antigravity],
        o => bail!("E_USAGE: --client must be claude, codex, cursor, antigravity or all (got {o:?})"),
    })
}
