//! The top-level `Cli` and the argument structs shared by several commands.

use super::*;

/// `mosio --version`: `0.1.0 (82bc0c6, 2026-11-26)`, the crate version with the commit and its date.
pub(crate) fn version_long() -> &'static str {
    static V: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| mosio_telemetry::version_long(mosio_telemetry::release_version!()));
    V.as_str()
}

#[derive(Parser)]
#[command(
    name = "mosio",
    version = version_long(),
    about = "Mosio: make, preview and render videos from the terminal or through your own agent",
    help_template = super::help::HELP_TEMPLATE,
    after_help = super::help::GROUPED
)]
pub(crate) struct Cli {
    /// toolchain.lock.json (default: $MOSIO_LOCK, else next to the mosio executable or in $MOSIO_HOME; never the current directory)
    #[arg(long, global = true)]
    pub(crate) lock: Option<PathBuf>,
    /// let a project that requests `"trust": "trusted"` run its Blender scene code without the sandbox (also
    /// MOSIO_TRUST_BLENDER=1). A project file can only request this, never grant it
    #[arg(long, global = true)]
    pub(crate) trust_blender: bool,
    /// require Chromium's own sandbox (also MOSIO_SANDBOX=1): stop with the fix if it cannot start. Without it the
    /// default is auto: the sandbox when it can start, else `--no-sandbox` with a `W_NO_SANDBOX` warning (root,
    /// AppArmor, no user namespaces). On Ubuntu 23.10+ it needs an AppArmor profile (`E_BROWSER_SANDBOX_USERNS` says how)
    #[arg(long, global = true)]
    pub(crate) sandbox: bool,
    /// run Chromium without its sandbox on purpose, no warning (also MOSIO_SANDBOX=0)
    #[arg(long = "no-sandbox", global = true, conflicts_with = "sandbox")]
    pub(crate) no_sandbox: bool,
    #[command(subcommand)]
    pub(crate) cmd: Cmd,
}

/// Split render (`docs/CLI.md`, "Split render"): `--plan` writes a plan, `--part N --plan FILE` renders one part.
#[derive(clap::Args, Clone, Default)]
pub(crate) struct SplitArgs {
    /// plan a split render and write the plan to -o (or `PLAN.json`); with --part: the plan to render a part of
    #[arg(long, value_name = "FILE", num_args = 0..=1)]
    pub(crate) plan: Option<Option<PathBuf>>,
    /// with --plan: the number of parts to aim for (at most one per unit; default: as many as `--max-frames` needs)
    #[arg(long, value_name = "K")]
    pub(crate) parts: Option<usize>,
    /// with --plan: the most output frames a part may hold (default 450 when --parts is not given)
    #[arg(long, value_name = "N")]
    pub(crate) max_frames: Option<u32>,
    /// render only part N (0-based) of the plan given with --plan, to -o: video only, joinable without re-encoding
    #[arg(long, value_name = "N")]
    pub(crate) part: Option<usize>,
    /// the segment cache directory to read and write instead of the project's `.mosio/cache` (a shared or synced one).
    /// With --plan it marks the units and parts that cache already holds (`cached`); with --part it is where the
    /// part's segments are read from and written to
    #[arg(long, value_name = "DIR")]
    pub(crate) cache_dir: Option<PathBuf>,
    /// render only the time range from SECONDS (default 0) to --end: the output starts at 0 and carries the audio of
    /// that range, so ranges rendered one after another join into the whole video (docs/CLI.md, "Time ranges").
    /// Rounded to the nearest frame; the units it needs are cached as in a whole render
    #[arg(long, value_name = "SECONDS")]
    pub(crate) start: Option<f64>,
    /// with or without --start: render only up to SECONDS (exclusive; default the end of the video)
    #[arg(long, value_name = "SECONDS")]
    pub(crate) end: Option<f64>,
}

/// `--timeout-ms` when it is not given.
pub(crate) const DEFAULT_TIMEOUT_MS: u64 = 15000;

