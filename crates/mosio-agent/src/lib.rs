//! Mosio Agent Host.
//!
//! Layers (see docs/agent/ARCHITECTURE.md):
//! - ACP transport (`jsonrpc`) and ACP v1 client semantics (`acp`)
//! - Agent Provider Adapter (`provider`) and the deterministic test provider (`mock`)
//! - Agent Host: sessions, turns, recovery (`host`)
//! - Session Store and Event Journal (`store`)
//! - Context Manager (`context`), Permission Engine (`permission`), redaction (`redact`)
//! - Project Tool Registry (`tools`) over the Core CLI (`core`), exposed through MCP (`mcp`)
//! - Artifact Registry (`artifacts`) and Revision Integration (`proposals`)
//! - Host API for the Agent UI (`api`)

pub mod acp;
pub mod api;
pub mod artifacts;
pub mod authoring;
pub mod context;
pub mod core;
pub mod direct;
pub mod error;
#[cfg(unix)]
pub mod fsat;
// Windows: the same API over directory handles (mosio-winfs)
#[cfg(windows)]
#[path = "fsat_win.rs"]
pub mod fsat;
pub mod host;
pub mod jail;
pub mod jsonrpc;
pub mod log;
pub mod mcp;
pub mod mock;
pub mod notes_tools;
pub mod permission;
pub mod presence;
pub mod proposals;
pub mod provider;
pub mod redact;
pub mod snapshot;
pub mod store;
pub mod tools;
