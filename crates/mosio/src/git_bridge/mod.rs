//! The git bridge: `mosio git export` writes a project's revision history as a normal git repository, and
//! `mosio git import` reads a repository's commits back into the revision store.
//!
//! The bridge talks to the `git` command line (a subprocess, no git library) and exists only behind the cargo feature
//! `git-bridge`; a build without it answers both commands with `E_GIT_DISABLED`. Everything git sees is derived from the
//! revision records, so the export is deterministic: the same revisions and options give the same commit ids.
//!
//! Export: one git commit per revision, in topological order, with the same parents. Author and committer are the
//! mapped identity (default `Mosio <mosio@localhost>`) at the revision's `created_unix` in UTC. The commit message is the
//! revision message followed by trailers: `Mosio-Revision`, and when present `Mosio-Author`, `Mosio-Take`,
//! `Mosio-Model`, one `Mosio-Prompt` per prompt and one `Mosio-Op` per edit op (values are JSON), `Mosio-Merge`. Takes
//! become branches, tags become tags. Media (by file extension) is written as git-lfs pointers (`lfs`, objects under
//! `.git/lfs/objects`), left out with a manifest (`exclude`) or kept in the repository up to a size cap (`inline`).
//! Commits are created with `git fast-import`; a revision that is already in `.git/mosio/export.json` and still in the
//! repository is not written again.
//!
//! Import: every commit reachable from a branch or tag that is not yet in `.mosio/git-map.json` becomes a revision (same
//! trees, parents in the same order), in topological order. The trailers above restore author, model, prompts and ops.
//! A git-lfs pointer whose object is available (`.git/lfs/objects`) becomes the real file; otherwise the pointer stays
//! as a placeholder that `mosio check` flags.
//!
//! Lossy by design: take metadata (title, goal, state) and the prompt digest records are not exported (prompts and ops
//! travel as trailers); file modes other than plain files, symlinks and submodules do not exist in the object model;
//! `.gitattributes`/`.gitignore` blocks and `media.manifest.json` written by the export are removed again on import.

use crate::placeholder;
use crate::refs::{self, Head, ReflogEntry};
use crate::revision::{self, Author, Base, REVISION_SCHEMA, Revision, Store};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsString;
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

mod exporter;
mod from_git;
mod git;
mod importer;
#[cfg(test)]
mod tests;
mod to_git;

pub use self::exporter::*;
pub use self::from_git::*;
use self::git::*;
use self::importer::*;
pub use self::to_git::*;

pub const EXPORT_SCHEMA: &str = "mosio.git-export/1";
pub const MAP_SCHEMA: &str = "mosio.git-map/1";
pub const MANIFEST_SCHEMA: &str = "mosio.media-manifest/1";
/// Default `--inline-cap`: 5 MiB.
pub const DEFAULT_INLINE_CAP: u64 = 5 << 20;
const GIT_MAP: &str = ".mosio/git-map.json";
const EXPORT_STATE: &str = "mosio/export.json";
const MANIFEST_FILE: &str = "media.manifest.json";
const DEFAULT_IDENTITY: &str = "Mosio <mosio@localhost>";
const TMP_REF: &str = "refs/mosio/export";
/// Largest blob the import reads into memory.
const MAX_IMPORT_BLOB: u64 = 512 << 20;
const BLOCK_BEGIN: &str = "# >>> mosio git-bridge (generated; do not edit) >>>";
const BLOCK_END: &str = "# <<< mosio git-bridge <<<";

/// File extensions that are media: the files `--media` decides about.
const MEDIA_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "avif", "bmp", "tif", "tiff", "heic", "mp4", "mov", "m4v", "webm", "mkv", "avi", "mp3", "wav",
    "ogg", "oga", "opus", "m4a", "aac", "flac", "glb", "hdr", "exr", "ktx2",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Media {
    Lfs,
    Exclude,
    Inline,
}

impl Media {
    pub fn parse(s: &str) -> Result<Media> {
        match s {
            "lfs" => Ok(Media::Lfs),
            "exclude" => Ok(Media::Exclude),
            "inline" => Ok(Media::Inline),
            _ => bail!("E_GIT_MEDIA: --media is lfs, exclude or inline (got {s:?})"),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Media::Lfs => "lfs",
            Media::Exclude => "exclude",
            Media::Inline => "inline",
        }
    }
}

fn is_media(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => {
            (ext == ext.to_ascii_lowercase() || ext == ext.to_ascii_uppercase()) && MEDIA_EXTS.contains(&ext.to_ascii_lowercase().as_str())
        }
        _ => false,
    }
}
