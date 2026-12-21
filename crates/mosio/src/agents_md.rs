//! Agent instructions for a new project: `mosio init` writes a marked block into the project's `AGENTS.md`, and makes
//! sure `CLAUDE.md` imports it (`@AGENTS.md`), so an agent that opens the directory knows how to work with Mosio
//! without being told. Only the text between the markers is ever replaced; everything the person wrote around it is
//! kept, and running it again changes nothing.

use crate::revision::atomic_write;
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::path::Path;

pub const START: &str = "<!-- mosio:start -->";
pub const END: &str = "<!-- mosio:end -->";
pub const AGENTS: &str = "AGENTS.md";
pub const CLAUDE: &str = "CLAUDE.md";
const IMPORT: &str = "@AGENTS.md";
/// Instruction files are text a person reads; a larger one is not one, and is left alone.
const MAX_BYTES: u64 = 1 << 20;

/// The managed block, markers included, without a trailing newline.
pub fn block() -> String {
    format!(
        "{START}
## Working with this Mosio project

This directory is a Mosio video project: `mosio.json` plus one HTML scene per file. Every change is a revision that can
be inspected and undone. Mosio maintains this block (`mosio init`); write your own notes outside it.

1. Check before you render: `mosio check .`, then `mosio inspect .` for overflow, covered text and script errors.
2. Look at the result: `mosio stills . --at scene.start,scene.end` (or `mosio preview .`) and read the images before
   you say it works.
3. Commit each finished change and record why: `mosio commit . -m \"<short summary>\" --prompt \"<what the user asked>\"
   --model <your model id>`. Repeat `--prompt` for several requests. Never put a key, token or password in a message,
   prompt or note; Mosio refuses it with `E_SECRET_IN_TEXT`, so write `[REDACTED]`.
4. Undo: `mosio log .` lists revisions with their prompts; `mosio rollback . <revision>` restores one as a new revision.
5. Reuse before you invent: `mosio registry search \"<topic>\"`, then `mosio registry add <id> --to .`.
6. Notes from a reviewer: `mosio notes list .`; resolve each with the revision that fixed it.

Skills: `mosio-brief` (brief, hook and copy, narration script, storyboard: before the first scene), `mosio-engine`
(authoring and rendering; load it before you write scenes), `mosio-review`, `mosio-media`,
`mosio-3d`, `mosio-studio`, `mosio-import`, `mosio-replicate`, `mosio-collab` (takes, merge, a Hub, review links). `mosio mcp install` installs them for Claude Code; their
sources are in the Mosio kit's `skills/` directory.
{END}"
    )
}

/// `existing` with the managed block set: replaced between the markers, or appended when there are none.
/// Refuses a file whose markers do not pair up, since replacing "between" them would be a guess.
pub fn upsert(existing: Option<&str>) -> Result<String> {
    let block = block();
    let Some(text) = existing.filter(|t| !t.trim().is_empty()) else { return Ok(format!("{block}\n")) };
    match (text.find(START), text.find(END)) {
        (Some(s), Some(e)) => {
            ensure!(
                s < e && !text[s + START.len()..e].contains(START),
                "E_AGENTS_MD: the {START} and {END} markers in {AGENTS} do not pair up; fix or remove them, or pass --no-agents-md"
            );
            Ok(format!("{}{block}{}", &text[..s], &text[e + END.len()..]))
        }
        (None, None) => Ok(format!("{}\n{block}\n", text.trim_end_matches('\n').to_owned() + "\n")),
        _ => anyhow::bail!("E_AGENTS_MD: {AGENTS} has only one of the {START} and {END} markers; fix or remove it, or pass --no-agents-md"),
    }
}

/// `existing` (a CLAUDE.md) with the `@AGENTS.md` import: unchanged when a line already is it.
pub fn with_import(existing: Option<&str>) -> String {
    match existing {
        None | Some("") => format!("{IMPORT}\n"),
        Some(t) if t.lines().any(|l| l.trim() == IMPORT) => t.to_string(),
        Some(t) => format!("{}\n{IMPORT}\n", t.trim_end_matches('\n').to_owned() + "\n"),
    }
}