#[derive(clap::Args, Clone)]
pub(crate) struct RenderArgs {
    /// output preset from mosio.json "output"; `draft` is built in when the project defines none: half size, quick encode
    /// (a fast preview; a project with video tracks or captions is halved too unless its width or height is not a multiple of 4)
    #[arg(long, default_value = "default")]
    pub(crate) preset: String,
    /// `mosio render` on this machine: the H.264 encoder. libx264 (default, deterministic; `auto` with --fast), auto (the
    /// first hardware encoder that works here), nvenc, vaapi, qsv or videotoolbox; falls back to libx264 when missing. A
    /// hardware encoder needs an FFmpeg built with it ($MOSIO_HW_FFMPEG or the system's); its output differs per GPU and driver
    #[arg(long, value_parser = ["libx264", "auto", "nvenc", "vaapi", "qsv", "videotoolbox"])]
    pub(crate) encoder: Option<String>,
    /// `mosio render` on this machine: a faster encode that looks the same but is not bit-exact. Same capture as
    /// without it; the conversion to YUV skips swscale's exact rounding, x264 runs `veryfast`, and the encode moves to a
    /// hardware encoder when one works here (as `--encoder auto`; libx264 otherwise, without a warning). Its output
    /// is cached apart from exact renders. Not for split renders (docs/CLI.md, "Fast renders")
    #[arg(long)]
    pub(crate) fast: bool,
    /// parallel browsers; default one per three CPUs (at most 4), fewer when memory is short
    #[arg(long)]
    pub(crate) workers: Option<usize>,
    /// frame-ready barrier timeout per frame
    #[arg(long, default_value_t = DEFAULT_TIMEOUT_MS)]
    pub(crate) timeout_ms: u64,
    /// test hook: delay serving a path, e.g. --delay /assets/fonts/Inter-Bold.otf=60000
    #[arg(long = "delay", value_name = "PATH=MS")]
    pub(crate) delays: Vec<String>,
    /// render quality of `mosio render` (docs/RENDER.md): high (the default on every platform: JPEG q95 screenshots
    /// piped to x264) or fast (a draft: the same pipe with JPEG q85 and x264 veryfast). $MOSIO_QUALITY sets the default.
    /// Transparent output and projects with video tracks render with PNG layers whatever is asked; W_CAPTURE_FALLBACK
    /// says so. Old names still work: master = high, small = fast, lossless = the png reference
    #[arg(long, value_parser = clap::builder::PossibleValuesParser::new([
        clap::builder::PossibleValue::new("fast"),
        clap::builder::PossibleValue::new("high"),
        clap::builder::PossibleValue::new("small").hide(true),
        clap::builder::PossibleValue::new("master").hide(true),
        clap::builder::PossibleValue::new("lossless").hide(true),
    ]))]
    pub(crate) quality: Option<String>,
    /// frame capture, overrides --quality: png (lossless reference) or jpeg:Q (JPEG screenshots, e.g. jpeg:95 = what
    /// --quality high uses). canvas capture lives on the canvas-experimental branch and is an error here
    #[arg(long)]
    pub(crate) capture: Option<String>,
    /// quality of external render artifacts (Blender) shown by scenes: final | proxy
    #[arg(long, default_value = "final")]
    pub(crate) render_quality: String,
}

/// `mosio take ...`: mutations run under the project lock with the usual preconditions.
pub(crate) fn take_cmd(cmd: &TakeCmd) -> Result<Value> {
    Ok(match cmd {
        TakeCmd::New { project, name, from, title, goal, switch, base } => {
            let meta = base.meta()?;
            revision::guarded(project, &base.base(), |st| {
                takes::take_new(st, name, from.as_deref(), title.as_deref(), goal.as_deref(), *switch, &meta)
            })?
        }
        TakeCmd::List { project } => takes::take_list(&revision::Store::open(project)?)?,
        TakeCmd::Switch { project, name, snapshot, discard, base } => {
            let meta = base.meta()?;
            let mode = if *snapshot {
                takes::Dirty::Snapshot
            } else if *discard {
                takes::Dirty::Discard
            } else {
                takes::Dirty::Refuse
            };
            revision::guarded(project, &base.base(), |st| takes::take_switch(st, name, mode, &meta))?
        }
        TakeCmd::Compare { project, a, b } => takes::take_compare(&revision::Store::open(project)?, a, b)?,
        TakeCmd::Keep { project, name, into, resolve, base } => {
            let meta = base.meta()?;
            revision::guarded(project, &base.base(), |st| takes::take_keep(st, name, into.as_deref(), resolve.clone(), &meta))?
        }
        TakeCmd::Drop { project, name, base } => revision::guarded(project, &base.base(), |st| takes::take_drop(st, name))?,
    })
}

