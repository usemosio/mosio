//! Remotes: the other end of `mosio push`, `fetch`, `pull` and `clone`.
//!
//! A remote is reached through the [`Remote`] trait, which speaks in four kinds of object (see [`Kind`]): revision
//! records, whole blobs (a file, or a tree object), chunk manifests and chunks. Two transports implement it:
//!
//! * [`FileRemote`], a bare store in a directory (a path or a `file://` URL): the NAS, the USB disk, a test fixture.
//!   It is also the engine behind the reference server (`mosio remote serve`), so the rules below hold for both.
//! * [`HttpRemote`], a client for the HTTP protocol that `remote_serve` implements (and a hosted service can too).
//!
//! The rules a remote enforces, whatever the transport:
//!
//! * every object is re-hashed on the way in; bytes that do not hash to their id are refused (`E_SYNC_HASH`);
//! * a revision record is accepted only when its parents are there and everything its tree names is there, so a
//!   revision that exists on a remote is always complete (clients send revision records last);
//! * a ref moves only by compare-and-swap, and only forward (the old tip is an ancestor of the new one) unless the
//!   caller says `force`; every move is a line in the remote's reflog for that ref, forced ones are marked;
//! * a tag is created once and then never moves unless the caller says `force` (`E_SYNC_TAG_EXISTS`); it needs its
//!   revision to be there, like a head, and shares no name with a head;
//! * an unchunked file of [`STREAM_MIN`] bytes or more is not one request in memory: it is uploaded as a stream into a
//!   partial copy (`objects/partial/<id>.part`) that an interrupted upload resumes from its offset, and the receiver
//!   publishes it only when the whole hashes to its id; downloads stream too and resume with a byte offset.
//!
//! Layout of a bare store: `MOSIO-REMOTE` (marker), `objects/` (the same layout as a project's blob store, and
//! `objects/partial/` for uploads in progress), `revs/<id>.json`, `refs/heads/<take>`, `refs/tags/<tag>`,
//! `logs/refs/{heads,tags}/<name>.jsonl`, `remote.lock`.

use crate::refs::{self, ReflogEntry};
use crate::revision::{self, REVISION_SCHEMA, Revision, is_rev_id, revision_id};
use crate::safefs::Root;
use crate::store::{BlobStore, FsBlobStore, FsRefStore, Health, RefError, RefStore, StoreError, is_digest};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

mod config;
mod file;
mod file_remote;
mod http;
#[cfg(test)]
mod tests;

pub use self::config::*;
pub use self::file::*;
pub use self::http::*;

/// The marker file of a bare store.
pub const MARKER: &str = "MOSIO-REMOTE";
const MARKER_TEXT: &str = "mosio.remote/1\n";
/// The most ids a request carries.
pub const BATCH: usize = 5000;
/// The biggest object that travels in one request (a chunk is at most 4 MiB; this is for whole blobs and trees).
pub const MAX_OBJECT: u64 = 288 << 20;
/// An unchunked file this big or bigger travels as a stream (a chunk is at most 4 MiB, so only whole files get here).
pub const STREAM_MIN: u64 = 8 << 20;
/// The default ceiling for one unchunked file (`MOSIO_SYNC_MAX_BLOB` changes it).
pub const MAX_BLOB: u64 = 8 << 30;
/// Bytes copied per read of a streamed transfer.
pub const STREAM_BLOCK: usize = 1 << 20;
/// The biggest JSON request body or response.
pub const MAX_JSON: u64 = 32 << 20;
const MAX_REV_RECORD: u64 = 8 << 20;
const MAX_WALK: usize = 5_000_000;

// ------------------------------------------------------------------------------------------------------ limits

/// The size limits of a transfer.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// an unchunked file at least this big is streamed
    pub stream_min: u64,
    /// the biggest unchunked file a push, fetch or server takes
    pub max_blob: u64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { stream_min: STREAM_MIN, max_blob: MAX_BLOB }
    }
}

/// `1048576`, `64M`, `8G`, `512KiB`: a size in bytes with an optional binary unit.
pub fn parse_size(s: &str) -> Option<u64> {
    let t = s.trim();
    let digits = t.bytes().take_while(u8::is_ascii_digit).count();
    let n: u64 = t[..digits].parse().ok()?;
    let mul: u64 = match t[digits..].trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1,
        "k" | "kb" | "kib" => 1 << 10,
        "m" | "mb" | "mib" => 1 << 20,
        "g" | "gb" | "gib" => 1 << 30,
        "t" | "tb" | "tib" => 1 << 40,
        _ => return None,
    };
    n.checked_mul(mul)
}