fn read(path: &Path) -> Result<Option<String>> {
    match std::fs::metadata(path) {
        Ok(m) => {
            ensure!(m.len() <= MAX_BYTES, "E_AGENTS_MD: {} is larger than 1 MiB", path.display());
            Ok(Some(std::fs::read_to_string(path)?))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn status(before: Option<&str>, after: &str) -> &'static str {
    match before {
        None => "created",
        Some(b) if b == after => "unchanged",
        Some(_) => "updated",
    }
}

/// What [`apply`] would write: `(AGENTS.md text, CLAUDE.md text)`, computed first so a refusal changes nothing.
pub fn plan(dir: &Path) -> Result<(Option<String>, String, Option<String>, String)> {
    let a = read(&dir.join(AGENTS))?;
    let c = read(&dir.join(CLAUDE))?;
    let (na, nc) = (upsert(a.as_deref())?, with_import(c.as_deref()));
    Ok((a, na, c, nc))
}

/// Write both files (each atomically, only when they change). Returns `{agents_md, claude_md}` as created, updated or
/// unchanged.
pub fn apply(dir: &Path) -> Result<Value> {
    let (a, na, c, nc) = plan(dir)?;
    let r = json!({ "agents_md": status(a.as_deref(), &na), "claude_md": status(c.as_deref(), &nc) });
    if a.as_deref() != Some(na.as_str()) {
        atomic_write(dir, &dir.join(AGENTS), na.as_bytes())?;
    }
    if c.as_deref() != Some(nc.as_str()) {
        atomic_write(dir, &dir.join(CLAUDE), nc.as_bytes())?;
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("mosio-agentsmd-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn block_names_the_workflow_and_the_skills() {
        let b = block();
        assert!(b.starts_with(START) && b.ends_with(END));
        for needle in ["mosio check", "mosio inspect", "mosio stills", "--prompt", "mosio rollback", "registry add", "mosio-engine"] {
            assert!(b.contains(needle), "{needle}");
        }
    }

    #[test]
    fn a_new_file_is_just_the_block_and_a_rerun_changes_nothing() {
        let once = upsert(None).unwrap();
        assert_eq!(once, format!("{}\n", block()));
        assert_eq!(upsert(Some(&once)).unwrap(), once);
    }

    #[test]
    fn the_users_own_content_around_the_block_is_kept() {
        let mine = "# Acme promo\n\nUse the brand red.\n";
        let first = upsert(Some(mine)).unwrap();
        assert!(first.starts_with(mine) && first.contains(START));
        // text after the block, and an outdated block body, are handled: only the span between the markers is replaced
        let edited = format!("{mine}\n{START}\nold text\n{END}\n\n## My rules\nNever use Comic Sans.\n");
        let second = upsert(Some(&edited)).unwrap();
        assert!(second.starts_with(mine) && second.ends_with("## My rules\nNever use Comic Sans.\n"), "{second}");
        assert!(!second.contains("old text") && second.contains("mosio-engine"));
        assert_eq!(second.matches(START).count(), 1);
        assert_eq!(upsert(Some(&second)).unwrap(), second);
    }

    #[test]
    fn unpaired_markers_are_refused() {
        for bad in [format!("x\n{START}\nno end"), format!("{END}\nbefore\n{START}"), format!("{START}\n{START}\n{END}")] {
            assert!(upsert(Some(&bad)).unwrap_err().to_string().starts_with("E_AGENTS_MD"), "{bad}");
        }
    }

    #[test]
    fn claude_md_imports_agents_md_once() {
        assert_eq!(with_import(None), "@AGENTS.md\n");
        assert_eq!(with_import(Some("# Mine\n")), "# Mine\n\n@AGENTS.md\n");
        let have = "# Mine\n@AGENTS.md\nmore\n";
        assert_eq!(with_import(Some(have)), have);
        assert_eq!(with_import(Some(&with_import(Some("# Mine")))), with_import(Some("# Mine")));
    }

    #[test]
    fn apply_creates_then_leaves_everything_alone() {
        let d = tmp("apply");
        std::fs::write(d.join(CLAUDE), "# Notes for Claude\nBe brief.\n").unwrap();
        let r = apply(&d).unwrap();
        assert_eq!(r, json!({ "agents_md": "created", "claude_md": "updated" }));
        let (a, c) = (std::fs::read_to_string(d.join(AGENTS)).unwrap(), std::fs::read_to_string(d.join(CLAUDE)).unwrap());
        assert!(c.starts_with("# Notes for Claude\nBe brief.\n") && c.contains("@AGENTS.md"));
        assert_eq!(apply(&d).unwrap(), json!({ "agents_md": "unchanged", "claude_md": "unchanged" }));
        assert_eq!((std::fs::read_to_string(d.join(AGENTS)).unwrap(), std::fs::read_to_string(d.join(CLAUDE)).unwrap()), (a, c));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_refusal_writes_nothing() {
        let d = tmp("refuse");
        std::fs::write(d.join(AGENTS), format!("{START}\nhalf")).unwrap();
        assert!(apply(&d).is_err());
        assert!(!d.join(CLAUDE).exists());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
