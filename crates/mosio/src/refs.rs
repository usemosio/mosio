//! Refs, HEAD, reflogs and take metadata of the v2 revision store (`mosio.revision/2`).
//!
//! Layout below `.mosio/` (all of it project-owned state, read without following links and size-capped):
//!
//! ```text
//! HEAD                          "ref: refs/heads/<name>"  (a take is a head)  or a bare revision id (detached)
//! refs/heads/<name>             "<16 hex>"   the tip of a take
//! refs/tags/<name>              "<16 hex>"   an approved revision; never moved, kept by gc
//! takes/<name>.json             `mosio.take/1`: title, goal, base, state; dropped ones move to takes/dropped/
//! logs/refs/heads/<name>.jsonl  the reflog: one line per move of the ref; dropped ones move to logs/dropped/
//! logs/HEAD.jsonl               the reflog of a detached HEAD
//! ```
//!
//! Every write happens under the project lock. A move of a ref is: the revision record, then the reflog line, then the
//! ref file. A crash between the last two leaves one extra reflog line whose `new` was never applied, never a ref
//! without a log line; readers ([`effective`]) ignore such a tail.

use crate::revision::{Author, Conflict, MAX_REVISION_BYTES, atomic_write, is_rev_id, read_small};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const HEAD_FILE: &str = ".mosio/HEAD";
/// The take a new project starts on.
pub const DEFAULT_TAKE: &str = "main";
pub const MAX_REF_NAME: usize = 64;
pub const TAKE_SCHEMA: &str = "mosio.take/1";
const MAX_REF_BYTES: u64 = 256;

/// A take or tag name: lower-case letters, digits, `.`, `_`, `-`; starts with a letter or digit; at most 64
/// characters; no `..`, no `.lock` suffix, no trailing `.`; not 16 hex digits (that is a revision id). No `/`, so a
/// name is always one file and never a directory/file clash; lower case only, so two names never differ by case on a
/// case-insensitive disk.
pub fn check_ref_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= MAX_REF_NAME
        && name.bytes().next().is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
        && !name.contains("..")
        && !name.ends_with(".lock")
        && !name.ends_with('.')
        && !is_rev_id(name);
    ensure!(
        ok,
        "E_REF_NAME: {name:?} is not a valid take or tag name (lower-case letters, digits, '.', '_' and '-', starting with a letter or digit, at most {MAX_REF_NAME} characters, not 16 hex digits)"
    );
    Ok(())
}

/// What `.mosio/HEAD` holds.
#[derive(Debug, Clone, PartialEq)]
pub enum Head {
    /// no HEAD file (a store with no revision yet)
    Unset,
    Branch(String),
    Detached(String),
    /// something that is neither (damaged)
    Invalid(String),
}

pub fn read_head(dir: &Path) -> Head {
    let Some(b) = read_small(dir, HEAD_FILE, MAX_REF_BYTES) else { return Head::Unset };
    let t = String::from_utf8_lossy(&b).trim().to_string();
    if let Some(name) = t.strip_prefix("ref: refs/heads/") {
        return if check_ref_name(name).is_ok() { Head::Branch(name.to_string()) } else { Head::Invalid(t) };
    }
    if is_rev_id(&t) {
        Head::Detached(t)
    } else if t.is_empty() {
        Head::Unset
    } else {
        Head::Invalid(t)
    }
}

pub fn write_head_branch(dir: &Path, name: &str) -> Result<()> {
    check_ref_name(name)?;
    atomic_write(dir, &dir.join(HEAD_FILE), format!("ref: refs/heads/{name}\n").as_bytes())
}

/// The value of a ref, `None` when it does not exist or is not a revision id.
pub fn read_ref(dir: &Path, kind: &str, name: &str) -> Option<String> {
    debug_assert!(matches!(kind, "heads" | "tags"));
    check_ref_name(name).ok()?;
    let b = read_small(dir, &format!(".mosio/refs/{kind}/{name}"), MAX_REF_BYTES)?;
    Some(String::from_utf8_lossy(&b).trim().to_string()).filter(|s| is_rev_id(s))
}

/// The revision HEAD names: the tip of its take, or the detached id. A detached value is returned as written when it
/// is not an id (`mosio media`'s precondition check compares text), so callers that need an id use [`head_tip`].
pub fn head_text(dir: &Path) -> Option<String> {
    let b = read_small(dir, HEAD_FILE, MAX_REF_BYTES)?;
    let t = String::from_utf8_lossy(&b).trim().to_string();
    match t.strip_prefix("ref: refs/heads/") {
        Some(name) => read_ref(dir, "heads", name),
        None => Some(t).filter(|s| !s.is_empty() && !s.starts_with("ref:")),
    }
}

