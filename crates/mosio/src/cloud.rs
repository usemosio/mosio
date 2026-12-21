//! `mosio cloud`: what the local MCP server needs to call Mosio Cloud's REST API (`/v1`) with the token from
//! `mosio login`. `status` tells, offline, whether there is a login; `call TOOL --args JSON` runs one cloud tool (the
//! definitions are in `mosio-tools`: same names and input shapes as the cloud's own MCP server) and prints the cloud's
//! JSON answer. Without a login `call` fails with `E_NOT_LOGGED_IN` ("not signed in to Mosio Cloud; run `mosio login` first, or set MOSIO_API_KEY (agents/CI)"); the token is
//! refreshed when it is about to end and is never printed.

use crate::login::{Http, IssuerArgs, percent_encode, pick_issuer};
use anyhow::{Result, bail};
use serde_json::{Value, json};

#[derive(clap::Args)]
pub struct CloudArgs {
    #[command(subcommand)]
    pub cmd: CloudCmd,
}

#[derive(clap::Subcommand)]
pub enum CloudCmd {
    /// Whether there is a cloud login (offline) and which cloud tools it enables
    Status(IssuerArgs),
    /// Run one cloud tool against Mosio Cloud's REST API and print its answer (used by `mosio mcp`)
    Call {
        /// one of `mosio_tools::cloud::ROUTED`: render_composition, get_status, cancel_video, inspect_media, list_media, make_cutout, import_reference, list_recipes, list_notes, add_note, update_note, delete_note, promote_notes
        tool: String,
        /// the tool's arguments as a JSON object
        #[arg(long, default_value = "{}")]
        args: String,
        #[command(flatten)]
        issuer: IssuerArgs,
    },
}

pub fn run(a: &CloudArgs) -> Result<Value> {
    match &a.cmd {
        CloudCmd::Status(i) => status(i),
        CloudCmd::Call { tool, args, issuer } => {
            let args: Value = serde_json::from_str(args).map_err(|e| anyhow::anyhow!("E_INVALID_ARGUMENT: --args is not JSON: {e}"))?;
            call(tool, &args, issuer.issuer.as_deref())
        }
    }
}

pub fn status(a: &IssuerArgs) -> Result<Value> {
    let issuer = pick_issuer(a.issuer.as_deref())?;
    let logged_in = crate::login::has_login(a.issuer.as_deref());
    let tools: Vec<&str> = if logged_in { mosio_tools::cloud::NAMES.to_vec() } else { vec![] };
    Ok(json!({ "ok": true, "logged_in": logged_in, "issuer": issuer, "tools": tools }))
}

fn arg_id<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    match args.get(key).and_then(Value::as_str) {
        Some(s) if !s.is_empty() && s.len() <= 512 => Ok(s),
        _ => bail!("E_INVALID_ARGUMENT: {key} is required (a non-empty string)"),
    }
}

/// The request a tool makes: method, path below the issuer, JSON body.
fn plan(tool: &str, args: &Value) -> Result<(&'static str, String, Option<Value>)> {
    Ok(match tool {
        "get_status" => ("GET", format!("/v1/videos/{}", percent_encode(arg_id(args, "id")?)), None),
        "cancel_video" => ("POST", format!("/v1/videos/{}/cancel", percent_encode(arg_id(args, "id")?)), Some(json!({}))),
        "inspect_media" => {
            // the file's detail is `GET /v1/media/{id}`; a `words` range is a transcript option, and only the
            // transcript route returns every word (`?words=true`), so with it the answer is the transcript
            let id = percent_encode(arg_id(args, "media_id")?);
            if args.get("words").is_some_and(|w| !w.is_null()) {
                ("GET", format!("/v1/media/{id}/transcript?words=true"), None)
            } else {
                ("GET", format!("/v1/media/{id}"), None)
            }
        }
        "list_media" => {
            let kind = match args.get("kind").and_then(Value::as_str) {
                Some(k) => format!("?kind={}", percent_encode(k)),
                None => String::new(),
            };
            ("GET", format!("/v1/media{kind}"), None)
        }
        "make_cutout" => {
            let id = percent_encode(arg_id(args, "media_id")?);
            let (Some(from), Some(to)) = (args.get("from").and_then(Value::as_f64), args.get("to").and_then(Value::as_f64)) else {
                bail!("E_INVALID_ARGUMENT: from and to are required (seconds into the video)");
            };
            ("POST", format!("/v1/media/{id}/cutouts"), Some(json!({ "from": from, "to": to })))
        }
        "promote_notes" => {
            let (Some(ids), plan) = (args.get("note_ids").filter(|v| v.is_array()), arg_id(args, "plan_id")?) else {
                bail!("E_INVALID_ARGUMENT: note_ids is required (a list of note ids)");
            };
            ("POST", "/v1/notes/promote".into(), Some(json!({ "note_ids": ids, "plan_id": plan })))
        }
        "import_reference" => {
            let url = arg_id(args, "url")?;
            if url.len() > 2000 {
                bail!("E_INVALID_ARGUMENT: url is longer than 2000 characters");
            }
            ("POST", "/v1/media/links".into(), Some(json!({ "url": url })))
        }
        "render_composition" => {
            // the cloud refuses unknown fields; `preview_id` is only for the cloud's video card
            let mut body = serde_json::Map::new();
            for k in ["html", "title", "project_id", "base_version", "brand_id", "playground_id", "quality", "idempotency_key"] {
                if let Some(v) = args.get(k).filter(|v| !v.is_null()) {
                    body.insert(k.into(), v.clone());
                }
            }
            if !body.contains_key("html") && !body.contains_key("project_id") {
                bail!("E_INVALID_ARGUMENT: html is required (the composition to render)");
            }
            ("POST", "/v1/compositions".into(), Some(Value::Object(body)))
        }
        "list_recipes" => {
            if !args.as_object().is_some_and(|args| args.is_empty()) {
                bail!("E_INVALID_ARGUMENT: list_recipes does not take filters in the local MCP server");
            }
            ("GET", "/v1/recipes".into(), None)
        }
        "list_notes" => {
            let mut q = Vec::new();
            for k in ["q", "kind", "tag"] {
                if let Some(v) = args.get(k).and_then(Value::as_str) {
                    q.push(format!("{k}={}", percent_encode(v)));
                }
            }
            if let Some(n) = args.get("limit").and_then(Value::as_u64) {
                q.push(format!("limit={n}"));
            }
            if args.get("include_promoted") == Some(&Value::Bool(true)) {
                q.push("include_promoted=true".into());
            }
            let q = if q.is_empty() { String::new() } else { format!("?{}", q.join("&")) };
            ("GET", format!("/v1/notes{q}"), None)
        }
        "add_note" => {
            for k in ["kind", "title"] {
                arg_id(args, k)?;
            }
            ("POST", "/v1/notes".into(), Some(args.clone()))
        }
        "update_note" => {
            let id = arg_id(args, "id")?;
            let mut body = args.clone();
            if let Some(o) = body.as_object_mut() {
                o.remove("id");
            }
            ("PATCH", format!("/v1/notes/{}", percent_encode(id)), Some(body))
        }
        "delete_note" => ("DELETE", format!("/v1/notes/{}", percent_encode(arg_id(args, "id")?)), None),
        other => bail!("E_INVALID_ARGUMENT: {other} is not a cloud tool"),
    })
}

