//! The revision record, its id, commit metadata and the rules for which paths a revision may hold.

use super::*;

/// Revision records: `.mosio/revs/<id>.json`. `/1` kept `files` (path -> digest) in the record; `/2` points at a tree.
pub const REVISION_SCHEMA: &str = "mosio.revision/2";
pub const REVISION_SCHEMA_V1: &str = "mosio.revision/1";
/// A directory listing in the blob store.
pub const TREE_SCHEMA: &str = "mosio.tree/1";

/// Who made a revision: `{kind: agent | human | system, id}`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Author {
    pub kind: String,
    pub id: String,
}

impl Author {
    /// `kind:id`, e.g. `agent:agent-runtime/1`.
    pub fn parse(s: &str) -> Result<Author> {
        let (kind, id) = s.split_once(':').with_context(|| format!("E_AUTHOR: '{s}' is not kind:id"))?;
        ensure!(matches!(kind, "agent" | "human" | "system"), "E_AUTHOR: kind '{kind}' must be agent, human or system");
        ensure!(
            !id.is_empty() && id.len() <= 128 && !id.chars().any(char::is_control),
            "E_AUTHOR: id must be 1 to 128 printable characters"
        );
        Ok(Author { kind: kind.into(), id: id.into() })
    }
}

/// Most prompt entries and the longest one (characters) a revision keeps.
pub const MAX_PROMPTS: usize = 20;
pub const MAX_PROMPT_CHARS: usize = 2000;
/// Longest model id (characters).
pub const MAX_MODEL_CHARS: usize = 128;

/// Refuse `text` when it holds a credential (`E_SECRET_IN_TEXT`). `what` names the field in the message, which carries
/// the fix and never the matched value.
pub fn refuse_secret(what: &str, text: &str) -> Result<()> {
    match mosio_telemetry::secrets::refusal(what, text) {
        Some(m) => bail!("E_SECRET_IN_TEXT: {m}"),
        None => Ok(()),
    }
}

/// What a commit records besides the tree.
#[derive(Debug, Clone, Default)]
pub struct CommitMeta {
    pub author: Option<Author>,
    /// the user requests that led to this revision (experimental; see docs/STABILITY.md)
    pub prompt: Vec<String>,
    /// the model that made the change, as an id (experimental)
    pub model: Option<String>,
    pub idempotency_key: Option<String>,
    /// digest of the request the key stands for (see [`request_fingerprint`])
    pub request_fingerprint: Option<String>,
}

impl CommitMeta {
    /// Shape and secret checks of what a revision records as text: the message, every prompt entry and the model id.
    /// Run before anything is written.
    pub fn check(&self, message: &str) -> Result<()> {
        refuse_secret("the revision message", message)?;
        ensure!(
            self.prompt.len() <= MAX_PROMPTS,
            "E_PROMPT: at most {MAX_PROMPTS} prompt entries (got {}); pass the requests that led to this revision, not the whole chat",
            self.prompt.len()
        );
        for (i, p) in self.prompt.iter().enumerate() {
            ensure!(!p.trim().is_empty(), "E_PROMPT: prompt entry {} is empty", i + 1);
            ensure!(
                p.chars().count() <= MAX_PROMPT_CHARS,
                "E_PROMPT: prompt entry {} is longer than {MAX_PROMPT_CHARS} characters; summarise the request",
                i + 1
            );
            refuse_secret(&format!("prompt entry {}", i + 1), p)?;
        }
        if let Some(m) = &self.model {
            ensure!(
                !m.is_empty() && m.chars().count() <= MAX_MODEL_CHARS && !m.chars().any(|c| c.is_control() || c.is_whitespace()),
                "E_MODEL: the model id must be 1 to {MAX_MODEL_CHARS} characters without spaces (for example claude-sonnet-4-5)"
            );
        }
        Ok(())
    }
}

/// What an idempotency key is bound to: the request's own arguments (message, author, preconditions). A retry must
/// send the same request; the same key with another request is `E_IDEMPOTENCY_CONFLICT`.
pub fn request_fingerprint(message: &str, author: Option<&Author>, base: &Base) -> String {
    let v = json!({ "message": message, "author": author, "base_tree": base.tree, "base_rev": base.rev });
    blake3::hash(v.to_string().as_bytes()).to_hex()[..16].to_string()
}

/// Keys kept in `.mosio/idempotency.json` (the oldest are dropped beyond this).
pub(super) const MAX_IDEMPOTENCY_KEYS: usize = 1000;

/// A revision as `mosio.revision/2` records it. `files` is not in the record: [`Store::load`] fills it from the tree.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Revision {
    pub schema: String,
    /// content-derived: [`revision_id`] of `tree` and `parents`; independent of message, author, time, prompt, model,
    /// ops and take
    pub id: String,
    /// the first parent is the revision the take moved from; more than one for a merge
    pub parents: Vec<String>,
    /// the root `mosio.tree/1` object (64 hex). For a record still in the `/1` format: the tree token
    pub tree: String,
    /// the working-tree token of this revision's files (what `mosio status` reports as `head_tree`); derived from
    /// `tree`, kept in the record so readers that do not open the blob store can compare it
    #[serde(rename = "tree_token", default)]
    pub token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<Author>,
    pub message: String,
    /// the user requests that led to this revision; absent in revisions made without them (informational, not part of
    /// the identity)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prompt: Vec<String>,
    /// the model that made the change (informational, not part of the identity)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub created_unix: u64,
    /// semantic edits that produced this tree (informational, not part of the identity)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ops: Vec<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotency_key: Option<String>,
    /// the take the revision was made on (informational, not part of the identity)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub take: Option<String>,
    /// reserved for merge revisions (`{base, resolved}`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge: Option<Value>,
    #[serde(skip)]
    pub files: BTreeMap<String, String>,
}