pub fn head_tip(dir: &Path) -> Option<String> {
    head_text(dir).filter(|s| is_rev_id(s))
}

/// Move a ref from `old` to `new` (`None` = it must not exist yet). The expected old value is checked here, under the
/// project lock, so a caller that read the ref earlier cannot overwrite a newer value (`E_REVISION_CONFLICT`, kind
/// `ref`).
pub fn update_ref(dir: &Path, kind: &str, name: &str, old: Option<&str>, new: &str) -> Result<()> {
    check_ref_name(name)?;
    ensure!(is_rev_id(new), "E_REVISION: {new:?} is not a revision id");
    let cur = read_ref(dir, kind, name);
    if cur.as_deref() != old {
        return Err(Conflict { kind: "ref", base: old.unwrap_or("none").to_string(), current: cur.unwrap_or_else(|| "none".into()) }.into());
    }
    atomic_write(dir, &dir.join(format!(".mosio/refs/{kind}/{name}")), format!("{new}\n").as_bytes())
}

pub fn delete_ref(dir: &Path, kind: &str, name: &str) -> Result<()> {
    check_ref_name(name)?;
    crate::safefs::Root::open(dir)?.remove_file(Path::new(&format!(".mosio/refs/{kind}/{name}")))
}

/// `(name, tip)` of every valid ref of `kind`, by name.
pub fn list_refs(dir: &Path, kind: &str) -> Vec<(String, String)> {
    let names = crate::safefs::Root::open(dir).and_then(|r| r.list(Path::new(&format!(".mosio/refs/{kind}")))).unwrap_or_default();
    let mut out: Vec<(String, String)> = names.into_iter().filter_map(|n| read_ref(dir, kind, &n).map(|t| (n, t))).collect();
    out.sort();
    out
}

/// Every name in `refs/<kind>/`, valid or not (fsck reports the damaged ones).
pub fn raw_ref_names(dir: &Path, kind: &str) -> Vec<String> {
    crate::safefs::Root::open(dir).and_then(|r| r.list(Path::new(&format!(".mosio/refs/{kind}")))).unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------------- reflog

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ReflogEntry {
    pub old: Option<String>,
    pub new: String,
    /// commit, snapshot, rollback, merge, migrate, undo, take-new, take-keep
    pub event: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<Author>,
    pub at: u64,
    #[serde(default)]
    pub msg: String,
}

/// Events that make a revision (as opposed to moving a ref onto an existing one).
pub fn creates_revision(event: &str) -> bool {
    !matches!(event, "undo" | "take-new" | "take-keep" | "switch")
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// The reflog file of the ref HEAD currently names.
pub fn log_rel(head: &Head) -> String {
    match head {
        Head::Branch(n) => branch_log_rel(n),
        _ => ".mosio/logs/HEAD.jsonl".to_string(),
    }
}

pub fn branch_log_rel(name: &str) -> String {
    format!(".mosio/logs/refs/heads/{name}.jsonl")
}

/// The lines of a reflog that parse (a damaged line is skipped here; fsck reports it).
pub fn read_reflog(dir: &Path, rel: &str) -> Vec<ReflogEntry> {
    read_small(dir, rel, MAX_REVISION_BYTES)
        .map(|b| String::from_utf8_lossy(&b).lines().filter_map(|l| serde_json::from_str(l).ok()).collect())
        .unwrap_or_default()
}

pub fn append_reflog(dir: &Path, rel: &str, e: &ReflogEntry) -> Result<()> {
    let mut text = read_small(dir, rel, MAX_REVISION_BYTES).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n'); // a torn last line is closed, never merged with the next entry
    }
    text.push_str(&serde_json::to_string(e)?);
    text.push('\n');
    atomic_write(dir, &dir.join(rel), text.as_bytes())
}

/// The entries that really happened to a ref whose tip is `tip`: everything up to its last line that names `tip`. A
/// trailing line whose `new` was never applied (a crash between the log line and the ref write) is dropped.
pub fn effective(entries: &[ReflogEntry], tip: Option<&str>) -> Vec<ReflogEntry> {
    match tip {
        Some(t) => match entries.iter().rposition(|e| e.new == t) {
            Some(i) => entries[..=i].to_vec(),
            None => entries.to_vec(),
        },
        None => entries.to_vec(),
    }
}

/// `main@{2}`: the ref and how many moves back (0 = the tip). `None` when `s` is not a selector.
pub fn parse_selector(s: &str) -> Result<Option<(String, usize)>> {
    let Some((name, rest)) = s.split_once("@{") else { return Ok(None) };
    let bad = || anyhow::anyhow!("E_REFLOG_SELECTOR: {s:?} is not NAME@{{N}} (for example main@{{2}}, HEAD@{{0}})");
    let n = rest.strip_suffix('}').ok_or_else(bad)?;
    ensure!(!n.is_empty() && n.len() <= 6 && n.bytes().all(|b| b.is_ascii_digit()), bad());
    ensure!(name == "HEAD" || check_ref_name(name).is_ok(), bad());
    Ok(Some((name.to_string(), n.parse().map_err(|_| bad())?)))
}

// ------------------------------------------------------------------------------------------------------ takes

/// The sidecar of a take (`.mosio/takes/<name>.json`). The ref is the truth; this is the story around it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TakeMeta {
    pub schema: String,
    pub name: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub goal: Option<String>,
    pub created_unix: u64,
    #[serde(default)]
    pub created_by: Option<Author>,
    /// the revision it forked from
    #[serde(default)]
    pub base: Option<String>,
    /// the take it forked from (where `take keep` puts it by default)
    #[serde(default)]
    pub base_take: Option<String>,
    /// open, kept or dropped
    pub state: String,
    #[serde(default)]
    pub kept_into: Option<String>,
}

