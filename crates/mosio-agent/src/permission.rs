//! Permission Engine.
//!
//! Every action an agent can take is classified into a [`Class`]. The policy maps a class to Allow / Ask / Deny.
//! "Ask" creates a human approval request with an expiry; an unanswered request resolves as denied. Session-scoped
//! "always" grants are remembered per session only, and never for classes that write the real project.
//! Model output and tool results are untrusted: paths are confined to a root, sizes are bounded, ids are validated.

use crate::error::{AResult, AgentError, E_PATH_DENIED};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    /// Reads project state, previews, diagnostics.
    Read,
    /// Changes the session's own working copy (never the real project): proposals, artifacts drafts.
    WriteWorkspace,
    /// Changes the real project or its revision history (apply a proposal, rollback).
    WriteProject,
    /// Long or expensive Core work (full export).
    Render,
    /// Network access requested by an agent's own tool (fetch).
    Network,
    /// Arbitrary command execution requested by an agent's own tool.
    Execute,
    /// An agent's own tool touching anything outside its workspace, or not saying where.
    /// Denied by default and never grantable "always".
    Escape,
    /// Anything an agent reports that does not map to a known kind.
    Other,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    Allow,
    Ask,
    Deny,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Policy {
    pub read: Rule,
    pub write_workspace: Rule,
    pub write_project: Rule,
    pub render: Rule,
    pub network: Rule,
    pub execute: Rule,
    #[serde(default = "deny")]
    pub escape: Rule,
    pub other: Rule,
    /// Seconds an approval request stays open before it resolves as denied.
    pub approval_ttl_s: u64,
}

impl Default for Policy {
    fn default() -> Self {
        Policy {
            read: Rule::Allow,
            write_workspace: Rule::Allow,
            write_project: Rule::Ask,
            render: Rule::Ask,
            network: Rule::Ask,
            execute: Rule::Deny,
            escape: Rule::Deny,
            other: Rule::Ask,
            approval_ttl_s: 300,
        }
    }
}

impl Policy {
    pub fn rule(&self, c: Class) -> Rule {
        match c {
            Class::Read => self.read,
            Class::WriteWorkspace => self.write_workspace,
            Class::WriteProject => self.write_project,
            Class::Render => self.render,
            Class::Network => self.network,
            Class::Execute => self.execute,
            Class::Escape => self.escape,
            Class::Other => self.other,
        }
    }

    /// Classes for which an "always allow" grant is never honoured: each real-project write needs its own approval.
    pub fn always_allowed(c: Class) -> bool {
        !matches!(c, Class::WriteProject | Class::Execute | Class::Escape)
    }
}

fn deny() -> Rule {
    Rule::Deny
}

/// Map an ACP `ToolKind` reported by the agent to a class. `in_workspace` must be false when the request names no
/// location at all: an unlocated read or edit is treated as outside the workspace.
pub fn classify_acp_kind(kind: &str, in_workspace: bool) -> Class {
    match kind {
        "think" => Class::Read,
        "read" | "search" if in_workspace => Class::Read,
        "edit" | "delete" | "move" if in_workspace => Class::WriteWorkspace,
        "read" | "search" | "edit" | "delete" | "move" => Class::Escape,
        "fetch" => Class::Network,
        "execute" => Class::Execute,
        _ => Class::Other,
    }
}

/// Session grant key for "always" answers: class, kind and the exact locations (a grant never
/// widens to other paths).
pub fn grant_key(class: Class, kind: &str, locations: &[String]) -> String {
    let mut l = locations.to_vec();
    l.sort();
    format!("acp:{class:?}:{kind}:{}", l.join("|")).to_lowercase()
}

/// Resolve a path supplied by an agent against `root` and prove it stays inside: no `..` escapes, no NUL bytes,
/// and no symlink (existing prefix) resolving outside. Absolute paths must already be under the root.
#[expect(clippy::disallowed_methods, reason = "human/UI-supplied paths (project files, attachments); agent paths use confine_lexical")]
pub fn confine(root: &Path, requested: &str) -> AResult<PathBuf> {
    let deny = |why: &str| Err(AgentError::new(E_PATH_DENIED, format!("{requested:?}: {why}")));
    if requested.is_empty() || requested.contains('\0') || requested.len() > 4096 {
        return deny("invalid path");
    }
    let given = root;
    let root = std::fs::canonicalize(root).map_err(|e| AgentError::new(E_PATH_DENIED, format!("root: {e}")))?;
    let p = Path::new(requested);
    let rel: PathBuf = if p.is_absolute() {
        // the root as canonicalised, or as it was given (macOS temp dirs live under the /var -> /private/var link);
        // either way the result is checked against the canonical root below
        match p.strip_prefix(&root).or_else(|_| p.strip_prefix(given)) {
            Ok(r) => r.to_path_buf(),
            Err(_) => return deny("outside the session workspace"),
        }
    } else {
        p.to_path_buf()
    };
    let mut out = root.clone();
    for c in rel.components() {
        match c {
            Component::Normal(x) => out.push(x),
            Component::CurDir => {}
            _ => return deny("path traversal is not allowed"),
        }
    }
    // The deepest existing ancestor must canonicalize inside the root (defeats symlinks pointing out).
    let mut probe = out.clone();
    while !probe.exists() {
        if !probe.pop() {
            break;
        }
    }
    let real = std::fs::canonicalize(&probe).map_err(|e| AgentError::new(E_PATH_DENIED, e.to_string()))?;
    if !real.starts_with(&root) {
        return deny("resolves outside the session workspace");
    }
    if out.exists() && std::fs::symlink_metadata(&out).map(|m| m.file_type().is_symlink()).unwrap_or(false) {
        return deny("symlinks are not followed");
    }
    Ok(out)
}