impl Limits {
    /// The defaults, with `MOSIO_SYNC_MAX_BLOB` applied.
    pub fn from_env() -> Result<Limits> {
        let mut l = Limits::default();
        if let Ok(v) = std::env::var("MOSIO_SYNC_MAX_BLOB")
            && !v.trim().is_empty()
        {
            l.max_blob = parse_size(&v).filter(|n| *n > 0).ok_or_else(|| {
                anyhow::anyhow!("E_ARGS: MOSIO_SYNC_MAX_BLOB={v:?} is not a size (bytes, or a number with K, M, G or T: 16G)")
            })?;
        }
        Ok(l)
    }

    pub fn too_big(&self, what: &str, size: u64) -> anyhow::Error {
        sync_err(
            "E_SYNC_LIMIT",
            format!("{what} is {size} bytes, over the {} byte limit of one unchunked file (MOSIO_SYNC_MAX_BLOB raises it)", self.max_blob),
        )
    }
}

// ------------------------------------------------------------------------------------------------------ errors

/// A typed sync failure. Displays as `CODE: message`; `details` goes into the CLI's error document.
#[derive(Debug, Clone)]
pub struct SyncError {
    pub code: String,
    pub message: String,
    pub details: Option<Value>,
}

impl std::fmt::Display for SyncError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for SyncError {}

pub fn sync_err(code: &str, message: impl Into<String>) -> anyhow::Error {
    SyncError { code: code.to_string(), message: message.into(), details: None }.into()
}

pub fn sync_err_with(code: &str, message: impl Into<String>, details: Value) -> anyhow::Error {
    SyncError { code: code.to_string(), message: message.into(), details: Some(details) }.into()
}

/// The ref update was refused: the ref is not where the caller thought, or the move is not a fast-forward.
pub fn diverged(name: &str, current: Option<&str>, reason: &str) -> anyhow::Error {
    let tip = current.unwrap_or("nothing");
    let msg = match reason {
        "not-fast-forward" => {
            format!("{name} is at {tip}, which the new tip does not contain (not a fast-forward); fetch and merge, or push with --force")
        }
        _ => format!("{name} moved to {tip} since it was read; fetch and merge, then push again"),
    };
    sync_err_with("E_SYNC_DIVERGED", msg, json!({ "ref": name, "current": current, "reason": reason }))
}

/// A tag cannot be created, moved or shared with a take: `reason` is `exists` (it is somewhere else and the push did not
/// say `--force`), `moved` (it changed since it was read), `take-exists` or `tag-exists` (the name is the other kind's).
pub fn tag_exists(name: &str, current: Option<&str>, reason: &str) -> anyhow::Error {
    let tip = current.unwrap_or("nothing");
    let msg = match reason {
        "exists" => format!("the tag {name} is already on the remote, at {tip}; a tag is not moved unless the push says --force"),
        "moved" => format!("the tag {name} changed to {tip} since it was read; fetch, then push again"),
        "take-exists" => format!("the remote has a take named {name} (at {tip}); a tag cannot share its name"),
        _ => format!("the remote has a tag named {name} (at {tip}); a take cannot share its name"),
    };
    sync_err_with("E_SYNC_TAG_EXISTS", msg, json!({ "ref": name, "current": current, "reason": reason }))
}

/// An upload or a download was asked to start where the other side is not.
pub fn offset_mismatch(held: u64, asked: u64) -> anyhow::Error {
    sync_err_with(
        "E_SYNC_OFFSET",
        format!("the transfer starts at byte {asked} but the other side holds {held}; ask for the offset and resume from there"),
        json!({ "offset": held, "asked": asked }),
    )
}

fn store_err(e: StoreError, what: &str) -> anyhow::Error {
    match e {
        StoreError::Missing(_) => sync_err("E_SYNC_MISSING", format!("{what} is not on the remote")),
        StoreError::Corrupt(_) => sync_err("E_REMOTE_CORRUPT", format!("{what} on the remote does not hash to its name")),
        StoreError::Mismatch { id, actual } => sync_err("E_SYNC_HASH", format!("the bytes for {what} hash to {actual}, not {id}")),
        StoreError::BadId(d) => sync_err("E_SYNC_PROTOCOL", format!("{d:?} is not an object id")),
        StoreError::Io(m) => sync_err("E_REMOTE_STORE", m),
    }
}

fn ref_err(e: RefError, name: &str) -> anyhow::Error {
    match e {
        RefError::Conflict { current } => diverged(name, current.as_deref(), "moved"),
        RefError::Bad(m) => anyhow::anyhow!("{m}"),
        RefError::Io(m) => sync_err("E_REMOTE_STORE", m),
    }
}

// ------------------------------------------------------------------------------------------------------- trait

