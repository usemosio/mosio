//! MCP tool infrastructure: Mosio tools served to agents over MCP, built on the official Rust SDK
//! (`rmcp`, modelcontextprotocol/rust-sdk).
//!
//! Transport: Streamable HTTP at `/mcp/<session>` (see `api.rs`). The axum layer authenticates the per-session
//! bearer token injected into `session/new` and tags the request with [`McpScope`]; `rmcp` then handles protocol
//! negotiation for both generations:
//! - initialize-based revisions (2024-11-05 … 2025-11-25): Claude Agent SDK (TS SDK 1.x), Codex default mode;
//! - the stateless 2026-07-28 revision (`server/discover`, `_meta` protocol version, `Mcp-Method` headers):
//!   Codex in `V20260728` mode and newer clients.
//!
//! Legacy session mode is off: every request is self-contained, so a host restart never strands an agent's MCP
//! session. Agents that only speak stdio MCP get `mosio-agent mcp-stdio`, a proxy to the same endpoint.

use crate::error::AgentError;
use crate::host::Host;
use crate::tools;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation, InitializeResult, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData as McpError, RoleServer, ServerHandler};
use serde_json::{Value, json};
use std::sync::Arc;

/// The Mosio session an MCP request belongs to (set by the HTTP layer after token verification).
#[derive(Clone, Debug)]
pub struct McpScope(pub String);

#[derive(Clone)]
pub struct MosioMcp {
    host: Arc<Host>,
}

pub type McpService = StreamableHttpService<MosioMcp, LocalSessionManager>;

/// One service for all sessions; the session comes from [`McpScope`] on each request.
pub fn service(host: Arc<Host>) -> McpService {
    let cfg = StreamableHttpServerConfig::default().with_legacy_session_mode(false).with_json_response(true);
    StreamableHttpService::new(move || Ok(MosioMcp { host: host.clone() }), LocalSessionManager::default().into(), cfg)
}

pub fn tool_list() -> Vec<Tool> {
    tools::registry().iter().filter_map(|t| serde_json::from_value(t.mcp()).ok()).collect()
}

fn scope(ctx: &RequestContext<RoleServer>) -> Option<String> {
    ctx.extensions.get::<axum::http::request::Parts>().and_then(|p| p.extensions.get::<McpScope>()).map(|s| s.0.clone())
}

/// Standard base64 (RFC 4648, padded), for MCP image content.
pub fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            out.push(if i <= c.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

pub fn tool_result(r: Result<tools::Reply, AgentError>) -> CallToolResult {
    match r {
        Ok(tools::Reply { result: v, images }) => {
            let mut blocks = vec![ContentBlock::text(serde_json::to_string(&v).unwrap_or_default())];
            // Built from the schema's wire form so it does not depend on the SDK's constructor names.
            blocks.extend(
                images
                    .iter()
                    .filter_map(|i| serde_json::from_value(json!({ "type": "image", "data": base64(&i.data), "mimeType": i.mime })).ok()),
            );
            let mut out = CallToolResult::success(blocks);
            out.structured_content = Some(v);
            out
        }
        // Tool errors are results the model can read and react to, not protocol errors.
        Err(e) => {
            let v = serde_json::to_value(&e).unwrap_or(Value::Null);
            let mut out = CallToolResult::error(vec![ContentBlock::text(serde_json::to_string(&v).unwrap_or_default())]);
            out.structured_content = Some(json!({ "error": v }));
            out
        }
    }
}

impl ServerHandler for MosioMcp {
    fn get_info(&self) -> ServerConfig {
        InitializeResult::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("mosio", mosio_telemetry::release_version!()))
            .with_instructions(
                "Mosio project tools. Edits happen in your session workspace and become proposals the human approves; \
                 you never write the real project directly. Read get_context for what the user is looking at.",
            )
    }

    async fn list_tools(
        &self,
        _req: Option<PaginatedRequestParams>,
        _ctx: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        Ok(ListToolsResult::with_all_items(tool_list()))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        tool_list().into_iter().find(|t| t.name == name)
    }

    async fn call_tool(&self, req: CallToolRequestParams, ctx: RequestContext<RoleServer>) -> Result<CallToolResponse, McpError> {
        let sid = scope(&ctx).ok_or_else(|| McpError::internal_error("request has no Mosio session scope", None))?;
        if tools::find(&req.name).is_none() {
            return Err(McpError::invalid_params(format!("unknown tool {}", req.name), None));
        }
        let args = Value::Object(req.arguments.unwrap_or_default());
        // rmcp cancels `ct` when the client disconnects or sends notifications/cancelled; dropping the call then
        // withdraws any approval card it is waiting on.
        tokio::select! {
            r = self.host.call_tool(&sid, &req.name, args) => Ok(tool_result(r).into()),
            _ = ctx.ct.cancelled() => Err(McpError::internal_error("the client cancelled the tool call", None)),
        }
    }
}

// ------------------------------------------------------------------------------------- HTTP client helpers

/// Headers a Streamable HTTP request needs for the protocol version its body declares (2026-07-28 requests carry
/// `MCP-Protocol-Version`, `Mcp-Method` and, for tools/call, `Mcp-Name`).
pub fn mcp_headers(body: &Value) -> Vec<(String, String)> {
    let mut h = Vec::new();
    let version = body.pointer("/params/_meta/io.modelcontextprotocol~1protocolVersion").and_then(Value::as_str);
    if let Some(v) = version {
        h.push(("MCP-Protocol-Version".into(), v.into()));
        if let Some(m) = body.get("method").and_then(Value::as_str) {
            h.push(("Mcp-Method".into(), m.into()));
            if m == "tools/call"
                && let Some(n) = body.pointer("/params/name").and_then(Value::as_str)
            {
                h.push(("Mcp-Name".into(), n.into()));
            }
        }
    }
    h
}