/// An agent-supplied path as a plain relative path under `root`, decided **lexically**: no `..`, no NUL, absolute
/// paths must start with the root (its given or canonical form). Nothing below the root is touched on disk, so the
/// answer reveals nothing about which host paths exist; symlinks are refused where the path is
/// used, by the directory-fd walk (`fsat`).
pub fn confine_lexical(root: &Path, requested: &str) -> AResult<String> {
    let deny = |why: &str| Err(AgentError::new(E_PATH_DENIED, format!("{requested:?}: {why}")));
    if requested.is_empty() || requested.contains('\0') || requested.len() > 4096 {
        return deny("invalid path");
    }
    let p = Path::new(requested);
    let rel = if p.is_absolute() {
        #[expect(clippy::disallowed_methods, reason = "canonicalizes the host-chosen root, never the agent's path")]
        let canon = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        match p.strip_prefix(root).or_else(|_| p.strip_prefix(&canon)) {
            Ok(r) => r.to_path_buf(),
            Err(_) => return deny("outside the session workspace"),
        }
    } else {
        p.to_path_buf()
    };
    let mut parts = Vec::new();
    for c in rel.components() {
        match c {
            Component::Normal(x) => parts.push(x.to_string_lossy().into_owned()),
            Component::CurDir => {}
            _ => return deny("path traversal is not allowed"),
        }
    }
    if parts.is_empty() {
        return deny("not a file path");
    }
    Ok(parts.join("/"))
}

/// Semantic ids and other short identifiers coming from agents.
pub fn valid_ident(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_/.:".contains(c)) && !s.contains("..")
}

#[cfg(test)]
mod tests {
    #![expect(clippy::disallowed_methods, reason = "tests build fixtures in temp dirs")]
    use super::*;

    #[test]
    fn confine_blocks_traversal_absolute_and_symlinks() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("ws");
        std::fs::create_dir_all(root.join("scenes")).unwrap();
        std::fs::write(root.join("scenes/a.html"), "x").unwrap();
        assert_eq!(confine_lexical(&root, "./scenes/a.html").unwrap(), "scenes/a.html");
        assert_eq!(confine_lexical(&root, &root.join("scenes/a.html").to_string_lossy()).unwrap(), "scenes/a.html");
        for bad in ["../x", "scenes/../../x", "/etc/passwd", "", "."] {
            assert!(confine_lexical(&root, bad).is_err(), "{bad}");
        }
        assert!(confine(&root, "scenes/a.html").is_ok());
        assert!(confine(&root, "scenes/new.html").is_ok());
        assert!(confine(&root, &root.join("scenes/a.html").to_string_lossy()).is_ok());
        assert_eq!(confine(&root, "../etc/passwd").unwrap_err().code, E_PATH_DENIED);
        assert_eq!(confine(&root, "scenes/../../x").unwrap_err().code, E_PATH_DENIED);
        assert_eq!(confine(&root, "/etc/passwd").unwrap_err().code, E_PATH_DENIED);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/etc", root.join("evil")).unwrap();
            assert_eq!(confine(&root, "evil/passwd").unwrap_err().code, E_PATH_DENIED);
        }
    }

    #[test]
    fn default_policy_is_conservative() {
        let p = Policy::default();
        assert_eq!(p.rule(Class::Execute), Rule::Deny);
        assert_eq!(p.rule(Class::WriteProject), Rule::Ask);
        assert_eq!(p.rule(Class::Read), Rule::Allow);
        assert!(!Policy::always_allowed(Class::WriteProject));
        assert_eq!(classify_acp_kind("edit", false), Class::Escape);
        assert_eq!(classify_acp_kind("read", false), Class::Escape);
        assert_eq!(classify_acp_kind("edit", true), Class::WriteWorkspace);
        assert_eq!(p.rule(Class::Escape), Rule::Deny);
        assert!(!Policy::always_allowed(Class::Escape));
        assert_ne!(grant_key(Class::Read, "read", &["/a".into()]), grant_key(Class::Read, "read", &["/b".into()]));
    }

    #[test]
    fn identifiers() {
        assert!(valid_ident("hook/title", 128));
        assert!(!valid_ident("a;rm -rf", 128));
        assert!(!valid_ident("../x", 128));
    }
}
