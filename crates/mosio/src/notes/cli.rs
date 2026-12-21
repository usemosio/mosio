use super::*;

// ---- CLI ----------------------------------------------------------------------------------------------------------

#[derive(clap::Args)]
pub(crate) struct AddArgs {
    pub(super) project: PathBuf,
    /// global frame of the note (the project timeline)
    #[arg(long, conflicts_with = "time")]
    pub(super) frame: Option<u64>,
    /// time of the note in seconds
    #[arg(long)]
    pub(super) time: Option<f64>,
    /// end of a time range: exclusive global frame
    #[arg(long, conflicts_with = "end_time")]
    pub(super) end_frame: Option<u64>,
    /// end of a time range in seconds
    #[arg(long)]
    pub(super) end_time: Option<f64>,
    /// the region as JSON: {"kind":"box","rect":{"x":..,"y":..,"width":..,"height":..}}, {"kind":"point","at":{..}},
    /// {"kind":"arrow","from":{..},"to":{..}} or {"kind":"stroke","points":[{..},..]}; composition pixels
    #[arg(long, conflicts_with_all = ["point", "rect", "arrow"])]
    pub(super) shape: Option<String>,
    /// a point: x,y
    #[arg(long, allow_hyphen_values = true, conflicts_with_all = ["rect", "arrow"])]
    pub(super) point: Option<String>,
    /// a box: x,y,width,height
    #[arg(long = "box", allow_hyphen_values = true, conflicts_with = "arrow")]
    pub(super) rect: Option<String>,
    /// an arrow: x1,y1,x2,y2 (the tip is the second point)
    #[arg(long, allow_hyphen_values = true)]
    pub(super) arrow: Option<String>,
    /// the comment
    #[arg(long, allow_hyphen_values = true)]
    pub(super) text: String,
    /// what the note is about (Teks, Musik, Visual ...), up to 24 characters
    #[arg(long, allow_hyphen_values = true)]
    pub(super) label: Option<String>,
    /// frame (default), range, transition or audio: what the note is on
    #[arg(long)]
    pub(super) kind: Option<String>,
    /// drawings on the frame as JSON, 1600x900 space: [{"type":"pen","color":"#ff4d6d","points":[{"x":1,"y":2},..]},
    /// {"type":"rect","color":"#2f6bff","x":0,"y":0,"width":9,"height":9},{"type":"arrow","color":"#ffd24d","from":{..},"to":{..}}]
    #[arg(long, allow_hyphen_values = true)]
    pub(super) drawings: Option<String>,
    /// store the note without a capture image or element resolution (no browser is started)
    #[arg(long)]
    pub(super) no_capture: bool,
    /// return as soon as the note is written (`capture: "pending"`); the capture and the element come from a later
    /// `mosio notes capture`. The default waits for the capture, as before (`--wait-capture` says so explicitly)
    #[arg(long, conflicts_with_all = ["no_capture", "wait_capture"])]
    pub(super) defer_capture: bool,
    /// the `data-mosio-id` under the region, resolved by the caller (the web Studio's browser); needs `--element-rect`. No browser is started
    #[arg(long, requires = "element_rect", conflicts_with_all = ["no_capture", "defer_capture"])]
    pub(super) element: Option<String>,
    /// the element's box in composition pixels: X,Y,W,H
    #[arg(long, requires = "element", allow_hyphen_values = true)]
    pub(super) element_rect: Option<String>,
    /// a PNG (at most 1 MB) to store as the capture instead of taking one, with the region already drawn on it. No browser is started
    #[arg(long, conflicts_with_all = ["no_capture", "defer_capture"])]
    pub(super) capture_file: Option<PathBuf>,
    /// wait for the capture before returning (the default)
    #[arg(long)]
    pub(super) wait_capture: bool,
    #[command(flatten)]
    pub(super) base: BaseArgs,
    #[command(flatten)]
    pub(super) r: RenderArgs,
}