/// Minimal HTTP/1.1 POST to a loopback URL (`http://127.0.0.1:port/path`). Used by the stdio proxy and the mock
/// agent; deliberately loopback-only and without TLS. Accepts JSON or a single-event SSE response.
pub async fn http_post_json(url: &str, token: &str, body: &Value) -> Result<(u16, Value), String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let rest = url.strip_prefix("http://").ok_or("only http:// loopback URLs are supported")?;
    let (hostport, path) = rest.split_once('/').map(|(h, p)| (h, format!("/{p}"))).unwrap_or((rest, "/".into()));
    let host = hostport.split(':').next().unwrap_or("");
    if !matches!(host, "127.0.0.1" | "localhost" | "[::1]") {
        return Err(format!("refusing non-loopback host {host}"));
    }
    let mut stream = tokio::net::TcpStream::connect(hostport).await.map_err(|e| e.to_string())?;
    let b = body.to_string();
    let extra: String = mcp_headers(body).iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect();
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: {hostport}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nAuthorization: Bearer {token}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{b}",
        b.len()
    );
    stream.write_all(req.as_bytes()).await.map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&buf);
    let (head, body) = text.split_once("\r\n\r\n").ok_or("malformed HTTP response")?;
    let status: u16 = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).ok_or("no status")?;
    let lower = head.to_ascii_lowercase();
    let body = if lower.contains("transfer-encoding: chunked") { dechunk(body) } else { body.to_string() };
    let body = if lower.contains("content-type: text/event-stream") {
        body.lines().filter_map(|l| l.strip_prefix("data:")).map(str::trim).rfind(|l| l.starts_with('{')).unwrap_or("").to_string()
    } else {
        body
    };
    let v = if body.trim().is_empty() {
        Value::Null
    } else {
        serde_json::from_str(body.trim()).map_err(|e| format!("bad JSON body ({status}): {e}"))?
    };
    Ok((status, v))
}

fn dechunk(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some((size, tail)) = rest.split_once("\r\n") {
        let n = usize::from_str_radix(size.trim(), 16).unwrap_or(0);
        if n == 0 || tail.len() < n {
            break;
        }
        out.push_str(&tail[..n]);
        rest = tail[n..].trim_start_matches("\r\n");
    }
    out
}

fn rpc_err(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// `mosio-agent mcp-stdio --url …`: MCP over stdio, forwarded to the host's HTTP endpoint. Token from
/// `MOSIO_MCP_TOKEN` (never on the command line, where other local users could read it).
pub async fn stdio_proxy(url: &str) -> anyhow::Result<()> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let token = std::env::var("MOSIO_MCP_TOKEN").map_err(|_| anyhow::anyhow!("MOSIO_MCP_TOKEN is not set"))?;
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut out = tokio::io::stdout();
    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                out.write_all(format!("{}\n", rpc_err(Value::Null, -32700, &format!("parse error: {e}"))).as_bytes()).await?;
                continue;
            }
        };
        let id = msg.get("id").cloned().unwrap_or(Value::Null);
        match http_post_json(url, &token, &msg).await {
            Ok((_, Value::Null)) => {}
            Ok((_, v)) => out.write_all(format!("{v}\n").as_bytes()).await?,
            Err(e) if !id.is_null() => {
                out.write_all(format!("{}\n", rpc_err(id, -32603, &format!("mosio host unreachable: {e}"))).as_bytes()).await?
            }
            Err(_) => {}
        }
        out.flush().await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_registry_tool_converts_to_an_rmcp_tool() {
        let tools = tool_list();
        assert_eq!(tools.len(), tools::registry().len());
        let apply = tools.iter().find(|t| t.name == "apply_project_patch").unwrap();
        let ann = serde_json::to_value(apply.annotations.as_ref().unwrap()).unwrap();
        assert_eq!(ann["destructiveHint"], true);
        assert_eq!(ann["readOnlyHint"], false);
    }

    #[test]
    fn headers_follow_the_declared_protocol_version() {
        let stateless = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"get_project","arguments":{},"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28"}}});
        let h = mcp_headers(&stateless);
        assert!(h.contains(&("MCP-Protocol-Version".into(), "2026-07-28".into())));
        assert!(h.contains(&("Mcp-Method".into(), "tools/call".into())));
        assert!(h.contains(&("Mcp-Name".into(), "get_project".into())));
        assert!(mcp_headers(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}})).is_empty());
    }

    #[test]
    fn tool_errors_are_results() {
        let r = tool_result(Err(AgentError::new(crate::error::E_PERMISSION_DENIED, "no")));
        assert_eq!(r.is_error, Some(true));
        assert_eq!(r.structured_content.unwrap()["error"]["code"], "E_PERMISSION_DENIED");
    }

    #[test]
    fn images_are_image_content() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        let r = tool_result(Ok(tools::Reply {
            result: json!({ "ok": true }),
            images: vec![tools::Image { mime: "image/png", data: b"\x89PNG".to_vec() }],
        }));
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["content"][1]["type"], "image", "{v}");
        assert_eq!(v["content"][1]["mimeType"], "image/png");
        assert_eq!(v["content"][1]["data"], base64(b"\x89PNG"));
        assert_eq!(v["structuredContent"]["ok"], true);
    }

    #[test]
    fn dechunks() {
        assert_eq!(dechunk("4\r\nWiki\r\n5\r\npedia\r\n0\r\n\r\n"), "Wikipedia");
    }
}
