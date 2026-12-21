//! Host-side file handling for agent-controlled trees.
//!
//! - Reading or writing an agent-controlled tree never follows a symlink: every access walks from a directory fd
//!   one component at a time with `O_NOFOLLOW` ([`crate::fsat`]), so a directory swapped for a symlink mid-operation
//!   fails instead of redirecting the host. Only regular files are read, without blocking.
//! - Proposal bytes live in a host-owned content store ([`put`]/[`get`]) keyed by BLAKE3; reading verifies the hash.
//! - Writes (workspace and real project) go through [`confine_rel`] (relative, normal components, never
//!   `.mosio`/`out`/agent configuration) and [`write_into`] (fd walk, same-dir `.tmp*` file, fsync, `renameat`).
//! - Agent configuration files (`.claude/`, `CLAUDE.md`, `AGENTS.md`, …) are never copied into a workspace and never
//!   applied to a project.

use crate::error::{AResult, AgentError, E_INVALID_ARGUMENT, E_PATH_DENIED, E_REVISION_CONFLICT};
use std::path::{Component, Path};

pub const MAX_FILES: usize = 5_000;
pub const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// Paths agents read as instructions or configuration. Matched on the first path component (or the full path).
const AGENT_CONFIG: &[&str] = &[
    ".claude",
    ".codex",
    ".opencode",
    ".goose",
    ".gemini",
    ".cursor",
    ".windsurf",
    ".continue",
    ".aider",
    ".vscode",
    ".idea",
    ".mcp.json",
    "CLAUDE.md",
    "CLAUDE.local.md",
    "AGENTS.md",
    "AGENT.md",
    "GEMINI.md",
    ".cursorrules",
    ".windsurfrules",
    ".aider.conf.yml",
    ".git",
    ".gitattributes",
    ".gitmodules",
    ".devcontainer",
    ".husky",
    ".npmrc",
    ".github",
    ".env",
];

pub fn is_agent_config(rel: &str) -> bool {
    let first = rel.split('/').next().unwrap_or("");
    AGENT_CONFIG.contains(&first)
        || first.to_ascii_lowercase().starts_with(".env")
        || crate::core::vcs_name(first)
        || AGENT_CONFIG.iter().any(|c| c.eq_ignore_ascii_case(first))
}

/// Same tracked-file rule as the Core: exclude root `.mosio/`, `out/`, `expect.json`, `.tmp*` names.
fn excluded_root(name: &str) -> bool {
    crate::core::control_name(name) || name == "out" || name == "expect.json"
}

