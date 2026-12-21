//! `mosio mcp`: serve Mosio to an agent CLI over MCP, and wire it into those CLIs.
//!
//! - `mosio mcp [--project DIR]` starts the stdio MCP server for DIR (default: the current directory). The server is
//!   `mosio-agent mcp-direct`, which reuses the Agent Host's confined file tools and Core revision path; this binary
//!   only locates it and replaces itself with it, so `mosio` stays free of an async runtime.
//! - `mosio mcp install` / `uninstall` merge a `mosio` server entry into the config of Claude Code, Codex and Cursor
//!   (user or project scope) and install every `skills/mosio-*` skill the kit ships for Claude Code (the core
//!   `mosio-engine` and its companions). Every change is idempotent, backed up first, and never touches another
//!   server's entry or a skill this tool did not install.
//!
//! Config formats (public docs, see docs/MCP.md): Claude Code `.mcp.json` / `~/.claude.json` `mcpServers`; Cursor
//! `.cursor/mcp.json` / `~/.cursor/mcp.json` `mcpServers`; Codex `~/.codex/config.toml` / `.codex/config.toml`
//! `[mcp_servers.<name>]`.

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

mod commands;
mod config;
mod skills;
#[cfg(test)]
mod tests;

pub use self::commands::*;
pub use self::config::*;
pub use self::skills::*;

/// The server name in every client's config.
pub const SERVER: &str = "mosio";
/// The Mosio Cloud MCP server `install` adds next to [`SERVER`] (a remote one, unless `--no-cloud`).
pub const CLOUD_SERVER: &str = "mosio-cloud";
/// The Mosio skill directory name under a Claude Code skills directory.
pub const SKILL: &str = "mosio-engine";
const MARKER: &str = ".mosio-skill.json";
/// The `installed_by` value of a marker this tool wrote.
const INSTALLED_BY: &str = "mosio mcp install";
/// Lock file in a skills directory, held while skills are installed or removed there.
const SKILLS_LOCK: &str = ".mosio-install.lock";
/// How long an install waits for another one to finish with the same skills directory.
const SKILLS_LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

#[derive(clap::Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct McpArgs {
    #[command(subcommand)]
    pub cmd: Option<McpCmd>,
    /// project directory the server works in (default: the current directory); it must hold a mosio.json
    #[arg(long)]
    pub project: Option<PathBuf>,
    /// let an empty project directory become a new project (otherwise the directory must already hold a mosio.json)
    #[arg(long)]
    pub allow_new: bool,
}

#[derive(clap::Subcommand)]
pub enum McpCmd {
    /// Add Mosio to Claude Code, Codex, Cursor and/or Antigravity (idempotent, backs up what it changes)
    Install(InstallArgs),
    /// Remove what `install` added (only the `mosio` entry and skills this tool installed)
    Uninstall(InstallArgs),
}

#[derive(clap::Args, Clone)]
pub struct InstallArgs {
    /// claude | codex | cursor | antigravity | all (all: the clients found on this machine)
    #[arg(long, default_value = "all")]
    pub client: String,
    /// user: the client's user-level config; project: the project directory's config
    #[arg(long, default_value = "user")]
    pub scope: String,
    /// print what would change and write nothing
    #[arg(long)]
    pub dry_run: bool,
    /// project directory for --scope project (default: the current directory)
    #[arg(long)]
    pub project: Option<PathBuf>,
    /// home directory holding the user-level configs (default: $HOME)
    #[arg(long)]
    pub home: Option<PathBuf>,
    /// symlink the skill instead of copying it
    #[arg(long)]
    pub link: bool,
    /// do not install or remove any Claude Code skill
    #[arg(long)]
    pub no_skill: bool,
    /// deprecated no-op: the recipes guide is part of the mosio-engine skill (kept so older scripts still work)
    #[arg(long)]
    pub no_recipes: bool,
    /// the Mosio kit (checkout or share directory with skills/), default: found next to this binary
    #[arg(long)]
    pub kit: Option<PathBuf>,
    /// replace a skill copy that has local edits (the old one is kept as <dir>.mosio-bak)
    #[arg(long)]
    pub force: bool,
    /// do not write --allow-new into the server entry (the agent can then only work in existing projects)
    #[arg(long)]
    pub no_allow_new: bool,
    /// the Mosio Cloud MCP server added next to `mosio` as `mosio-cloud` (voices, brands, social, ...; the client signs
    /// in itself): default `/mcp` on the origin of $MOSIO_ISSUER, else https://mcp.mosio.me/mcp
    #[arg(long)]
    pub cloud_url: Option<String>,
    /// do not add (or remove) the `mosio-cloud` server
    #[arg(long)]
    pub no_cloud: bool,
}

// ------------------------------------------------------------------------------------------------ model

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Client {
    Claude,
    Codex,
    Cursor,
    Antigravity,
}

impl Client {
    pub fn name(self) -> &'static str {
        match self {
            Client::Claude => "claude",
            Client::Codex => "codex",
            Client::Cursor => "cursor",
            Client::Antigravity => "antigravity",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scope {
    User,
    Project,
}

/// How a client launches the server.
#[derive(Clone, Debug, PartialEq)]
pub struct ServerSpec {
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Change {
    Created,
    Added,
    Updated,
    Unchanged,
    Removed,
    Absent,
}

impl Change {
    fn name(self) -> &'static str {
        match self {
            Change::Created => "create",
            Change::Added => "add",
            Change::Updated => "update",
            Change::Unchanged => "unchanged",
            Change::Removed => "remove",
            Change::Absent => "absent",
        }
    }
}