impl Revision {
    pub fn parent(&self) -> Option<&str> {
        self.parents.first().map(String::as_str)
    }
}

/// The `mosio.revision/1` record: the file map is in the record, the id covers the tree token.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RevisionV1 {
    pub schema: String,
    pub id: String,
    pub parents: Vec<String>,
    pub tree: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<Author>,
    pub message: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prompt: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub created_unix: u64,
    pub files: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ops: Vec<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotency_key: Option<String>,
}

/// A revision's identity: BLAKE3 of the schema, the root tree and the parents (first 16 hex digits). Committing the
/// same tree on the same parent gives the same revision; a rollback to an old tree is a new revision with a new parent,
/// so the history is a DAG without cycles. Message, time, author, prompt and model are not in it.
pub fn revision_id(tree: &str, parents: &[String]) -> String {
    id_of(REVISION_SCHEMA, tree, parents)
}

pub(super) fn id_of(schema: &str, tree: &str, parents: &[String]) -> String {
    blake3::hash(format!("{schema}\0{tree}\0{}", parents.join(",")).as_bytes()).to_hex()[..16].to_string()
}

/// The id a `/1` record had (its tree was the token).
pub(crate) fn revision_id_v1(token: &str, parents: &[String]) -> String {
    id_of(REVISION_SCHEMA_V1, token, parents)
}

pub(super) fn check_idempotency_key(k: &str) -> Result<()> {
    ensure!(
        (8..=128).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b)),
        "E_IDEMPOTENCY_KEY: the key must be 8 to 128 characters of letters, digits, '.', '_', ':' or '-'"
    );
    Ok(())
}

/// Names that are never project files, at any depth: temp files of an interrupted atomic write
/// (tempfile's `.tmp…`), version-control and package directories, editor swap/backup/probe files and OS metadata.
pub fn ignored(name: &str) -> bool {
    name.starts_with(".tmp")
        || crate::safefs::vcs_name(name)
        || matches!(name, "node_modules" | ".DS_Store" | "Thumbs.db" | "4913")
        || name.starts_with("._")
        || name.ends_with('~')
        || (name.starts_with('.') && (name.ends_with(".swp") || name.ends_with(".swx") || name.ends_with(".swo")))
}

pub(crate) fn tracked_files(dir: &Path) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        for e in std::fs::read_dir(dir.join(&rel))? {
            let e = e?;
            let name = e.file_name().to_string_lossy().into_owned();
            if rel.as_os_str().is_empty() && (crate::safefs::control_name(&name) || name == "out" || name == "expect.json") {
                continue;
            }
            if ignored(&name) {
                continue;
            }
            let r = rel.join(&name);
            if e.file_type()?.is_dir() {
                stack.push(r);
            } else if e.file_type()?.is_file() {
                out.push(r.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out.sort();
    Ok(out)
}

/// A revision id as `tree_id` writes it: 16 lowercase hex digits.
pub(crate) fn is_rev_id(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Revision files and the log are project-owned state: reading them is size-capped.
pub(crate) const MAX_REVISION_BYTES: u64 = 64 << 20;

/// A path read from a revision file is a file the rollback is about to write. It must be a plain project-relative
/// path: no `..`, nothing absolute, nothing under Mosio's own state, and no name that is never a tracked file.
pub(crate) fn check_revision_path(path: &str) -> Result<()> {
    let p = Path::new(path);
    ensure!(
        crate::safefs::plain_relative(p) && !path.contains('\\') && !path.contains('\0'),
        "E_REVISION: revision file names {path:?}, which is not a plain project-relative path (no '..', no absolute path, no '\\'); nothing was written"
    );
    let first = p.components().next().and_then(|c| c.as_os_str().to_str()).unwrap_or("");
    let ok = p.components().all(|c| c.as_os_str().to_str().is_some_and(|n| !ignored(n)))
        && !(crate::safefs::control_name(first) || matches!(first, "out" | "expect.json"));
    ensure!(ok, "E_REVISION: revision file names {path:?}, which is not a tracked project path; refusing to write it");
    Ok(())
}

/// Refuse a rollback target that is not a plain place for a file below `root`: a symlink anywhere on the path
/// (a project that ships `scenes -> ../x` would have the restore write outside it), an existing target that is a
/// hardlink (another name for the same bytes) or not a regular file. Missing components are fine, they are created.
pub(super) fn check_target(root: &Path, rel: &str) -> Result<()> {
    let comps: Vec<&str> = rel.split('/').collect();
    let mut cur = root.to_path_buf();
    for (i, c) in comps.iter().enumerate() {
        cur.push(c);
        let m = match std::fs::symlink_metadata(&cur) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => bail!("E_RESTORE_PATH: cannot inspect {rel}: {e}; nothing was written"),
        };
        ensure!(!m.file_type().is_symlink(), "E_RESTORE_LINK: {rel} passes through the symlink {c:?}; nothing was written");
        if i + 1 == comps.len() {
            ensure!(m.is_file(), "E_RESTORE_PATH: {rel} exists and is not a regular file; nothing was written");
            let links = crate::platform::path_link_count(&cur)
                .map_err(|e| anyhow::anyhow!("E_RESTORE_PATH: cannot inspect {rel}: {e}; nothing was written"))?;
            ensure!(links <= 1, "E_RESTORE_LINK: {rel} is a hardlink ({links} names); nothing was written");
        } else {
            ensure!(m.is_dir(), "E_RESTORE_PATH: {c:?} in {rel} is not a directory; nothing was written");
        }
    }
    Ok(())
}
