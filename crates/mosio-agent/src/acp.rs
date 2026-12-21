//! Agent Client Protocol, version 1 (stable methods only), client side.
//!
//! Pinned to ACP `protocolVersion` 1 as specified by schema v1 1.35.0 (spec release v1.22.0, 2026-11-23).
//! Only the subset Mosio uses is modelled; everything else stays as raw JSON so newer agents do not break us.
//! Optional features are decided by capability negotiation, never by the agent's name.

use crate::error::{AResult, AgentError, E_PROTOCOL_VERSION, E_UNSUPPORTED};
use serde::Serialize;
use serde_json::{Value, json};

pub const PROTOCOL_VERSION: u64 = 1;

/// What the agent advertised in `initialize`.
#[derive(Debug, Clone, Default, Serialize)]
pub struct AgentCaps {
    pub protocol_version: u64,
    pub agent_name: String,
    pub agent_title: Option<String>,
    pub agent_version: Option<String>,
    pub load_session: bool,
    pub resume: bool,
    pub list: bool,
    pub close: bool,
    /// `session/fork` is UNSTABLE in v1; used only when advertised.
    pub fork: bool,
    pub prompt_image: bool,
    pub prompt_audio: bool,
    pub prompt_embedded_context: bool,
    pub mcp_http: bool,
    pub mcp_sse: bool,
    pub auth_methods: Vec<AuthMethod>,
    /// The raw `agentCapabilities`, for the protocol inspector.
    pub raw: Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct AuthMethod {
    pub id: String,
    pub name: String,
    /// "agent" (agent runs its own flow) or "terminal" (client must run the agent's login in a TTY).
    pub kind: String,
    pub description: Option<String>,
}

pub fn initialize_params(client_version: &str) -> Value {
    json!({
        "protocolVersion": PROTOCOL_VERSION,
        "clientCapabilities": {
            // Reads and writes are served from the session workspace only (see permission.rs).
            "fs": { "readTextFile": true, "writeTextFile": true },
            // No terminal: Mosio never runs arbitrary commands on behalf of an agent.
            "terminal": false
        },
        "clientInfo": { "name": "mosio-agent-host", "title": "Mosio", "version": client_version }
    })
}

pub fn parse_initialize(result: &Value) -> AResult<AgentCaps> {
    let pv = result.get("protocolVersion").and_then(Value::as_u64).unwrap_or(0);
    if pv != PROTOCOL_VERSION {
        return Err(AgentError::new(E_PROTOCOL_VERSION, format!("agent answered protocolVersion {pv}; Mosio speaks {PROTOCOL_VERSION}"))
            .fix("use an agent release that supports ACP v1"));
    }
    let c = result.get("agentCapabilities").cloned().unwrap_or(Value::Null);
    let b = |p: &str| c.pointer(p).and_then(Value::as_bool).unwrap_or(false);
    // sessionCapabilities members are empty objects meaning "supported".
    let has = |p: &str| c.pointer(p).is_some_and(|v| !v.is_null() && v != &Value::Bool(false));
    let info = result.get("agentInfo").cloned().unwrap_or(Value::Null);
    let auth_methods = result
        .get("authMethods")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|m| AuthMethod {
                    id: m.get("id").and_then(Value::as_str).unwrap_or_default().to_string(),
                    name: m.get("name").and_then(Value::as_str).unwrap_or_default().to_string(),
                    kind: m.get("type").and_then(Value::as_str).unwrap_or("agent").to_string(),
                    description: m.get("description").and_then(Value::as_str).map(str::to_string),
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(AgentCaps {
        protocol_version: pv,
        agent_name: info.get("name").and_then(Value::as_str).unwrap_or("unknown").to_string(),
        agent_title: info.get("title").and_then(Value::as_str).map(str::to_string),
        agent_version: info.get("version").and_then(Value::as_str).map(str::to_string),
        load_session: b("/loadSession"),
        resume: has("/sessionCapabilities/resume"),
        list: has("/sessionCapabilities/list"),
        close: has("/sessionCapabilities/close"),
        fork: has("/sessionCapabilities/fork"),
        prompt_image: b("/promptCapabilities/image"),
        prompt_audio: b("/promptCapabilities/audio"),
        prompt_embedded_context: b("/promptCapabilities/embeddedContext"),
        mcp_http: b("/mcpCapabilities/http"),
        mcp_sse: b("/mcpCapabilities/sse"),
        auth_methods,
        raw: c,
    })
}

/// An MCP server entry for `session/new` / `session/load` / `session/resume`.
#[derive(Debug, Clone)]
pub enum McpServer {
    Http { name: String, url: String, headers: Vec<(String, String)> },
    Stdio { name: String, command: String, args: Vec<String>, env: Vec<(String, String)> },
}

impl McpServer {
    pub fn to_json(&self) -> Value {
        match self {
            McpServer::Http { name, url, headers } => json!({
                "type": "http", "name": name, "url": url,
                "headers": headers.iter().map(|(n, v)| json!({"name": n, "value": v})).collect::<Vec<_>>()
            }),
            McpServer::Stdio { name, command, args, env } => json!({
                "name": name, "command": command, "args": args,
                "env": env.iter().map(|(n, v)| json!({"name": n, "value": v})).collect::<Vec<_>>()
            }),
        }
    }
}

/// How a Mosio session gets an agent-side session after (re)connecting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Attach {
    New,
    Resume,
    Load,
    Fork,
}

/// Pick the best attach strategy for an existing provider session id, by capability.
pub fn attach_strategy(caps: &AgentCaps, have_provider_session: bool) -> Attach {
    if !have_provider_session {
        Attach::New
    } else if caps.resume {
        Attach::Resume
    } else if caps.load_session {
        Attach::Load
    } else {
        Attach::New
    }
}

pub fn method_for(a: Attach) -> &'static str {
    match a {
        Attach::New => "session/new",
        Attach::Resume => "session/resume",
        Attach::Load => "session/load",
        Attach::Fork => "session/fork",
    }
}