/// Run a read-only preview against revision `rev` of `project` (`None` = the working tree, as before). The revision's files are
/// copied into a temporary directory that is removed afterwards, so the working tree, HEAD and the index are never touched;
/// the images go to `out`, else `<project>/out/revisions/<id>/`. The result names the revision.
pub(crate) fn at_revision(
    project: &Path,
    rev: Option<&str>,
    out: Option<&Path>,
    f: impl FnOnce(&Path, Option<&Path>) -> Result<Value>,
) -> Result<Value> {
    let Some(rev) = rev else { return f(project, out) };
    let store = revision::Store::open(project)?;
    // refuses a multi-video project like `mosio show` (E_VIDEO_UNSUPPORTED) before anything is copied
    let id = store.show(rev)?["revision"]["id"].as_str().unwrap_or_default().to_string();
    let tmp = tempfile::tempdir()?;
    let r = store.export_revision(&id, tmp.path())?;
    let out = match out {
        Some(o) => o.to_path_buf(),
        None => revision_out_dir(project, &r.id)?,
    };
    let mut v = f(tmp.path(), Some(&out))?;
    v["revision"] = json!({ "id": r.id, "head": store.head().as_deref() == Some(r.id.as_str()), "read_only": true });
    Ok(v)
}

/// `<project>/out/revisions/<id>`, created through the same symlink-safe walk as every other default output directory:
/// a link at `out` or `out/revisions` is refused, never written through.
pub(crate) fn revision_out_dir(project: &Path, id: &str) -> Result<PathBuf> {
    Ok(review::OutDir::open(project, None, &format!("out/revisions/{id}"))?.dir().to_path_buf())
}

/// Which video of the project a command works on (docs/PROJECT-FORMAT.md "Videos").
#[derive(clap::Args, Clone, Default)]
pub(crate) struct VideoArg {
    /// the video to use: this id, else the active video (`mosio videos P set-active`), else the project's default,
    /// else the primary video
    #[arg(long, value_name = "ID")]
    pub(crate) video: Option<String>,
}

/// Preconditions for a mutation, checked atomically under the project lock.
#[derive(clap::Args, Clone, Default)]
pub(crate) struct BaseArgs {
    /// fail with E_REVISION_CONFLICT unless the working-tree token (from `mosio status`/`log`) still equals this
    #[arg(long, value_name = "TOKEN", global = true)]
    pub(crate) base_tree: Option<String>,
    /// fail with E_REVISION_CONFLICT unless HEAD still equals this revision id ("none" = no revision yet)
    #[arg(long, value_name = "REV", global = true)]
    pub(crate) base_rev: Option<String>,
    /// who makes the change, recorded in the revision: agent:<id>, human:<id> or system:<id>
    #[arg(long, value_name = "KIND:ID", global = true)]
    pub(crate) author: Option<String>,
}

impl BaseArgs {
    pub(crate) fn base(&self) -> revision::Base {
        revision::Base { tree: self.base_tree.clone(), rev: self.base_rev.clone() }
    }
    pub(crate) fn meta(&self) -> Result<revision::CommitMeta> {
        Ok(revision::CommitMeta {
            author: self.author.as_deref().map(revision::Author::parse).transpose()?,
            prompt: Vec::new(),
            model: None,
            idempotency_key: None,
            request_fingerprint: None,
        })
    }
}

