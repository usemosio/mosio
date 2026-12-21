//! The nested subcommands: remotes, git, takes, tags, agent, scenes, cache, edits and the oracle.

use super::*;

#[derive(Subcommand)]
pub(crate) enum RemoteCmd {
    /// Add a remote: NAME for a directory (a bare store), a file:// URL or an http(s):// URL
    Add { project: PathBuf, name: String, url: String },
    /// The remotes of the project
    List { project: PathBuf },
    /// Forget a remote and its remote-tracking refs
    Rm { project: PathBuf, name: String },
    /// Serve a bare store over HTTP (the reference server of the sync protocol; the store is created when empty).
    /// Needs --token (or MOSIO_REMOTE_TOKEN) unless it listens on a loopback address. Plain HTTP: put a TLS proxy in front
    Serve {
        store: PathBuf,
        #[arg(long, default_value = "127.0.0.1:7878")]
        listen: String,
        /// bearer token the clients must send (default: $MOSIO_REMOTE_TOKEN, else none)
        #[arg(long)]
        token: Option<String>,
        /// serve many projects from STORE as a Hub: /sync/{owner}/{project}/v1/..., tokens and roles per project from
        /// STORE/access.json (see `remote hub-token`); --token is not used
        #[arg(long, conflicts_with = "token")]
        hub: bool,
    },
    /// Show the signed-in Hub identity and workspace owner to use in remote URLs.
    HubMe { hub: String },
    /// Issue a project-scoped Hub token for manual access.
    HubToken {
        root: PathBuf,
        /// the user the token belongs to
        #[arg(long)]
        user: String,
        /// OWNER/PROJECT=ROLE (OWNER/* or * for many projects; ROLE read, write or admin); repeatable
        #[arg(long = "grant", value_name = "OWNER/PROJECT=ROLE", required = true)]
        grants: Vec<String>,
    },
}

