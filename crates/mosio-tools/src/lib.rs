//! Tool definitions shared by every Mosio MCP server.
//!
//! A tool is defined once here (name, title, description, JSON input schema, read-only hint) so the local
//! `mosio mcp` server and the cloud MCP server expose the same names and shapes. The crate holds data and pure text work
//! only: no handlers, no I/O, no cloud code. A server maps a [`ToolSpec`] to its wire form with [`ToolSpec::wire`] (the JSON
//! of an MCP `Tool`) or, with the `rmcp` feature, to an `rmcp::model::Tool` with [`ToolSpec::to_rmcp`].
//!
//! - [`cloud`]: the tools of Mosio Cloud's MCP server that the local server can answer through the cloud REST API.
//! - [`guide`]: what `get_composition_guide` tells an assistant (the composition rules, sound kits, a registry
//!   recipe's plan, art direction and example) and how a video starts from a recipe.
//! - [`kit`]: the Kit document (`mosio.kit@1`): read, validate, diff, merge, and its theme stylesheet block.
//! - [`tokens`]: the brand token contract recipes are written against, and a brand's values for it.
//! - [`direct`]: the tools of the local `mosio mcp` server (project files, revisions, check/inspect/stills, render,
//!   the motion registry, media probes, review notes).

use serde_json::{Value, json};
use std::borrow::Cow;

pub mod cloud;
pub mod direct;
pub mod guide;
pub mod kit;
pub mod tokens;

/// One tool as an agent reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolSpec {
    pub name: &'static str,
    pub title: &'static str,
    pub description: Cow<'static, str>,
    /// `readOnlyHint`; also `idempotentHint`.
    pub read_only: bool,
    /// JSON Schema (`type: object`) of the arguments.
    pub input_schema: Value,
}

impl ToolSpec {
    /// The MCP `Tool` object (`tools/list` entry).
    pub fn wire(&self) -> Value {
        json!({ "name": self.name, "title": self.title, "description": self.description, "inputSchema": self.input_schema,
            "annotations": { "title": self.title, "readOnlyHint": self.read_only, "destructiveHint": false,
                "idempotentHint": self.read_only, "openWorldHint": false } })
    }

    /// The same tool as an `rmcp` model value.
    #[cfg(feature = "rmcp")]
    pub fn to_rmcp(&self) -> Result<rmcp::model::Tool, serde_json::Error> {
        serde_json::from_value(self.wire())
    }
}

/// `tools/list` entries of a set of tools.
pub fn wire_list(tools: &[ToolSpec]) -> Vec<Value> {
    tools.iter().map(ToolSpec::wire).collect()
}

/// An object schema: no extra properties, the listed ones required.
pub fn schema(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required, "additionalProperties": false })
}

/// Optional arguments of a tool that makes a revision: what the user asked for and the model's id, kept with the
/// revision (`mosio commit --prompt --model`). A secret in a prompt is refused (`E_SECRET_IN_TEXT`).
pub fn prompt_prop() -> Value {
    json!({ "type": "array", "maxItems": 20, "items": {"type":"string","minLength":1,"maxLength":2000},
        "description": "optional: the user request(s) that led to this change, in the user's words (never a key, token or password); shown in `mosio log`" })
}

pub fn model_prop() -> Value {
    json!({ "type": "string", "maxLength": 128, "description": "optional: the id of the model making the change, e.g. claude-sonnet-4-5" })
}

pub fn scene_id_prop() -> Value {
    json!({ "type": "string", "minLength": 1, "maxLength": 64, "description": "scene id from mosio.json" })
}

pub fn message_prop() -> Value {
    json!({ "type": "string", "maxLength": 200, "description": "revision message (default: a summary of the change)" })
}

pub fn base_tree_prop() -> Value {
    json!({ "type": "string", "maxLength": 128, "description": "optional: the `tree` token from get_project or an earlier write; the write is refused (E_REVISION_CONFLICT) if the project changed since" })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Vec<ToolSpec> {
        direct::direct_tools(&direct::DirectContext {
            registry_items: "100".into(),
            registry_categories: "a (1)".into(),
            create_project_schema: schema(json!({}), &[]),
            extra: vec![],
        })
    }

    #[test]
    fn names_are_unique_and_every_tool_is_documented() {
        let tools = all();
        let mut names: Vec<_> = tools.iter().map(|t| t.name).collect();
        names.sort();
        let n = names.len();
        names.dedup();
        assert_eq!(names.len(), n, "duplicate tool name");
        for t in &tools {
            assert_eq!(t.input_schema["type"], "object", "{}", t.name);
            assert!(t.description.len() > 40, "{} has no agent-facing description", t.name);
        }
    }

    #[test]
    fn wire_form_is_an_mcp_tool_with_annotations() {
        let t = ToolSpec { name: "x", title: "X", description: "d".into(), read_only: true, input_schema: schema(json!({}), &[]) };
        let w = t.wire();
        assert_eq!(w["name"], "x");
        assert_eq!(w["annotations"]["readOnlyHint"], true);
        assert_eq!(w["annotations"]["destructiveHint"], false);
        assert_eq!(w["inputSchema"]["additionalProperties"], false);
    }

    #[cfg(feature = "rmcp")]
    #[test]
    fn every_tool_converts_to_an_rmcp_tool() {
        for t in all() {
            let r = t.to_rmcp().unwrap_or_else(|e| panic!("{}: {e}", t.name));
            assert_eq!(r.name, t.name);
        }
    }
}