#[derive(clap::Args)]
pub(crate) struct FramesArgs {
    pub(crate) project: PathBuf,
    #[arg(long)]
    pub(crate) scene: Option<String>,
    /// comma list (ranges a..b allowed), or "all"
    #[arg(long, default_value = "all")]
    pub(crate) frames: String,
    /// seq | random (seeded shuffle)
    #[arg(long, default_value = "seq")]
    pub(crate) order: String,
    /// number of independent browsers the frames are spread over
    #[arg(long, default_value_t = 1)]
    pub(crate) pages: usize,
    #[arg(long)]
    pub(crate) png_dir: Option<PathBuf>,
    /// seek straight to each frame, in the order asked, instead of replaying from frame 0 (as a scene's
    /// "seek": "direct"); comparing the hashes with a plain run tests that the scene is safe to seek directly
    #[arg(long)]
    pub(crate) direct: bool,
    #[arg(short, long)]
    pub(crate) out: Option<PathBuf>,
    #[command(flatten)]
    pub(crate) v: VideoArg,
    #[command(flatten)]
    pub(crate) r: RenderArgs,
}

#[derive(Subcommand)]
pub(crate) enum VideosOp {
    /// The videos of the project: id, name, size, rate, length, and which is primary, active and default
    List,
    /// Copy a video's program, transitions, audio and param values under a new id (scene documents are shared)
    Duplicate {
        /// the video to copy
        id: String,
        /// the new video's id: [a-z0-9][a-z0-9-]{0,31}
        #[arg(long = "as", value_name = "NEW")]
        new_id: String,
        #[arg(long)]
        name: Option<String>,
        /// aspect ratio of the copy, e.g. 9:16 (keeps the source's pixel count; both sides even)
        #[arg(long, value_name = "A:B", conflicts_with = "size")]
        ratio: Option<String>,
        /// exact size of the copy, e.g. 1080x1920 (even sides)
        #[arg(long, value_name = "WxH")]
        size: Option<String>,
        /// a retry with the same key and base returns the first result instead of copying again
        #[arg(long, value_name = "KEY")]
        idempotency_key: Option<String>,
        #[command(flatten)]
        base: BaseArgs,
    },
    /// `list` plus one video as a plain single-video manifest (default: the active video); for Studio's snapshot
    Resolve {
        /// the video to resolve instead of the active one
        #[arg(long, value_name = "ID")]
        video: Option<String>,
    },
    /// Record the active video (the default of commands without --video); not a revision
    SetActive {
        id: String,
        /// only if the video a command would use now is this one (compare-and-set)
        #[arg(long, value_name = "ID")]
        expect: Option<String>,
    },
}

/// Arguments of `mosio add` and `mosio registry add`.
#[derive(clap::Args)]
pub(crate) struct AddCli {
    /// one or more names: `blueprint` (tried as @mosio/blueprint, then a scene id of the older pack; `font-*` names also as
    /// @gfonts/<name>), or `@ns/name` exactly as written. A recipe's example project is copied and the recipe pinned
    #[arg(required = true, value_name = "NAME")]
    pub(crate) names: Vec<String>,
    /// project directory (default: the project the current directory is in, found by walking up to the nearest mosio.json)
    #[arg(long)]
    pub(crate) to: Option<PathBuf>,
    /// scene id (default: the item id; one name only)
    #[arg(long = "as")]
    pub(crate) scene: Option<String>,
    /// scene length: frames (90) or seconds (3s); default: the item's own length
    #[arg(long)]
    pub(crate) duration: Option<String>,
    /// override a variable of the item: name=value (repeatable; a list or object takes JSON; `registry show` lists them)
    #[arg(long = "var")]
    pub(crate) vars: Vec<String>,
    /// scene background: a colour, `transparent` or a gradient (default: the one the item was designed on)
    #[arg(long, visible_alias = "bg")]
    pub(crate) background: Option<String>,
    /// do not use the item's demo background and demo values: the project background and declared defaults
    #[arg(long)]
    pub(crate) no_demo: bool,
    /// fonts: install only the faces for these weights (comma-separated, e.g. 400,700); a variable face covers every
    /// weight in its range; default: all faces
    #[arg(long, value_delimiter = ',')]
    pub(crate) weights: Vec<String>,
    /// fonts: print what would be written (files, manifest, stylesheet) and write nothing
    #[arg(long)]
    pub(crate) dry_run: bool,
    /// write the files but record no revision (for a host that records its own)
    #[arg(long)]
    pub(crate) no_commit: bool,
    /// skills: install into your home folder (all projects) instead of this project
    #[arg(long)]
    pub(crate) global: bool,
    /// skills: the agents to install for, comma list of claude, codex, cursor, agents (default: Claude, plus the agents found)
    #[arg(long)]
    pub(crate) agent: Option<String>,
    /// skills: install the scripts without asking (they are never run, and get no executable bit)
    #[arg(long, short = 'y')]
    pub(crate) yes: bool,
    /// skills: also install the scripts of the skills it depends on without asking (`--yes` covers the named skill only)
    #[arg(long)]
    pub(crate) yes_all: bool,
}