#[derive(Subcommand)]
pub(crate) enum NotesCmd {
    /// Add a note on a frame or time range, with a region; captures the frame with the region drawn on it
    Add(Box<AddArgs>),
    /// Notes, open first (JSON)
    List {
        project: PathBuf,
        /// open | resolved | wont-fix | all
        #[arg(long, default_value = "all")]
        status: String,
        /// whole notes (shape, element, replies) instead of summaries
        #[arg(long)]
        full: bool,
    },
    /// One note in full: capture file, element, scene source line, replies, whether the video changed since
    Show { project: PathBuf, id: String },
    /// Take the pending capture of a note (made with `add --defer-capture`) and attach it. No revision is recorded
    Capture {
        project: PathBuf,
        id: String,
        /// capture into DIR without touching the project (a host runs this step outside its write lock)
        #[arg(long, conflicts_with_all = ["attach", "fail"])]
        stage: Option<PathBuf>,
        /// attach what `--stage` captured into DIR (a short write)
        #[arg(long, conflicts_with = "fail")]
        attach: Option<PathBuf>,
        /// mark the capture failed with this reason
        #[arg(long, allow_hyphen_values = true)]
        fail: Option<String>,
        /// `--base-tree` makes the attach conflict (E_REVISION_CONFLICT) unless the working tree is still that token,
        /// so a host knows no other edit landed before it
        #[command(flatten)]
        base: BaseArgs,
        #[command(flatten)]
        r: RenderArgs,
    },
    /// Add the comments left on a review link (`/review/{share}` of a Hub render) as notes at the rendered revision. Idempotent
    PullReview {
        project: PathBuf,
        /// the Hub's base URL (the token comes from MOSIO_REMOTE_TOKEN or the credentials file, as for push and pull)
        #[arg(long, value_name = "URL")]
        hub: String,
        /// the render job id (`id` in the render job, or in the `review_url`'s job)
        #[arg(long, value_name = "ID")]
        render: String,
        #[command(flatten)]
        base: BaseArgs,
    },
    /// Answer a note
    Reply {
        project: PathBuf,
        id: String,
        #[arg(long, allow_hyphen_values = true)]
        text: String,
        #[command(flatten)]
        base: BaseArgs,
    },
    /// Open a closed note again
    Reopen {
        project: PathBuf,
        id: String,
        #[command(flatten)]
        base: BaseArgs,
    },
    /// Delete a note a person wrote (and its capture); refused when an agent has answered it. Prints the removed note
    Delete {
        project: PathBuf,
        id: String,
        #[command(flatten)]
        base: BaseArgs,
    },
    /// Put a deleted note back from its JSON (the `note` that `delete` printed): the undo of delete
    Restore {
        project: PathBuf,
        /// the whole note as JSON
        #[arg(long, allow_hyphen_values = true)]
        note: String,
        #[command(flatten)]
        base: BaseArgs,
    },
    /// Close a note; --revision names the revision with the fix (required)
    Resolve {
        project: PathBuf,
        id: String,
        /// HEAD, a revision id or a unique prefix of one
        #[arg(long)]
        revision: String,
        /// resolved | wont-fix
        #[arg(long, default_value = "resolved")]
        status: String,
        /// an optional closing reply
        #[arg(long, allow_hyphen_values = true)]
        text: Option<String>,
        #[command(flatten)]
        base: BaseArgs,
    },
}

pub(super) const STAGED_PNG: &str = "capture.png";
pub(super) const STAGED_META: &str = "staged.json";

pub(super) fn write_staged(dir: &Path, s: &Staged) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    // atomic and without following a link, like the reader: a planted link must not redirect the write, and a crash
    // between the two files leaves the previous pair (metadata last, so a new capture never pairs with old sizes)
    let root = Root::open(dir)?;
    root.write_atomic(Path::new(STAGED_PNG), &s.png, false)?;
    let meta = json!({ "width": s.width, "height": s.height, "element": s.element });
    root.write_atomic(Path::new(STAGED_META), &serde_json::to_vec(&meta)?, false)?;
    Ok(())
}

/// What `--stage` left in `dir`, or why it cannot be attached (the note is then marked failed).
pub(super) fn read_staged(dir: &Path) -> std::result::Result<Staged, String> {
    let read = || -> Result<Staged> {
        let root = Root::open(dir)?;
        let png = root.read(Path::new(STAGED_PNG), MAX_CAPTURE_BYTES)?.context("E_NOTE_CAPTURE: no staged capture")?;
        ensure!(png.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]), "E_NOTE_CAPTURE: the staged capture is not a PNG");
        let meta: Value =
            serde_json::from_slice(&root.read(Path::new(STAGED_META), 1 << 20)?.context("E_NOTE_CAPTURE: no staged metadata")?)?;
        let dim = |k: &str| meta[k].as_u64().and_then(|v| u32::try_from(v).ok()).filter(|v| (1..=16384).contains(v));
        let (width, height) =
            (dim("width").context("E_NOTE_CAPTURE: bad staged width")?, dim("height").context("E_NOTE_CAPTURE: bad staged height")?);
        let element = match &meta["element"] {
            Value::Null => None,
            e => Some(serde_json::from_value::<Element>(e.clone())?),
        };
        Ok(Staged { png, width, height, element })
    };
    read().map_err(|e| format!("{e:#}"))
}