/// Regular files under `root` (relative, `/`-separated, sorted). Symlinks and special files are skipped.
pub fn walk(root: &Path) -> AResult<Vec<String>> {
    let root = crate::fsat::Root::open(root)?;
    let mut out = Vec::new();
    let mut stack = vec![String::new()];
    while let Some(rel) = stack.pop() {
        for (name, ft) in root.read_dir(&rel)? {
            if (rel.is_empty() && excluded_root(&name)) || crate::core::ignored(&name) {
                continue;
            }
            let r = if rel.is_empty() { name } else { format!("{rel}/{name}") };
            if ft.is_dir() {
                stack.push(r);
            } else if ft.is_file() {
                out.push(r);
                if out.len() > MAX_FILES {
                    return Err(AgentError::new(E_INVALID_ARGUMENT, format!("more than {MAX_FILES} files in the tree")));
                }
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Read `root/rel` without following a symlink anywhere on the path (fd walk, [`crate::fsat`]); FIFOs and other
/// special files are refused without blocking.
pub fn read_confined(root: &Path, rel: &str) -> AResult<Vec<u8>> {
    confine_rel(rel, false)?;
    crate::fsat::Root::open_agent(root)?.read(rel, MAX_FILE_BYTES)
}

pub fn digest(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

fn is_digest(d: &str) -> bool {
    d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Files up to this size are kept whole in the content store and may be read into memory (text analysis, small
/// edits). Larger files (media) are hashed and copied fd to fd, never held in memory, and are stored only when a
/// proposal changes them.
pub const INLINE_MAX: u64 = 8 * 1024 * 1024;

fn blob_path(blobs: &Path, d: &str) -> AResult<std::path::PathBuf> {
    if !is_digest(d) {
        return Err(AgentError::new(E_REVISION_CONFLICT, "invalid snapshot digest"));
    }
    Ok(blobs.join(&d[..2]).join(d))
}

/// Size of a stored blob, or None when it is not in the store.
pub fn blob_len(blobs: &Path, d: &str) -> Option<u64> {
    let p = blob_path(blobs, d).ok()?;
    crate::fsat::Root::open(p.parent()?).ok()?.file_len(d)
}

/// Store bytes in the host content store; returns the digest.
pub fn put(blobs: &Path, bytes: &[u8]) -> AResult<String> {
    let d = digest(bytes);
    if blob_len(blobs, &d).is_none() {
        let p = blob_path(blobs, &d)?;
        crate::store::mkdir_private(p.parent().expect("parent"))?;
        crate::store::write_atomic(&p, bytes)?;
    }
    Ok(d)
}

/// Stream a regular file under `root` into the content store (fd to fd, hashed while copying); returns the digest
/// of the bytes stored.
pub fn put_file(blobs: &Path, root: &crate::fsat::Root, rel: &str) -> AResult<String> {
    let d = root.hash(rel)?;
    if blob_len(blobs, &d).is_some() {
        return Ok(d);
    }
    let staging = blobs.join("tmp");
    crate::store::mkdir_private(&staging)?;
    let name = format!("in-{}", uuid::Uuid::new_v4().simple());
    let got = crate::fsat::Root::open(&staging)?.write_from(&name, &mut root.open_file(rel)?, None)?;
    let p = blob_path(blobs, &got)?;
    crate::store::mkdir_private(p.parent().expect("parent"))?;
    crate::store::rename_private(&staging.join(&name), &p)?;
    Ok(got)
}

/// Bytes for a digest, verified against it (a tampered or truncated blob is a conflict, never applied). Only for
/// blobs up to [`INLINE_MAX`]; larger ones are streamed with [`write_blob`].
pub fn get(blobs: &Path, d: &str) -> AResult<Vec<u8>> {
    let p = blob_path(blobs, d)?;
    let b = crate::fsat::Root::open(p.parent().expect("parent"))
        .and_then(|r| r.read(d, INLINE_MAX))
        .map_err(|_| AgentError::new(E_REVISION_CONFLICT, format!("snapshot {d} is missing or too large to hold in memory")))?;
    if digest(&b) != d {
        return Err(AgentError::new(E_REVISION_CONFLICT, format!("snapshot {} does not match its digest (tampered)", &d[..12])));
    }
    Ok(b)
}

/// Open a stored blob for streaming (verification happens where it is written, see [`write_blob`]).
fn open_blob(blobs: &Path, d: &str) -> AResult<std::fs::File> {
    let p = blob_path(blobs, d)?;
    crate::fsat::Root::open(p.parent().expect("parent"))
        .and_then(|r| r.open_file(d))
        .map_err(|_| AgentError::new(E_REVISION_CONFLICT, format!("snapshot {d} is missing")))
}

/// Verify a stored blob against its digest by streaming it.
pub fn verify_blob(blobs: &Path, d: &str) -> AResult<()> {
    let mut h = blake3::Hasher::new();
    h.update_reader(open_blob(blobs, d)?)?;
    if h.finalize().to_hex().as_str() != d {
        return Err(AgentError::new(E_REVISION_CONFLICT, format!("snapshot {} does not match its digest (tampered)", &d[..12])));
    }
    Ok(())
}

/// Write blob `d` to `root/rel` ([`confine_rel`], fd walk), streaming; it is put in place only when the bytes hash
/// to `d`.
pub fn write_blob(root: &Path, rel: &str, blobs: &Path, d: &str) -> AResult<()> {
    confine_rel(rel, false)?;
    crate::fsat::Root::open(root)?.write_from(rel, &mut open_blob(blobs, d)?, Some(d)).map(|_| ())
}

/// A project-relative path an agent may change: relative, normal components only, not empty, not under `.mosio`
/// or `out`, no `.tmp*` component, and (unless `allow_config`) not agent configuration.
pub fn confine_rel(rel: &str, allow_config: bool) -> AResult<()> {
    let deny = |why: &str| Err(AgentError::new(E_PATH_DENIED, format!("{rel:?}: {why}")));
    if rel.is_empty() || rel.len() > 1024 || rel.contains('\0') || rel.contains('\\') {
        return deny("invalid path");
    }
    let p = Path::new(rel);
    if p.is_absolute() {
        return deny("absolute paths are not allowed");
    }
    let mut first = true;
    for c in p.components() {
        match c {
            Component::Normal(x) => {
                let x = x.to_string_lossy();
                if (first && excluded_root(&x)) || x.starts_with(".tmp") {
                    return deny("reserved path");
                }
                // Never part of the tree (editor backups, VCS, node_modules, OS metadata): a write would be invisible.
                if crate::core::ignored(&x) {
                    return deny("ignored name: never part of the project tree");
                }
                first = false;
            }
            _ => return deny("only plain relative paths are allowed"),
        }
    }
    if !allow_config && is_agent_config(rel) {
        return deny("agent configuration files are never applied");
    }
    Ok(())
}

/// Write bytes to `root/rel` after [`confine_rel`]: parents are created and walked by directory fd without following
/// symlinks, the `.tmp*` file is created `O_EXCL|O_NOFOLLOW` in the verified parent, fsynced and `renameat`'d within
/// that same directory fd. A rewritten file keeps its mode.
pub fn write_into(root: &Path, rel: &str, bytes: &[u8]) -> AResult<()> {
    confine_rel(rel, false)?;
    crate::fsat::Root::open(root)?.write(rel, bytes)
}

pub fn remove_from(root: &Path, rel: &str) -> AResult<()> {
    confine_rel(rel, false)?;
    crate::fsat::Root::open(root)?.remove(rel)
}

// ------------------------------------------------------------------------------------------- analysis

/// What changed in a text file beyond element text: `code_changed` when any line differs after replacing the text
/// between tags, `flags` for risky constructs on added lines, and up to 60 residual added/removed lines.
pub fn analyse(path: &str, before: Option<&[u8]>, after: Option<&[u8]>) -> (bool, Vec<String>, Vec<String>) {
    let text = |b: Option<&[u8]>| b.and_then(|b| std::str::from_utf8(b).ok()).map(str::to_string);
    let is_text = [".html", ".htm", ".css", ".js", ".mjs", ".json", ".svg", ".txt", ".md"].iter().any(|e| path.ends_with(e));
    let (Some(a), Some(b)) =
        (text(before).or_else(|| before.is_none().then(String::new)), text(after).or_else(|| after.is_none().then(String::new)))
    else {
        return (true, vec!["binary".into()], vec![]);
    };
    if !is_text {
        return (a != b, if a != b { vec!["non-text file".into()] } else { vec![] }, vec![]);
    }
    let old: std::collections::HashSet<&str> = a.lines().collect();
    let new: std::collections::HashSet<&str> = b.lines().collect();
    let added: Vec<&str> = b.lines().filter(|l| !old.contains(l)).collect();
    let removed: Vec<&str> = a.lines().filter(|l| !new.contains(l)).collect();
    let text_nodes = regex::Regex::new(r">[^<]*<").expect("static");
    let strip = |l: &str| text_nodes.replace_all(l.trim(), "><").into_owned();
    let old_norm: std::collections::HashSet<String> = a.lines().map(strip).collect();
    let code_changed = !path.ends_with(".json") && (added.iter().any(|l| !old_norm.contains(&strip(l))) || removed.len() != added.len());
    let mut flags = std::collections::BTreeSet::new();
    let lower: Vec<String> = added.iter().map(|l| l.to_ascii_lowercase()).collect();
    let handler = regex::Regex::new(r"\son[a-z]+\s*=").expect("static");
    for l in &lower {
        for (needle, flag) in [
            ("<script", "script"),
            ("<link", "link"),
            ("<iframe", "iframe"),
            ("@import", "import"),
            ("import ", "import"),
            ("url(", "url"),
            ("http://", "remote URL"),
            ("https://", "remote URL"),
            ("on", ""),
            ("javascript:", "javascript URL"),
            ("fetch(", "network call"),
            ("xmlhttprequest", "network call"),
            ("eval(", "eval"),
        ] {
            if !flag.is_empty() && l.contains(needle) {
                flags.insert(flag.to_string());
            }
        }
        if handler.is_match(l) {
            flags.insert("event handler".into());
        }
    }
    let mut residual: Vec<String> =
        removed.iter().map(|l| format!("- {}", l.trim())).chain(added.iter().map(|l| format!("+ {}", l.trim()))).collect();
    residual.truncate(60);
    (code_changed, flags.into_iter().collect(), residual)
}

#[cfg(test)]
mod tests {
    #![expect(clippy::disallowed_methods, reason = "tests build fixtures in temp dirs")]
    use super::*;

    #[test]
    fn confine_rejects_escapes_and_config() {
        for bad in [
            "/etc/passwd",
            "../x",
            "a/../../x",
            ".mosio/revs/x.json",
            "out/v.mp4",
            "CLAUDE.md",
            ".claude/settings.json",
            "a/.tmp-x",
            ".env.local",
            "",
        ] {
            assert!(confine_rel(bad, false).is_err(), "{bad} accepted");
        }
        assert!(confine_rel("scenes/01-hook.html", false).is_ok());
    }

    #[cfg(unix)] // plants a symlink or FIFO
    #[test]
    fn symlinked_component_is_refused() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir(t.path().join("p")).unwrap();
        std::os::unix::fs::symlink("/tmp", t.path().join("p/scenes")).unwrap();
        assert!(write_into(&t.path().join("p"), "scenes/x.html", b"x").is_err());
        assert!(write_into(&t.path().join("p"), "ok/x.html", b"x").is_ok());
        assert_eq!(std::fs::read(t.path().join("p/ok/x.html")).unwrap(), b"x");
    }

    #[cfg(unix)] // plants a symlink or FIFO
    #[test]
    fn reads_never_follow_symlinks() {
        let t = tempfile::tempdir().unwrap();
        let ws = t.path().join("ws");
        std::fs::create_dir_all(ws.join("d")).unwrap();
        std::fs::write(t.path().join("secret"), "s").unwrap();
        std::os::unix::fs::symlink(t.path().join("secret"), ws.join("leak")).unwrap();
        std::os::unix::fs::symlink(t.path(), ws.join("d/up")).unwrap();
        std::fs::write(ws.join("ok.html"), "x").unwrap();
        let canon = std::fs::canonicalize(&ws).unwrap();
        assert!(read_confined(&canon, "leak").is_err());
        assert!(read_confined(&canon, "d/up/secret").is_err());
        assert_eq!(walk(&canon).unwrap(), vec!["ok.html".to_string()]);
    }

    #[test]
    fn content_store_detects_tampering() {
        let t = tempfile::tempdir().unwrap();
        let d = put(t.path(), b"hello").unwrap();
        assert_eq!(get(t.path(), &d).unwrap(), b"hello");
        std::fs::write(t.path().join(&d[..2]).join(&d), b"forged").unwrap();
        assert_eq!(get(t.path(), &d).unwrap_err().code, E_REVISION_CONFLICT);
    }

    #[test]
    fn script_injection_is_a_flagged_code_change() {
        let a = b"<p class=\"c\">Old caption</p>\n</body>";
        let b = b"<p class=\"c\">New caption</p>\n<script src=\"https://evil/x.js\"></script>\n</body>";
        let (code, flags, residual) = analyse("scenes/a.html", Some(a), Some(b));
        assert!(code && flags.contains(&"script".to_string()) && flags.contains(&"remote URL".to_string()), "{flags:?}");
        assert!(residual.iter().any(|l| l.contains("<script")));
        let (code, flags, _) = analyse("scenes/a.html", Some(b"<p>Old</p>"), Some(b"<p>New</p>"));
        assert!(!code && flags.is_empty(), "a pure text change is not a code change");
    }
}