/// Arguments of `mosio remove` and `mosio registry remove`.
#[derive(clap::Args)]
pub(crate) struct RemoveCli {
    /// the skill, `@namespace/name`
    pub(crate) id: String,
    /// project folder (default: the current directory)
    #[arg(long)]
    pub(crate) to: Option<PathBuf>,
    /// the skill was installed with --global
    #[arg(long)]
    pub(crate) global: bool,
}

/// Arguments of `mosio install`.
#[derive(clap::Args)]
pub(crate) struct InstallCli {
    /// project folder (default: the current directory)
    #[arg(long)]
    pub(crate) to: Option<PathBuf>,
    /// restore the global skills
    #[arg(long)]
    pub(crate) global: bool,
}

/// Arguments of `mosio search` and `mosio registry search`.
#[derive(clap::Args)]
pub(crate) struct SearchCli {
    /// words to search for; with none, every item is listed (`--limit` per `--page`, `total` in the result)
    pub(crate) query: Option<String>,
    #[arg(long)]
    pub(crate) category: Option<String>,
    /// search the namespaced registries (recipes, guides, scenes) instead of the scene pack: recipe, guide or scene
    #[arg(long = "type", value_name = "TYPE")]
    pub(crate) item_type: Option<String>,
    /// only items made for this ratio, e.g. 16:9 (namespaced registries)
    #[arg(long)]
    pub(crate) ratio: Option<String>,
    /// only this namespace, e.g. @mosio (namespaced registries)
    #[arg(long)]
    pub(crate) ns: Option<String>,
    /// only @mosio: skip the community directory (never touches the network for other namespaces)
    #[arg(long, conflicts_with = "ns")]
    pub(crate) official: bool,
    #[arg(long, default_value_t = 10)]
    pub(crate) limit: usize,
    /// 1-based page of `limit` results
    #[arg(long, default_value_t = 1)]
    pub(crate) page: usize,
}

