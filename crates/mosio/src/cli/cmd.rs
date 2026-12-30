//! `Cmd`: every `mosio` subcommand and its arguments.

use super::*;

#[derive(Subcommand)]
pub(crate) enum Cmd {
    /// The videos of one project: list, duplicate, set the active one
    Videos {
        project: PathBuf,
        #[command(subcommand)]
        op: VideosOp,
    },
    /// Sign in to Mosio Cloud (OAuth device flow); optional, only cloud features need it
    Login(login::LoginArgs),
    /// Sign out: remove the stored cloud credentials
    Logout(login::IssuerArgs),
    /// Show the signed-in cloud account
    Whoami(login::IssuerArgs),
    /// Cloud tools of `mosio mcp`: login status and calls to Mosio Cloud's REST API (needs `mosio login`)
    Cloud(cloud::CloudArgs),
    /// The project's Kit (kit/kit.md): check and apply offline; list, pull, push, status, diff, log, restore with Mosio Cloud
    Kit(crate::kit_cmd::KitArgs),
    /// Serve Mosio to an agent CLI over MCP (stdio), or install it into Claude Code, Codex and Cursor
    Mcp(mcp::McpArgs),
    /// The task container of Mosio Cloud's worker: runs TASK (media) from a signed-URL manifest in TASK_MANIFEST
    #[command(hide = true)]
    Task(task::TaskArgs),
    /// The Cloud Run render image's entrypoint: job, serve (HTTP service on $PORT), plan, part, assemble, doctor, info
    #[cfg(target_os = "linux")]
    #[command(hide = true)]
    Cloudrun(cloudrun::CloudrunArgs),
    /// Start the local Studio (127.0.0.1) and open a project in it; prints {ok, url, token, project} and runs until Ctrl-C
    Studio(studio::StudioArgs),
    /// Verify the pinned toolchain (Chromium, FFmpeg, libraries, fonts) and print the fingerprint
    Doctor {
        #[arg(long)]
        mosio_home: Option<PathBuf>,
    },
    /// Download the pinned toolchain (Chromium, FFmpeg, fonts, scene libraries) into $MOSIO_HOME and verify every file; no Node needed
    Setup(setup::SetupArgs),
    /// Lint + dependency scan without rendering (every mosio.json below each path)
    #[command(after_help = "Examples:\n  mosio check my-video\n  mosio check .   every project below this folder")]
    Check {
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        /// do not require referenced files to exist
        #[arg(long)]
        no_files: bool,
    },
    /// Make a project renderable offline: pinned libraries, external files downloaded into assets/ext, paths, mosio.json
    #[command(
        after_help = "Runs by itself before check, render, preview, stills and inspect; every change is a W_NORMALIZED warning.\nExamples:\n  mosio fix my-video"
    )]
    Fix { project: PathBuf },
    /// List semantic IDs; report text elements without one; --write adds them to the source
    Ids {
        project: PathBuf,
        #[arg(long)]
        write: bool,
    },
    /// Render individual frames of one scene to raw-RGBA hashes (and PNGs), requested in any order, on N pages. Each frame
    /// is the one a render produces: the page replays the scene from frame 0 up to it (a frame earlier than the last
    /// one reloads the page), unless --direct or the scene's "seek": "direct" seeks straight to it
    Frames(FramesArgs),
    /// Cache inspection
    Cache {
        #[command(subcommand)]
        op: CacheOp,
    },
    /// Dry run: which units are reused or re-rendered, and why
    Plan {
        project: PathBuf,
        #[command(flatten)]
        v: VideoArg,
        #[command(flatten)]
        r: RenderArgs,
    },
    /// Incremental render + export; records a revision
    #[command(
        group(clap::ArgGroup::new("dest").args(["share", "cloud", "hub"])),
        after_help = "Examples:\n  mosio render my-video\n  mosio render my-video --draft -o draft.mp4   a quick half-size preview\n  mosio render my-video --share                render here, put the video in your Mosio Cloud workspace\n  mosio render my-video --cloud -o final.mp4   render in Mosio Cloud\n\nThe answer is one JSON document; `output` in it is the path of the video file."
    )]
    Render {
        project: PathBuf,
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// ignore and do not touch the cache (clean reference render)
        #[arg(long)]
        no_cache: bool,
        /// re-render every scene and transition instead of reusing what did not change since the last render; the result
        /// still refreshes the cache and records a revision (the cache is on by default)
        #[arg(long, conflicts_with = "no_cache")]
        fresh: bool,
        /// skip the per-scene determinism canary
        #[arg(long)]
        no_canary: bool,
        #[arg(short, long, default_value = "render", allow_hyphen_values = true)]
        message: String,
        /// stream progress events as JSON lines on stderr. Chromium projects: revision, plan, segment,
        /// progress, finalize, then done | failed | cancelled; hybrid (native media) projects: per-unit progress
        #[arg(long, value_parser = ["jsonl"])]
        progress: Option<String>,
        #[command(flatten)]
        v: VideoArg,
        #[command(flatten)]
        base: BaseArgs,
        #[command(flatten)]
        r: RenderArgs,
        /// what draws the frames. auto (the default: mnext when its program is installed and takes the video, else
        /// Chromium), mnext (the renderer without a browser: $MOSIO_MNEXT, else `mnext` next to mosio; stops with the
        /// reasons when it would not draw the video as Chromium does) or chromium. $MOSIO_ENGINE sets the default. mnext
        /// runs page scripts without the browser's sandbox: where a sandbox is required, Chromium renders
        #[arg(long, value_enum, conflicts_with_all = ["cloud", "hub"], hide_possible_values = true)]
        engine: Option<Engine>,
        // boxed: the variant is otherwise over clippy's large_enum_variant limit on Windows, where a PathBuf is larger
        #[command(flatten)]
        split: Box<SplitArgs>,
        /// retired: renders in Mosio Cloud instead (same as --cloud; a draft unless --final) and prints W_HUB_RETIRED. The
        /// REMOTE is ignored. Goes away in the next release
        #[arg(long, value_name = "REMOTE", conflicts_with_all = ["no_cache", "fresh", "no_canary"], hide = true)]
        hub: Option<String>,
        /// with --hub: a final cloud render instead of a draft
        #[arg(long = "final", requires = "hub", hide = true)]
        hub_final: bool,
        /// a quick preview: the `draft` output preset (built in: half size, quick encode; a project's own `draft` wins).
        /// Same as --preset draft; with --cloud the cloud renders the draft. Render the final once the draft looks right
        #[arg(long, conflicts_with_all = ["preset", "hub_final"])]
        draft: bool,
        /// with --hub: the longest wait for the cloud render, in minutes
        #[arg(long, value_name = "MIN", default_value_t = 30, requires = "hub", hide = true)]
        hub_timeout: u64,
        /// render here as usual, then upload the project and the video to your Mosio Cloud workspace as a finished video
        /// (no credits; needs `mosio login`) and print the Studio link and the review link for your client
        #[arg(long)]
        share: bool,
        /// render in Mosio Cloud instead of here (costs credits like any cloud render; needs `mosio login`): upload the
        /// project, wait for the render and print the Studio and review links; -o also downloads the video
        #[arg(long, conflicts_with_all = ["no_cache", "fresh", "no_canary"])]
        cloud: bool,
        /// with --share or --cloud: the video's title in the workspace (default: the manifest's title or name, else the
        /// project folder's name)
        #[arg(long, value_name = "TEXT", requires = "dest")]
        title: Option<String>,
        /// with --share or --cloud: create a new cloud video instead of adding a version to the one linked earlier
        /// (`.mosio/cloud.json`)
        #[arg(long = "new", requires = "dest")]
        new_video: bool,
        /// with --cloud: the longest wait for the render, in minutes
        #[arg(long, value_name = "MIN", default_value_t = 30, requires = "dest", conflicts_with_all = ["share", "hub"])]
        timeout: u64,
        /// with --share or --cloud: overwrite the linked cloud video even when it has edits made in Studio since this
        /// project was last shared or pulled (without it the run stops with E_SHARE_STUDIO_NEWER; `mosio pull P
        /// --cloud` gets those edits instead)
        #[arg(long, requires = "dest")]
        force: bool,
    },
    /// Join the parts of a split render (`render --plan`, `render --part`) by stream copy and mix the audio once
    RenderAssemble {
        project: PathBuf,
        /// the plan the parts were rendered from
        #[arg(long, value_name = "FILE")]
        plan: PathBuf,
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// read the segments of every part whose units are all in this segment cache from it; such a part needs no part
        /// file. When all of them are, the output is byte-identical to a single render
        #[arg(long, value_name = "DIR")]
        cache_dir: Option<PathBuf>,
        #[command(flatten)]
        v: VideoArg,
        /// the part files (each with its .part.json and .frames.json next to it), in any order; optional for the
        /// parts --cache-dir covers
        parts: Vec<PathBuf>,
    },
    /// Structured edit by semantic ID
    Edit {
        project: PathBuf,
        #[command(flatten)]
        base: BaseArgs,
        #[command(subcommand)]
        op: EditOp,
    },
    /// Snapshot the project as a revision
    Commit {
        project: PathBuf,
        #[arg(short, long, default_value = "commit", allow_hyphen_values = true)]
        message: String,
        #[command(flatten)]
        base: BaseArgs,
        /// a retry with the same key returns the revision the first attempt made instead of committing again
        #[arg(long, value_name = "KEY")]
        idempotency_key: Option<String>,
        /// a user request that led to this revision, kept with it and shown by `mosio log` (repeatable, at most 20)
        #[arg(long, value_name = "TEXT")]
        prompt: Vec<String>,
        /// the model that made the change, kept with the revision (for example claude-sonnet-4-5)
        #[arg(long, value_name = "ID")]
        model: Option<String>,
    },
    /// Revision history (with the current working-tree token)
    Log {
        project: PathBuf,
        /// the history of this take instead of the current one (read only)
        #[arg(long)]
        take: Option<String>,
    },
    /// HEAD, working-tree token and changed files, without creating a revision
    Status { project: PathBuf },
    /// Create a new project (format 1): mosio.json with one starter scene; records the first revision
    #[command(after_help = "Examples:\n  mosio init my-video\n  mosio init reel --width 1080 --height 1920   a vertical video")]
    Init {
        /// the folder to create (or fill, when it has no mosio.json yet)
        project: PathBuf,
        /// the video's name (default: the folder name)
        #[arg(long)]
        name: Option<String>,
        /// pixels
        #[arg(long, default_value_t = 1920)]
        width: u32,
        /// pixels
        #[arg(long, default_value_t = 1080)]
        height: u32,
        /// frames per second
        #[arg(long, default_value_t = 30)]
        fps: u32,
        /// length of the starter scene in seconds
        #[arg(long, default_value_t = 5)]
        seconds: u32,
        /// do not write the Mosio instructions block into AGENTS.md (and the `@AGENTS.md` line into CLAUDE.md)
        #[arg(long)]
        no_agents_md: bool,
    },
    /// Upgrade mosio.json to the current format (0 -> 1); records a revision. Only the version changes.
    Migrate {
        project: PathBuf,
        /// print the change without writing it
        #[arg(long)]
        dry_run: bool,
        /// recovery for a revision store that cannot migrate (E_MIGRATE_RECORD): move the unreadable record
        /// .mosio/revs/ID.json to .mosio/quarantine/ (kept, never deleted); the project format is not changed
        #[arg(long, value_name = "ID", conflicts_with = "dry_run")]
        quarantine: Option<String>,
        #[command(flatten)]
        base: BaseArgs,
    },
    /// Semantic diff between two revisions (default: HEAD's parent .. working tree)
    Diff { project: PathBuf, from: Option<String>, to: Option<String> },
    /// Restore a revision (every unchanged unit is then a cache hit)
    Rollback {
        project: PathBuf,
        rev: String,
        #[command(flatten)]
        base: BaseArgs,
    },
    /// Merge a take or revision into the current take, element by element. Conflicts (both sides changed the same
    /// field of the same element) are listed and nothing is written; answer them with --resolve. Experimental.
    Merge {
        project: PathBuf,
        /// the take, tag or revision to merge into the current take
        target: String,
        /// report what the merge would do (clean or conflicts) and write nothing
        #[arg(long)]
        dry_run: bool,
        /// answer a conflict: FILE#ID.FIELD=ours|theirs|<json> (the `key` of a conflict names it); repeatable
        #[arg(long = "resolve", value_name = "FILE#ID.FIELD=CHOICE")]
        resolve: Vec<String>,
        /// message of the merge revision
        #[arg(short, long)]
        message: Option<String>,
        #[command(flatten)]
        base: BaseArgs,
    },
    /// Three-way merge of one file from three files (used by the agent host to merge a proposal onto a project that
    /// moved). Writes the merged bytes to --out, or reports the conflicts. Experimental.
    #[command(hide = true)]
    MergeFile {
        /// the path the file has in the project (its extension picks the merge)
        #[arg(long)]
        path: String,
        /// the common ancestor's file ("-" when the file did not exist there)
        #[arg(long)]
        base: String,
        #[arg(long)]
        ours: String,
        #[arg(long)]
        theirs: String,
        /// where to write the merged file
        #[arg(long)]
        out: PathBuf,
        #[arg(long = "resolve", value_name = "FILE#ID.FIELD=CHOICE")]
        resolve: Vec<String>,
    },
    /// Takes: named lines of work in one project (a take is a branch of the revision history). An agent tries two
    /// directions as two takes, you compare them and keep one. Experimental.
    Take {
        #[command(subcommand)]
        cmd: TakeCmd,
    },
    /// Tags: names for approved revisions. A tag never moves and keeps its revision from `gc`. Experimental.
    Tag {
        #[command(subcommand)]
        cmd: TagCmd,
    },
    /// Move the current take back to where it was before its latest move (a commit, a rollback, a keep) and restore
    /// the working tree. Repeat to go further back. Experimental.
    Undo {
        project: PathBuf,
        /// undo another take than the current one (only its ref moves; the working tree is not touched)
        #[arg(long, value_name = "NAME")]
        take: Option<String>,
        #[command(flatten)]
        base: BaseArgs,
    },
    /// The moves of a take, newest first (`NAME@{n}` names an entry). Default: the current take. Experimental.
    Reflog {
        project: PathBuf,
        /// the take (or HEAD)
        name: Option<String>,
        /// show only the newest N entries
        #[arg(short = 'n', long, value_name = "N")]
        limit: Option<usize>,
    },
    /// Git bridge: write the revision history as a normal git repository (`export`), or read a repository's commits into
    /// the revision store (`import`). Needs git on PATH. Experimental.
    Git {
        #[command(subcommand)]
        cmd: GitCmd,
    },
    /// Maintainer tools for the deploy scripts; not for users.
    #[command(hide = true)]
    Internal {
        #[command(subcommand)]
        cmd: InternalCmd,
    },
    /// Remotes: other copies of the project history. `remote add` names one (a directory, a file:// URL or an
    /// http(s):// URL), `remote serve` runs the reference server for a bare store. Experimental.
    Remote {
        #[command(subcommand)]
        cmd: RemoteCmd,
    },
    /// Send a take (default: the current one) and the tags to a remote: revisions, then only the files and chunks the
    /// remote lacks (on parallel workers, big files streamed and resumable), then a compare-and-swap of the remote's
    /// refs. Never moves a remote take backwards or sideways (E_SYNC_DIVERGED) or a remote tag (E_SYNC_TAG_EXISTS)
    /// without --force. Experimental.
    Push {
        project: PathBuf,
        /// the remote (default: origin, or the only one)
        remote: Option<String>,
        /// the take to push (default: the current one)
        take: Option<String>,
        /// move the remote take even when it is not a fast-forward, and a remote tag that is at another revision (both
        /// recorded in the remote's reflog)
        #[arg(long)]
        force: bool,
        /// upload workers (default: MOSIO_SYNC_JOBS, else 4; 1 to 16)
        #[arg(long)]
        jobs: Option<usize>,
        /// send the take only, not the tags
        #[arg(long)]
        no_tags: bool,
        /// print the JSON document (default: a short report for a terminal)
        #[arg(long)]
        json: bool,
    },
    /// Download what the remote has: its takes appear as remote-tracking refs (refs/remotes/NAME/TAKE); no take of
    /// yours moves. Experimental.
    Fetch {
        project: PathBuf,
        remote: Option<String>,
        /// leave the remote's tags
        #[arg(long)]
        no_tags: bool,
        /// print the JSON document (default: a short report for a terminal)
        #[arg(long)]
        json: bool,
    },
    /// Fetch, then move a take (default: the current one) forward to the remote's tip. Fast-forward only: a take that
    /// has diverged is E_SYNC_DIVERGED. Experimental.
    Pull {
        project: PathBuf,
        remote: Option<String>,
        /// the take to pull (default: the current one)
        take: Option<String>,
        /// leave the remote's tags
        #[arg(long)]
        no_tags: bool,
        /// pull from Mosio Cloud instead of a remote: the files of the video this project was shared to (`render
        /// --share`/`--cloud`), with the edits made in Studio, after a revision of the local files (`mosio undo` goes back)
        #[arg(long, conflicts_with_all = ["remote", "take", "no_tags"])]
        cloud: bool,
        /// print the JSON document (default: a short report for a terminal)
        #[arg(long)]
        json: bool,
    },
    /// Copy a remote into a new project directory. With --lazy-media the large files are left on the remote and
    /// downloaded when a render, checkout or export reads them. Experimental.
    Clone {
        url: String,
        dir: PathBuf,
        #[arg(long)]
        lazy_media: bool,
        /// print the JSON document (default: a short report for a terminal)
        #[arg(long)]
        json: bool,
    },
    /// Check the revision store and the blob store: every blob hashes to its name, every revision's blobs and parents
    /// exist, the log agrees. Findings have a severity (error, warning, info), a stable code and a fix hint; the exit
    /// code is 1 when there is an error. Experimental.
    Fsck {
        project: PathBuf,
        /// print the JSON document (default: a short report for a terminal)
        #[arg(long)]
        json: bool,
        /// check that blobs exist but do not re-hash them (a bit flip or truncation is then not seen)
        #[arg(long)]
        quick: bool,
        /// check a remote instead of this project: walk it from its refs and verify every revision, tree, file and
        /// chunk (a remote name, a URL or a path)
        #[arg(long, value_name = "REMOTE")]
        remote: Option<String>,
    },
    /// Delete blobs that no revision and no in-use cache entry refers to and that are older than the expiry (default
    /// 14 days), under the project lock. Refuses on a damaged store (E_GC_DAMAGED). Experimental.
    Gc {
        project: PathBuf,
        /// report what would be freed and change nothing
        #[arg(long)]
        dry_run: bool,
        /// print the JSON document (default: a short report for a terminal)
        #[arg(long)]
        json: bool,
        /// spare anything younger than this: 30s, 15m, 12h, 14d, or 0 for no grace (only safe when nothing else writes)
        #[arg(long, value_name = "AGE", default_value = fsck::DEFAULT_EXPIRE_TEXT)]
        expire: String,
        /// also move loose objects (chunks, manifests, small blobs) that are in use and older than the expiry into pack files
        #[arg(long)]
        pack: bool,
        /// also delete revision records that no take, tag or recent reflog entry reaches (a dropped take, a crashed
        /// commit) and reflog lines past `--reflog-expire`; without it every record is kept
        #[arg(long)]
        prune_revisions: bool,
        /// how long a reflog line keeps its revisions alive with --prune-revisions
        #[arg(long, value_name = "AGE", default_value = "90d")]
        reflog_expire: String,
    },
    /// A revision's record and its mosio.json as it was then, without restoring it (read-only)
    Show { project: PathBuf, rev: String },
    /// Stills at given frames (or scene beats) + a contact sheet + element boxes
    #[command(after_help = "Examples:\n  mosio preview my-video\n  mosio preview my-video --scene intro --frames 0,30")]
    Preview {
        project: PathBuf,
        /// render an older revision (id, prefix or HEAD) from the revision store instead of the working tree; read-only,
        /// output defaults to out/revisions/<id>/
        #[arg(long)]
        revision: Option<String>,
        #[arg(long)]
        scene: Option<String>,
        /// comma list of scene-local frames; default = beats
        #[arg(long)]
        frames: Option<String>,
        /// one scene and its frames, SCENE=F[,F...]; repeat it for several scenes (the Storyboard: one run, scenes
        /// rendered in parallel). Replaces --scene and --frames
        #[arg(long = "at", value_name = "SCENE=FRAMES")]
        at: Vec<String>,
        /// stream one `still` event per finished still as JSON lines on stderr
        #[arg(long, value_parser = ["jsonl"])]
        progress: Option<String>,
        /// seek straight to each frame instead of replaying the scene from frame 0 (as a scene's "seek": "direct")
        #[arg(long)]
        direct: bool,
        #[arg(short, long)]
        out: Option<PathBuf>,
        #[command(flatten)]
        r: RenderArgs,
    },
    /// A contact sheet at time anchors: scene.start, scene.end, transition.start, transition.end, frame numbers, seconds (1.5s). JSON: stills[] (each with boxes and a measured palette), palette (all stills: ground, accents, chromatic_share), anchors, unresolved
    Stills {
        project: PathBuf,
        /// render an older revision (id, prefix or HEAD) from the revision store instead of the working tree; read-only,
        /// output defaults to out/revisions/<id>/
        #[arg(long)]
        revision: Option<String>,
        /// comma list, e.g. scene.start,scene.end,transition.end,45,2.5s (frames and seconds are scene-local)
        #[arg(long)]
        at: String,
        #[arg(long)]
        scene: Option<String>,
        /// seek straight to each frame instead of replaying the scene from frame 0 (as a scene's "seek": "direct"):
        /// for scenes whose picture depends only on the frame number; a scene that uses the clock, rAF, timers or
        /// RNG after load is replayed anyway
        #[arg(long)]
        direct: bool,
        #[arg(short, long)]
        out: Option<PathBuf>,
        #[command(flatten)]
        r: RenderArgs,
    },
    /// An element's text runs (direct text and inline children's text) and whether `edit text` can edit it in place
    TextRuns { project: PathBuf, id: String },
    /// One review image of the seams: the frames just before and after every cut or transition, plus the first and
    /// last frame, labelled with role, scene, frame and time; and a JSON manifest
    ReviewSheet {
        project: PathBuf,
        /// output directory (default <project>/out/review-sheet)
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// draw each visible element's box and data-mosio-id on the tiles
        #[arg(long)]
        ids: bool,
        /// also write review-sheet-phone.png, with tiles at the width a phone shows the film
        #[arg(long)]
        phone: bool,
        /// tile width of the phone sheet, px (a phone held upright)
        #[arg(long, default_value_t = review_sheet::PHONE_WIDTH)]
        phone_width: u32,
        /// width of one tile of review-sheet.png, px
        #[arg(long, default_value_t = 480)]
        tile_width: u32,
        /// tiles per row
        #[arg(long, default_value_t = 4)]
        columns: u32,
        #[command(flatten)]
        r: RenderArgs,
    },
    /// Visual QA at the beats of each scene (overflow, off-canvas, covered text, contrast, font fallback, errors, determinism)
    Inspect {
        project: PathBuf,
        #[arg(long)]
        scene: Option<String>,
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// do not write a crop PNG of each finding's element
        #[arg(long)]
        no_crops: bool,
        /// also play each scene frame by frame for one-frame pops and position jumps (bounded; see docs)
        #[arg(long)]
        motion: bool,
        /// a move of more than this many px between adjacent frames can be a W_POSITION_JUMP
        #[arg(long, default_value_t = 200.0)]
        jump_px: f64,
        /// seek straight to each beat instead of replaying the scene from frame 0 (a scene that uses the clock, rAF,
        /// timers or RNG after load is replayed anyway): a heavy WebGL scene costs a few frames, not every frame
        #[arg(long)]
        direct: bool,
        #[command(flatten)]
        r: RenderArgs,
    },
    /// Add one or more items to the current project: `mosio add blueprint font-caveat` (same as `mosio registry add`)
    Add(AddCli),
    /// Remove a skill that `mosio add` installed: exactly the files its lock recorded
    Remove(RemoveCli),
    /// Restore the skills a project's lock records (missing large assets from the cache or the registry) and verify every hash
    Install(InstallCli),
    /// Find registry items by words: `mosio search kinetic` (same as `mosio registry search`)
    Search(SearchCli),
    /// The motion registry: search, list and add ready-made scenes (text effects, transitions, shaders, UI, icons)
    Registry {
        #[command(subcommand)]
        op: RegistryOp,
    },
    /// Convert a HyperFrames project (index.html + window.__timelines) into a Mosio project
    ImportHyperframes {
        src: PathBuf,
        dst: PathBuf,
        #[arg(long, default_value_t = 30)]
        fps: u32,
    },
    /// What this machine can render: host, Chromium profiles (WebGL, WebGPU), Blender; checks a project's "requires"
    Caps {
        #[arg(long)]
        project: Option<PathBuf>,
        /// also render one tiny EEVEE + Cycles frame (proves the headless GPU context; ~20 s)
        #[arg(long)]
        blender_render_test: bool,
        /// skip probing the WebGPU SwiftShader profile
        #[arg(long)]
        no_webgpu: bool,
        /// also probe the GPU renderer profiles (webgl/webgpu "gpu") on a host without a GPU (default: only with a GPU)
        #[arg(long)]
        gpu_profiles: bool,
    },
    /// 3D inspection of a mosio-three scene at frames (hierarchy, transforms, camera, materials, lights, clips, picks),
    /// or of a Blender render's cached snapshot (--render)
    Inspect3d {
        project: PathBuf,
        #[arg(long)]
        scene: Option<String>,
        /// comma list of scene-local frames (default 0)
        #[arg(long)]
        frames: Option<String>,
        /// raycast pick at canvas CSS pixels, e.g. --pick 960,540 (repeatable)
        #[arg(long)]
        pick: Vec<String>,
        /// include objects without a semantic id
        #[arg(long)]
        all: bool,
        /// inspect a render source's cached snapshot instead of a live scene
        #[arg(long)]
        render: Option<String>,
        /// dispose the stage after inspection and report leaked GPU resources
        #[arg(long)]
        dispose: bool,
        /// seek directly in the given frame order (no canonical replay, no capture): scene-state seek safety
        #[arg(long)]
        direct: bool,
        #[command(flatten)]
        r: RenderArgs,
    },
    /// Render external render sources (Blender): all, one (--render), selected frames (--frames), final or proxy
    Renders {
        project: PathBuf,
        #[arg(long)]
        render: Option<String>,
        #[arg(long)]
        frames: Option<String>,
        #[arg(long, default_value = "final")]
        quality: String,
        /// only report status (hit / partial / miss), render nothing
        #[arg(long)]
        status: bool,
        /// per-render timeout; default: each render source's timeout_s, else 3600
        #[arg(long)]
        timeout_s: Option<u64>,
        #[arg(long, default_value_t = 1)]
        retries: u32,
        #[arg(long)]
        threads: Option<u32>,
    },
    /// Static analysis of glTF/GLB assets: dependencies, identity hash, hierarchy, semantic IDs, bounds, clips, diagnostics
    Assets3d {
        project: PathBuf,
        #[arg(long)]
        asset: Option<String>,
        /// semantic id prefix for named nodes (default: file stem)
        #[arg(long)]
        prefix: Option<String>,
    },
    /// Clean-render oracle: frame/PCM hashing and comparison
    Oracle {
        #[command(subcommand)]
        cmd: OracleCmd,
    },
    /// Native media: probe, stills, filmstrips, waveforms, proxies, decode benchmark, clip edits, artifacts
    Media {
        #[command(subcommand)]
        cmd: media_cli::MediaCmd,
    },
    /// Speech models for `mosio media transcribe`: list, pull (the only download), rm
    Models {
        #[command(subcommand)]
        cmd: models::ModelsCmd,
    },
    /// Review notes (mosio.notes/1): a region on a frame or time range plus a comment, answered by agents; versioned
    Notes {
        #[command(subcommand)]
        cmd: notes::NotesCmd,
    },
    /// What the person is looking at in Studio (mosio.focus/1): selection, playhead, scene, open note, with its age
    Focus {
        project: PathBuf,
        /// print the JSON document (default: a short summary for a terminal)
        #[arg(long)]
        json: bool,
        /// report the focus as stale after this many seconds without a change in Studio
        #[arg(long, value_name = "S", default_value_t = focus::STALE_AFTER_S)]
        stale_after: u64,
    },
    /// Whether an external agent CLI is connected through `mosio mcp` (mosio.agent/1)
    Agent {
        #[command(subcommand)]
        cmd: AgentCmd,
    },
    /// Scene introspection
    Scene {
        #[command(subcommand)]
        op: SceneOp,
    },
}