#[derive(Subcommand)]
pub(crate) enum GitCmd {
    /// Write takes and tags as branches and tags of a git repository in DIR, one commit per revision (re-running
    /// adds only new revisions)
    Export {
        project: PathBuf,
        /// the repository to write (created; an existing one must be an earlier export)
        dir: PathBuf,
        /// export only this take or tag (repeatable); default: all takes and tags
        #[arg(long = "ref", value_name = "NAME")]
        refs: Vec<String>,
        /// what to do with media files: lfs (git-lfs pointers plus objects in .git/lfs), exclude (.gitignore and
        /// media.manifest.json) or inline (in the repository, up to --inline-cap)
        #[arg(long, value_name = "MODE", default_value = "lfs")]
        media: String,
        /// largest media file --media inline accepts, in bytes
        #[arg(long, value_name = "BYTES", default_value_t = git_bridge::DEFAULT_INLINE_CAP)]
        inline_cap: u64,
        /// JSON object mapping "kind:id" (or "*") to "Name <email>" for the commit author; default Mosio <mosio@localhost>
        #[arg(long, value_name = "FILE")]
        author_map: Option<PathBuf>,
        /// print the JSON document (default: a short report for a terminal)
        #[arg(long)]
        json: bool,
    },
    /// Read the commits of a git repository into PROJECT as revisions; takes from branches, tags from tags. Commits
    /// already imported (.mosio/git-map.json) are skipped
    Import {
        project: PathBuf,
        repo: PathBuf,
        /// print the JSON document (default: a short report for a terminal)
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
pub(crate) enum TakeCmd {
    /// Start a take at a revision (default HEAD); it becomes current only with --switch
    New {
        project: PathBuf,
        name: String,
        /// a revision, tag or take to start from
        #[arg(long, value_name = "REV")]
        from: Option<String>,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        goal: Option<String>,
        #[arg(long)]
        switch: bool,
        #[command(flatten)]
        base: BaseArgs,
    },
    /// Every take with its tip, how far it is ahead of and behind the take it forked from, and which is current
    List { project: PathBuf },
    /// Make a take current and put its tree in the working tree; refuses (E_TAKE_DIRTY) over uncommitted changes
    Switch {
        project: PathBuf,
        name: String,
        /// commit uncommitted changes on the current take first
        #[arg(long, conflicts_with = "discard")]
        snapshot: bool,
        /// throw uncommitted changes away
        #[arg(long)]
        discard: bool,
        #[command(flatten)]
        base: BaseArgs,
    },
    /// Where two takes (or tags, or revisions) diverged and what differs between their tips
    Compare { project: PathBuf, a: String, b: String },
    /// Move the take it forked from (or --into) up to this take: by fast-forward, or by merging when that take moved on
    Keep {
        project: PathBuf,
        name: String,
        #[arg(long, value_name = "TAKE")]
        into: Option<String>,
        /// answer a merge conflict: FILE#ID.FIELD=ours|theirs|<json>; repeatable
        #[arg(long = "resolve", value_name = "FILE#ID.FIELD=CHOICE")]
        resolve: Vec<String>,
        #[command(flatten)]
        base: BaseArgs,
    },
    /// Remove a take (its revisions stay until `gc --prune-revisions` and the reflog expiry)
    Drop {
        project: PathBuf,
        name: String,
        #[command(flatten)]
        base: BaseArgs,
    },
}

#[derive(Subcommand)]
pub(crate) enum TagCmd {
    /// Name a revision (default HEAD)
    Add {
        project: PathBuf,
        name: String,
        rev: Option<String>,
        #[command(flatten)]
        base: BaseArgs,
    },
    List {
        project: PathBuf,
    },
    Delete {
        project: PathBuf,
        name: String,
        #[command(flatten)]
        base: BaseArgs,
    },
}

#[derive(Subcommand)]
pub(crate) enum AgentCmd {
    /// Agents connected to the project through `mosio mcp`, read from P/.mosio/agents/ (stale after --stale-after seconds)
    Status {
        project: PathBuf,
        /// print the JSON document (default: a short summary for a terminal)
        #[arg(long)]
        json: bool,
        /// an agent not seen for this many seconds is not connected
        #[arg(long, value_name = "S", default_value_t = agent_status::STALE_AFTER_S)]
        stale_after: u64,
    },
}

#[derive(Subcommand)]
pub(crate) enum SceneOp {
    /// Named time points (`__mosio.at`) each scene declares when it loads, with their defaults, the overrides in
    /// timing.json and the effective times (loads every scene in Chromium; JSON)
    Times {
        project: PathBuf,
        #[arg(long)]
        scene: Option<String>,
        #[command(flatten)]
        r: RenderArgs,
    },
}

#[derive(Subcommand)]
pub(crate) enum CacheOp {
    /// Every unit's cache key with the digest of each key component (`--scene` limits it to one scene's units)
    Explain {
        project: PathBuf,
        #[arg(long)]
        scene: Option<String>,
        #[command(flatten)]
        v: VideoArg,
        #[command(flatten)]
        r: RenderArgs,
    },
}

#[derive(Subcommand)]
pub(crate) enum EditOp {
    /// Replace the text of an element (text may start with "-", e.g. "-20% today"; `--` also works)
    ///
    /// An element with inline children (`<h1>Make <span class="hl">videos</span> faster</h1>`) keeps them: pass
    /// `--runs '["Bikin ","video"," lebih cepat"]'` (one string per run, see `mosio text-runs`) or a plain TEXT that
    /// maps onto the runs unambiguously.
    Text {
        id: String,
        #[arg(allow_hyphen_values = true)]
        text: Option<String>,
        /// JSON array with one string per run (direct text nodes and inline children's text, in order)
        #[arg(long)]
        runs: Option<String>,
    },
    /// Set an inline style property (values like -10px are accepted)
    Style {
        id: String,
        prop: String,
        #[arg(allow_hyphen_values = true)]
        value: String,
    },
    /// Replace a declared asset's bytes with another file
    Asset { asset: String, file: PathBuf },
    /// Replace the text of one source file (scenes/, shared/, assets/: .html .css .js .mjs, or an existing
    /// recipe.lock.json) with the content on stdin and record a revision, under the project lock. Needs --base-tree
    /// or --base-rev.
    WriteFile {
        path: String,
        #[arg(long, default_value = "Edit file", allow_hyphen_values = true)]
        message: String,
    },
    /// Pin a local transform property of a mosio-three object: VALUE is x,y,z (metres, XYZ Euler
    /// degrees, or scale factors) or "reset" to remove the pin. Written as the scene's data-mosio3d-overrides block.
    Transform3d {
        scene: String,
        id: String,
        #[arg(value_parser = ["position", "rotation", "scale"])]
        prop: String,
        #[arg(allow_hyphen_values = true)]
        value: String,
    },
    /// Put an HTML scene at zero-based position INDEX of the scene order (its entry transition travels with it; later
    /// scenes ripple). Records a revision. Needs --base-tree or --base-rev.
    SceneMove {
        scene: String,
        #[arg(long)]
        index: usize,
    },
    /// Set an HTML scene's length: frames (90, 90f) or seconds (3s, 1.5s, 3/2s), rounded to whole frames at the project
    /// rate. Later scenes ripple. Records a revision. Needs --base-tree or --base-rev.
    SceneRetime {
        scene: String,
        #[arg(long, allow_hyphen_values = true)]
        duration: String,
    },
    /// Set or clear a scene's label (--title, free text up to 80 characters) and/or --role (a lowercase token, up to 32
    /// characters; suggested: intro, question, explain, example, step, compare, recap, answer, hook, problem, product,
    /// proof, price, cta, other). An empty value clears the field. Labels never change a render. Format 1. Records a
    /// revision. Needs --base-tree or --base-rev.
    SceneMeta {
        scene: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        role: Option<String>,
    },
    /// Override a named time point (`__mosio.at(LABEL, …)`) of a scene in timing.json: VALUE is seconds (1.25, 1.25s),
    /// frames (38f) or "reset". The scene code is not changed. Records a revision. Needs --base-tree or --base-rev.
    TimePoint { scene: String, label: String, value: String },
}

#[derive(Subcommand)]
pub(crate) enum OracleCmd {
    /// Hash every frame of a media file (decoded to RGBA) or of a raw RGBA stream (--raw WxH, '-' = stdin)
    Hash {
        input: String,
        #[arg(long, value_name = "WxH")]
        raw: Option<String>,
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Compare two hash manifests; exit code 1 on any difference (stale-frame canary)
    Compare { a: PathBuf, b: PathBuf },
    /// Check container timing: frame count, monotonic PTS on the fps grid, A/V duration
    Probe {
        input: PathBuf,
        #[arg(long)]
        fps: f64,
        #[arg(long)]
        frames: Option<usize>,
    },
}

#[derive(Subcommand)]
pub(crate) enum InternalCmd {
    /// Write Docker's default seccomp profile (DEFAULT_JSON) plus clone, clone3, unshare and setns, for Chromium's
    /// sandbox in the Hub container, to stdout.
    SeccompProfile { default_json: PathBuf },
}