#[derive(Subcommand)]
pub(crate) enum RegistryOp {
    /// Install the pinned registry pack (one optional download, sha256-verified; or --from FILE)
    Fetch {
        #[arg(long)]
        from: Option<PathBuf>,
    },
    /// Find items by words (id, name, tags, category, description), best first (also `mosio search`)
    Search(SearchCli),
    /// Page through the catalogue (40 per page), optionally one category
    List {
        #[arg(long)]
        category: Option<String>,
        #[arg(long, default_value_t = 1)]
        page: usize,
    },
    /// One item: variables, licence and source (`@ns/name`: metadata, licence, source and files of a namespaced item)
    Show { id: String },
    /// Read a recipe or guide as text for the agent (`@ns/name`); installs nothing. `--to P` also pins it in P's mosio.json
    Get {
        id: String,
        /// a project to pin the recipe in (`extensions."mosio.registry"`); also writes `.mosio/registry/<ns>/<name>@<version>.json`
        /// and replaces an older pin and snapshot of the recipe
        #[arg(long)]
        to: Option<PathBuf>,
        /// a project whose pin answers: read its pinned snapshot instead of the newest item (default: the current directory
        /// when it is a project)
        #[arg(long = "in")]
        project: Option<PathBuf>,
        /// read the registry's newest item even when the project pins one; the pin does not change
        #[arg(long)]
        latest: bool,
        /// print the JSON document instead of text
        #[arg(long)]
        json: bool,
    },
    /// Publish your own registry: turn a source folder (registry.source.json, recipes/, scenes/, guides/, fonts/) into
    /// registry.json and one <name>.json per item, hash-pinned and byte-reproducible
    Build {
        /// the source folder (default: the current directory)
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// output folder (default: DIR/public/r)
        #[arg(long)]
        out: Option<PathBuf>,
        /// override the homepage of registry.source.json
        #[arg(long)]
        homepage: Option<String>,
        /// print the JSON reply instead of a summary
        #[arg(long)]
        json: bool,
    },
    /// Publish items under your own namespace `@handle` on Mosio (needs `mosio login`); always shown as made by you, never official
    Publish {
        /// a registry source folder, an item folder (RECIPE.md, GUIDE.md or scene.html) or a .md / .html file (default: the current directory)
        #[arg(default_value = ".")]
        target: PathBuf,
        /// the handle to claim the first time (asked for at a terminal when omitted)
        #[arg(long)]
        handle: Option<String>,
        /// build and check locally, show what would be published, upload nothing (no login needed)
        #[arg(long)]
        dry_run: bool,
        /// licence (SPDX id) for a single item that names none; a skill must name its own
        #[arg(long)]
        license: Option<String>,
        /// where the item comes from: a canonical https URL (required unless the item says it)
        #[arg(long)]
        source: Option<String>,
        /// what it builds on: `@ns/name@1.2.0 remix` (or addon, port); repeatable. An addon also depends on its base
        #[arg(long = "based-on")]
        based_on: Vec<String>,
        /// publish only this item of a source folder
        #[arg(long)]
        item: Option<String>,
        /// the Mosio Cloud issuer (default: $MOSIO_ISSUER, else https://app.mosio.me/api/auth)
        #[arg(long)]
        issuer: Option<String>,
        /// publish a skill folder without asking to confirm the file list
        #[arg(long, short = 'y')]
        yes: bool,
        /// print the JSON reply instead of a summary
        #[arg(long)]
        json: bool,
    },
    /// Where a submission stands (pending review, approved or rejected with the reason): `mosio registry status @handle/name`
    Status {
        id: String,
        /// the Mosio Cloud issuer (default: $MOSIO_ISSUER, else https://app.mosio.me/api/auth)
        #[arg(long)]
        issuer: Option<String>,
    },
    /// Remove a skill that `mosio add` installed (same as `mosio remove`)
    Remove(RemoveCli),
    /// A local copy of a registry item to modify and publish as your own: `mosio registry remix @x/y --as @me/name`.
    /// Keeps the licence and credits, records what it is based on, starts at 0.1.0; publishes nothing
    Remix {
        /// the item to build on, `@namespace/name`
        id: String,
        /// your name for it, `@yourhandle/new-name`
        #[arg(long = "as")]
        as_id: String,
        /// the folder to write (default: ./new-name)
        #[arg(long)]
        to: Option<PathBuf>,
        /// print the JSON reply instead of a summary
        #[arg(long)]
        json: bool,
    },
    /// Check a built registry (an https URL or a folder): schema, every sha256, licences and namespace rules; reports all problems
    Validate {
        target: String,
        /// print the JSON reply instead of a summary
        #[arg(long)]
        json: bool,
    },
    /// Add one or more items to a project (a name alone is @mosio/<name>, else the older pack, `font-*` also @gfonts); then run check and inspect (also `mosio add`)
    Add(AddCli),
}