pub(super) fn nums(s: &str, n: usize, what: &str) -> Result<Vec<f64>> {
    let v: Vec<f64> = s
        .split(',')
        .map(|x| x.trim().parse::<f64>())
        .collect::<Result<_, _>>()
        .map_err(|_| anyhow::anyhow!("E_NOTE_SHAPE: {what} takes {n} numbers separated by commas"))?;
    ensure!(v.len() == n, "E_NOTE_SHAPE: {what} takes {n} numbers separated by commas");
    Ok(v)
}

pub(super) fn shape_of(a: &AddArgs) -> Result<Option<Shape>> {
    let s = if let Some(j) = &a.shape {
        serde_json::from_str::<Shape>(j).map_err(|e| anyhow::anyhow!("E_NOTE_SHAPE: --shape is not a point, box, arrow or stroke: {e}"))?
    } else if let Some(p) = &a.point {
        let v = nums(p, 2, "--point")?;
        Shape::Point { at: Pt { x: v[0], y: v[1] } }
    } else if let Some(b) = &a.rect {
        let v = nums(b, 4, "--box")?;
        Shape::Box { rect: Rect { x: v[0], y: v[1], width: v[2], height: v[3] } }
    } else if let Some(r) = &a.arrow {
        let v = nums(r, 4, "--arrow")?;
        Shape::Arrow { from: Pt { x: v[0], y: v[1] }, to: Pt { x: v[2], y: v[3] } }
    } else {
        return Ok(None);
    };
    s.validate()?;
    Ok(Some(s))
}

pub(super) fn request(p: &Project, a: &AddArgs) -> Result<AddRequest> {
    let fps = p.fps;
    let frame = match (a.frame, a.time) {
        (Some(f), _) => f,
        (None, Some(t)) => seconds_to_frame(t, fps)?,
        (None, None) => bail!("E_NOTE_TIME: give --frame or --time"),
    };
    let end_frame = match (a.end_frame, a.end_time) {
        (Some(f), _) => Some(f),
        (None, Some(t)) => Some(seconds_to_frame(t, fps)?),
        (None, None) => None,
    };
    let supplied = if a.element.is_some() || a.capture_file.is_some() {
        let element = match (&a.element, &a.element_rect) {
            (Some(id), Some(r)) => {
                let v = nums(r, 4, "--element-rect")?;
                anyhow::ensure!(
                    v.iter().all(|n| n.is_finite()) && v[2] >= 0.0 && v[3] >= 0.0,
                    "E_NOTE_SHAPE: --element-rect is X,Y,W,H in pixels"
                );
                Some((id.clone(), crate::inspect::Rect { x: v[0], y: v[1], width: v[2], height: v[3] }))
            }
            _ => None,
        };
        let png = match &a.capture_file {
            Some(f) => {
                let len = std::fs::metadata(f).map_err(|e| anyhow::anyhow!("E_NOTE_CAPTURE: --capture-file: {e}"))?.len();
                anyhow::ensure!(
                    len <= super::ops::MAX_SUPPLIED_PNG as u64,
                    "E_NOTE_CAPTURE: the capture image is larger than {} bytes",
                    super::ops::MAX_SUPPLIED_PNG
                );
                Some(std::fs::read(f).map_err(|e| anyhow::anyhow!("E_NOTE_CAPTURE: --capture-file: {e}"))?)
            }
            None => None,
        };
        Some(super::ops::Supplied { element, png })
    } else {
        None
    };
    Ok(AddRequest {
        supplied,
        frame,
        end_frame,
        shape: shape_of(a)?,
        text: a.text.clone(),
        capture: !a.no_capture,
        defer_capture: a.defer_capture,
        label: a.label.clone(),
        kind: a.kind.clone(),
        drawings: match &a.drawings {
            Some(j) => Some(serde_json::from_str::<Value>(j).map_err(|e| anyhow::anyhow!("E_NOTE_DRAWING: --drawings is not JSON: {e}"))?),
            None => None,
        },
    })
}

/// True for a command that needs neither a browser nor the network: it only reads and writes the project. The Studio
/// host runs these in-process through [`run_local`], the same function `mosio notes` runs for them.
pub(crate) fn is_local(cmd: &NotesCmd) -> bool {
    match cmd {
        NotesCmd::Add(a) => a.no_capture || a.defer_capture || a.element.is_some() || a.capture_file.is_some(),
        NotesCmd::Capture { attach, fail, .. } => attach.is_some() || fail.is_some(),
        NotesCmd::PullReview { .. } => false,
        _ => true,
    }
}