pub fn take_rel(name: &str) -> String {
    format!(".mosio/takes/{name}.json")
}

pub fn read_take(dir: &Path, name: &str) -> Option<TakeMeta> {
    check_ref_name(name).ok()?;
    serde_json::from_slice(&read_small(dir, &take_rel(name), 1 << 20)?).ok()
}

pub fn write_take(dir: &Path, t: &TakeMeta) -> Result<()> {
    check_ref_name(&t.name)?;
    atomic_write(dir, &dir.join(take_rel(&t.name)), &serde_json::to_vec_pretty(t)?)
}

/// Move a file below `.mosio/` (both paths relative to the project), creating the target directory.
pub fn move_state(dir: &Path, from: &str, to: &str) -> Result<()> {
    let root = crate::safefs::Root::open(dir)?;
    if root.ident(Path::new(from))?.is_none() {
        return Ok(());
    }
    root.rename(Path::new(from), Path::new(to)).with_context(|| format!("moving {from}"))
}

pub fn check_text(what: &str, s: &str, max: usize) -> Result<()> {
    if s.chars().count() > max || s.chars().any(char::is_control) {
        bail!("E_ARGS: {what} must be at most {max} printable characters");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ref_names_follow_the_rules() {
        let (long, too_long) = ("x".repeat(64), "x".repeat(65));
        for ok in ["main", "intro-b", "v1.2", "a", "0day", "take_3", long.as_str()] {
            assert!(check_ref_name(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "Main",
            "-x",
            ".x",
            "_x",
            "a b",
            "a/b",
            "a..b",
            "x.lock",
            "x.",
            "a@{1}",
            "a~b",
            "a^b",
            "a:b",
            "a?b",
            "a[b",
            "a\\b",
            "HEAD",
            "0123456789abcdef",
            "é",
            too_long.as_str(),
            "a\nb",
        ] {
            let e = check_ref_name(bad).unwrap_err().to_string();
            assert!(e.starts_with("E_REF_NAME"), "{bad:?}: {e}");
        }
        assert!(check_ref_name("0123456789abcde").is_ok(), "15 hex digits is a name, 16 is an id");
    }

    #[test]
    fn selectors_parse_and_malformed_ones_are_typed_errors() {
        assert_eq!(parse_selector("main@{2}").unwrap(), Some(("main".into(), 2)));
        assert_eq!(parse_selector("HEAD@{0}").unwrap(), Some(("HEAD".into(), 0)));
        assert_eq!(parse_selector("0123456789abcdef").unwrap(), None);
        assert_eq!(parse_selector("main").unwrap(), None);
        for bad in ["main@{}", "main@{x}", "main@{1", "Bad@{1}", "main@{-1}", "main@{1234567}"] {
            assert!(parse_selector(bad).unwrap_err().to_string().starts_with("E_REFLOG_SELECTOR"), "{bad}");
        }
    }

    fn e(old: Option<&str>, new: &str, event: &str) -> ReflogEntry {
        ReflogEntry { old: old.map(String::from), new: new.into(), event: event.into(), author: None, at: 1, msg: String::new() }
    }

    #[test]
    fn a_crashed_tail_is_not_part_of_the_effective_log() {
        let l = vec![e(None, "a", "commit"), e(Some("a"), "b", "commit"), e(Some("b"), "c", "commit")];
        assert_eq!(effective(&l, Some("b")).len(), 2);
        assert_eq!(effective(&l, Some("c")).len(), 3);
        assert_eq!(effective(&l, Some("zz")).len(), 3, "a tip the log never names leaves it whole (fsck reports it)");
        assert!(creates_revision("rollback") && creates_revision("commit") && !creates_revision("undo"));
    }
}