pub fn require(cond: bool, what: &str) -> AResult<()> {
    if cond { Ok(()) } else { Err(AgentError::new(E_UNSUPPORTED, format!("the agent does not advertise {what}"))) }
}

/// Text content block.
pub fn text_block(t: &str) -> Value {
    json!({ "type": "text", "text": t })
}

/// A `resource_link` content block (baseline prompt capability: every agent must accept it).
pub fn resource_link(uri: &str, name: &str, mime: Option<&str>) -> Value {
    let mut v = json!({ "type": "resource_link", "uri": uri, "name": name });
    if let Some(m) = mime {
        v["mimeType"] = json!(m);
    }
    v
}

/// Embedded text resource (only when `promptCapabilities.embeddedContext`).
pub fn embedded_text(uri: &str, text: &str, mime: &str) -> Value {
    json!({ "type": "resource", "resource": { "uri": uri, "text": text, "mimeType": mime } })
}

/// Pick the option to send when a permission request expires or is denied by policy: a reject option when the
/// agent offered one, else `None` (the caller then answers `{"outcome":"cancelled"}`).
pub fn reject_option(options: &Value) -> Option<String> {
    let opts = options.as_array()?;
    ["reject_once", "reject_always"].iter().find_map(|k| {
        opts.iter()
            .find(|o| o.get("kind").and_then(Value::as_str) == Some(k))
            .and_then(|o| o.get("optionId"))
            .and_then(Value::as_str)
            .map(str::to_string)
    })
}

pub fn permission_outcome(option_id: Option<&str>) -> Value {
    match option_id {
        Some(id) => json!({ "outcome": { "outcome": "selected", "optionId": id } }),
        None => json!({ "outcome": { "outcome": "cancelled" } }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_spec_initialize_example() {
        // Verbatim from the ACP v1 docs (initialization.mdx).
        let r = json!({"protocolVersion":1,
            "agentCapabilities":{"loadSession":true,"promptCapabilities":{"image":true,"audio":true,"embeddedContext":true},
            "mcpCapabilities":{"http":true,"sse":true}},
            "agentInfo":{"name":"my-agent","title":"My Agent","version":"1.0.0"},"authMethods":[]});
        let c = parse_initialize(&r).unwrap();
        assert!(c.load_session && c.mcp_http && c.prompt_embedded_context);
        assert!(!c.resume && !c.fork);
        assert_eq!(attach_strategy(&c, true), Attach::Load);
        assert_eq!(attach_strategy(&c, false), Attach::New);
    }

    #[test]
    fn rejects_other_protocol_versions() {
        assert_eq!(parse_initialize(&json!({"protocolVersion":2})).unwrap_err().code, E_PROTOCOL_VERSION);
    }

    #[test]
    fn session_capabilities_are_presence_flags() {
        let c =
            parse_initialize(&json!({"protocolVersion":1,"agentCapabilities":{"sessionCapabilities":{"resume":{},"list":{}}}})).unwrap();
        assert!(c.resume && c.list && !c.close);
        assert_eq!(attach_strategy(&c, true), Attach::Resume);
    }

    #[test]
    fn permission_outcomes_match_schema() {
        let opts = json!([{"optionId":"a","kind":"allow_once"},{"optionId":"r","kind":"reject_once"}]);
        assert_eq!(reject_option(&opts).as_deref(), Some("r"));
        assert_eq!(permission_outcome(Some("a"))["outcome"]["optionId"], "a");
        assert_eq!(permission_outcome(None)["outcome"]["outcome"], "cancelled");
    }
}