/// A [`is_local`] command: no frame is shot, so nothing here starts a browser.
pub(crate) fn run_local(cmd: &NotesCmd) -> Result<Value> {
    Ok(match cmd {
        NotesCmd::Add(a) => {
            let p = Project::load_checked(&a.project)?;
            let req = request(&p, a)?;
            let no_shot =
                |_: &str, _: u32| -> Result<Shot> { bail!("E_INTERNAL: a note that needs a capture now was run without a browser") };
            add(&a.project, &a.base.base(), &a.base.meta()?, &req, &no_shot)?
        }
        NotesCmd::Capture { project, id, attach, fail, base, .. } => match (fail, attach) {
            (Some(reason), _) => capture_attach(project, &base.base(), id, Err(reason.clone()))?,
            (None, Some(dir)) => capture_attach(project, &base.base(), id, read_staged(dir))?,
            (None, None) => bail!("E_INTERNAL: a capture that needs a browser was run without one"),
        },
        NotesCmd::List { project, status, full } => {
            let s = if status == "all" { None } else { Some(Status::parse(status)?) };
            list(project, s, *full)?
        }
        NotesCmd::Show { project, id } => show(project, id)?,
        NotesCmd::Reply { project, id, text, base } => reply(project, &base.base(), &base.meta()?, id, text)?,
        NotesCmd::Reopen { project, id, base } => reopen(project, &base.base(), &base.meta()?, id)?,
        NotesCmd::Delete { project, id, base } => delete(project, &base.base(), &base.meta()?, id)?,
        NotesCmd::Restore { project, note, base } => {
            let v: Value = serde_json::from_str(note).map_err(|e| anyhow::anyhow!("E_NOTE_RESTORE: --note is not JSON: {e}"))?;
            restore(project, &base.base(), &base.meta()?, &v)?
        }
        NotesCmd::Resolve { project, id, revision, status, text, base } => {
            resolve(project, &base.base(), &base.meta()?, id, revision, Status::parse(status)?, text.as_deref())?
        }
        NotesCmd::PullReview { .. } => bail!("E_INTERNAL: pull-review reaches the network"),
    })
}

pub(crate) fn run(cmd: &NotesCmd, lock: Option<&Path>, opts: impl Fn(&RenderArgs, bool, bool) -> Result<Opts>) -> Result<Value> {
    if is_local(cmd) {
        return run_local(cmd);
    }
    Ok(match cmd {
        NotesCmd::Add(a) => {
            let p = Project::load_checked(&a.project)?;
            let req = request(&p, a)?;
            let o = opts(&a.r, true, false)?;
            let project = a.project.clone();
            let shoot = move |scene: &str, frame: u32| -> Result<Shot> {
                let lock = crate::lock_path(lock)?;
                let p = Project::load_checked(&project)?;
                let (fr, boxes) = crate::inspect::frame_boxes(&lock, &project, scene, frame, &o)?;
                Ok(Shot { rgba: fr.into_rgba(), width: p.width, height: p.height, boxes })
            };
            add(&a.project, &a.base.base(), &a.base.meta()?, &req, &shoot)?
        }
        NotesCmd::Capture { project, id, stage, base, r, .. } => {
            let o = opts(r, true, false)?;
            let shoot = |scene: &str, frame: u32| -> Result<Shot> {
                let lock = crate::lock_path(lock)?;
                let p = Project::load_checked(project)?;
                let (fr, boxes) = crate::inspect::frame_boxes(&lock, project, scene, frame, &o)?;
                Ok(Shot { rgba: fr.into_rgba(), width: p.width, height: p.height, boxes })
            };
            if let Some(dir) = stage {
                let s = capture_stage(project, id, &shoot)?;
                write_staged(dir, &s)?;
                json!({ "ok": true, "capture": "staged", "width": s.width, "height": s.height })
            } else {
                // both steps; a failed capture is recorded on the note, which survives
                let staged = capture_stage(project, id, &shoot).map_err(|e| format!("{e:#}"));
                if let Err(e) = &staged
                    && e.starts_with("E_NOTE_CAPTURE_STATE")
                {
                    bail!("{e}");
                }
                capture_attach(project, &base.base(), id, staged)?
            }
        }
        NotesCmd::PullReview { project, hub, render, base } => {
            let comments = crate::hub_review::fetch(hub, render)?;
            import_review(project, &base.base(), &base.meta()?, render, &comments)?
        }
        _ => bail!("E_INTERNAL: no dispatch for this notes command"),
    })
}