/// What kind of thing an id names on the wire.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// a revision record (16 hex id)
    Rev,
    /// a whole blob: a file's bytes or a tree object (BLAKE3 of the bytes)
    Blob,
    /// the chunk list of a large file (named by the file's digest)
    Manifest,
    /// a piece of a large file (BLAKE3 of the piece)
    Chunk,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Rev => "rev",
            Kind::Blob => "blob",
            Kind::Manifest => "manifest",
            Kind::Chunk => "chunk",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        Some(match s {
            "rev" => Kind::Rev,
            "blob" => Kind::Blob,
            "manifest" => Kind::Manifest,
            "chunk" => Kind::Chunk,
            _ => return None,
        })
    }

    fn valid_id(self, id: &str) -> bool {
        if self == Kind::Rev { is_rev_id(id) } else { is_digest(id) && !id.bytes().any(|b| b.is_ascii_uppercase()) }
    }
}

/// How a remote holds a file blob: whole, or as a manifest and chunks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Form {
    pub chunked: bool,
    pub size: u64,
}

/// A thing a remote check found wrong.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Defect {
    pub id: String,
    /// "missing" or "corrupt"
    pub state: String,
}

pub trait Remote: Send + Sync {
    /// The remote as the user wrote it (never carries a secret).
    fn url(&self) -> String;
    /// `take -> tip` of every head.
    fn refs(&self) -> Result<BTreeMap<String, String>>;
    /// `tag -> revision` of every tag.
    fn tags(&self) -> Result<BTreeMap<String, String>>;
    /// The revisions behind `wants` that the caller lacks, parents first. The caller has `haves` and their ancestors.
    fn negotiate(&self, wants: &[String], haves: &[String]) -> Result<Vec<String>>;
    /// The subset of `ids` the remote does not have.
    fn missing(&self, kind: Kind, ids: &[String]) -> Result<Vec<String>>;
    /// How the remote holds each of the file blobs `ids` it has (absent: it does not have it).
    fn stat(&self, ids: &[String]) -> Result<BTreeMap<String, Form>>;
    /// Store an object (the remote re-hashes it). `false`: it was already there.
    fn put(&self, kind: Kind, id: &str, bytes: &[u8]) -> Result<bool>;
    /// An object's bytes, verified by the remote; the caller verifies them again.
    fn get(&self, kind: Kind, id: &str) -> Result<Vec<u8>>;
    /// Move head `name` from `old` to `new` (`None`: create it). `force` allows a move that is not a fast-forward.
    fn cas_ref(&self, name: &str, old: Option<&str>, new: &str, force: bool, who: &str) -> Result<()>;
    /// Create tag `name` (`old` is `None`), or move it from `old` when `force`. A tag that is already `new` stays; a tag
    /// anywhere else is `E_SYNC_TAG_EXISTS` without `force`; it needs revision `new` to be there.
    fn cas_tag(&self, name: &str, old: Option<&str>, new: &str, force: bool, who: &str) -> Result<()>;
    /// Objects of `kind` that are missing or (with `deep`) do not verify.
    fn check(&self, kind: Kind, ids: &[String], deep: bool) -> Result<Vec<Defect>>;
    /// How many bytes of an interrupted upload of file blob `id` the remote holds (0: none).
    fn upload_offset(&self, id: &str) -> Result<u64>;
    /// Upload file blob `id` of `total` bytes as a stream: `src` yields the bytes from `offset` to the end (the caller
    /// has asked [`Remote::upload_offset`] and skipped that far). The remote appends them to its partial copy and, once
    /// the copy has `total` bytes, publishes it when it hashes to `id` (`E_SYNC_HASH` otherwise, and the copy is
    /// dropped). Returns the bytes the remote now holds: `total` when it is done, less when `src` ended early.
    fn put_blob_stream(&self, id: &str, total: u64, offset: u64, src: &mut dyn Read) -> Result<u64>;
    /// File blob `id` as a stream from byte `offset`. The remote may start earlier than asked (`start`, at most
    /// `offset`; it then ignored the offset). The caller hashes what it receives.
    fn get_blob_stream(&self, id: &str, offset: u64) -> Result<BlobStream<'_>>;
    /// Whether file blobs go up through presigned storage URLs (the server lists `presign` in its limits' features;
    /// known after [`Remote::server_limits`]).
    fn presigns(&self) -> bool {
        false
    }
    /// Upload file blob `id` of `total` bytes from `src` (from its first byte) through presigned storage URLs, and wait
    /// until the server has checked and stored it. Only when [`Remote::presigns`].
    fn put_blob_presigned(&self, id: &str, _total: u64, _src: &mut dyn Read) -> Result<u64> {
        Err(sync_err("E_SYNC_PROTOCOL", format!("this remote takes no presigned upload of {id}")))
    }
    /// The server's own transfer limits (`GET /v1/limits`), when it publishes them; `None` means "the defaults". A push
    /// refuses a file over the server's `max_blob` before sending a byte of it.
    fn server_limits(&self) -> Result<Option<Limits>> {
        Ok(None)
    }
}

/// A file blob on its way down.
pub struct BlobStream<'a> {
    pub reader: Box<dyn Read + 'a>,
    /// the byte the stream starts at
    pub start: u64,
    /// the size of the whole file
    pub total: u64,
}