fn rest_url(issuer: &str, path: &str) -> String {
    format!("{}{path}", crate::login::cloud_origin(issuer))
}

pub fn call(tool: &str, args: &Value, issuer: Option<&str>) -> Result<Value> {
    if !mosio_tools::cloud::is_cloud_tool(tool) {
        bail!("E_INVALID_ARGUMENT: {tool} is not a cloud tool");
    }
    let (method, path, body) = plan(tool, args)?;
    let issuer_url = pick_issuer(issuer)?;
    let token = crate::login::cloud_credential(issuer)?;
    let (status, v) = Http::new().json(method, &rest_url(&issuer_url, &path), &token, body.as_ref())?;
    if (200..300).contains(&status) {
        return Ok(if v.is_object() { v } else { json!({ "ok": true, "result": v }) });
    }
    Err(cloud_error(status, &v))
}

/// A refusal from the cloud's REST API as a typed error. The cloud's error shape is `{"error": code, "message": text}`
/// (with `details.max_bytes` when a file is over its limit); its code becomes the suffix of an `E_CLOUD_` code.
pub(crate) fn cloud_error(status: u16, v: &Value) -> anyhow::Error {
    let code = v.get("error").and_then(Value::as_str).unwrap_or("error");
    let msg = v.get("message").and_then(Value::as_str).unwrap_or("Mosio Cloud menolak permintaan");
    let code = if status == 401 { "UNAUTHORIZED".to_string() } else { code.to_ascii_uppercase() };
    let limit = v.pointer("/details/max_bytes").and_then(Value::as_u64).map(|m| format!("; at most {m} bytes")).unwrap_or_default();
    let hint = if status == 401 { "; run `mosio login` again" } else { "" };
    anyhow::anyhow!("E_CLOUD_{code}: {msg} (HTTP {status}){limit}{hint}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloud_rest_uses_the_origin_when_oauth_is_mounted_at_api_auth() {
        let path = "/v1/videos/vid_1";
        assert_eq!(rest_url("https://cloud.example/api/auth", path), "https://cloud.example/v1/videos/vid_1");
        assert_eq!(rest_url(crate::login::DEFAULT_ISSUER, path), "https://app.mosio.me/v1/videos/vid_1");
        assert_eq!(rest_url("https://cloud.example/custom", path), "https://cloud.example/custom/v1/videos/vid_1");
    }

    #[test]
    fn every_cloud_tool_maps_to_a_rest_route() {
        assert_eq!(plan("list_recipes", &json!({})).unwrap(), ("GET", "/v1/recipes".into(), None));
        assert!(plan("list_recipes", &json!({ "q": "coffee" })).is_err());
        for n in mosio_tools::cloud::NAMES.into_iter().filter(|n| *n != "list_recipes") {
            let args = json!({ "id": "vid_1", "media_id": "upl_1", "url": "https://x.example/v", "html": "<html></html>", "kind": "idea", "title": "t", "from": 0, "to": 2,
                "note_ids": ["cnv_0123456789abcdef"], "plan_id": "pln_0123456789abcdef" });
            assert!(plan(n, &args).is_ok(), "{n}");
        }
        assert_eq!(plan("get_status", &json!({ "id": "vid_a/b" })).unwrap().1, "/v1/videos/vid_a%2Fb", "an id is one path segment");
        assert_eq!(
            plan("inspect_media", &json!({ "media_id": "u", "words": { "from": 1 } })).unwrap().1,
            "/v1/media/u/transcript?words=true"
        );
        assert_eq!(plan("inspect_media", &json!({ "media_id": "u" })).unwrap().1, "/v1/media/u");
        assert!(plan("get_status", &json!({})).unwrap_err().to_string().starts_with("E_INVALID_ARGUMENT"));
    }
}
