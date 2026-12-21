//! `mosio media …` commands. Every command prints one JSON document (agent-first), errors carry a stable code.

use crate::media::Rational;
use crate::media_edit::Op;
use crate::project::{Crop, Project, Transform};
use crate::{RenderArgs, export, hybrid, render, revision};
use anyhow::{Context, Result, bail, ensure};
use clap::Subcommand;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// How `media upload` signs in, shown under `mosio media upload --help`.
pub(crate) const UPLOAD_AUTH_HELP: &str =
    "Without login (agents/CI): set MOSIO_API_KEY to a workspace API key (ms_...) from the API key page of the Mosio Cloud dashboard.";

#[derive(Subcommand)]
pub enum MediaCmd {
    /// Typed metadata: streams, rational time bases, frame count, VFR, GOP, rotation, colour, alpha, audio layout
    Probe {
        file: PathBuf,
        /// also print the frame index (display-order pts and keyframe flags)
        #[arg(long)]
        index: bool,
    },
    /// One source frame as PNG/JPEG (frame-accurate; the decoded pts is verified)
    Still {
        file: PathBuf,
        /// media time in seconds (exact decimal or a/b)
        #[arg(long, conflicts_with = "frame")]
        time: Option<String>,
        #[arg(long)]
        frame: Option<usize>,
        #[arg(long)]
        width: Option<u32>,
        #[arg(short, long)]
        out: PathBuf,
    },
    /// Evenly spaced thumbnails in one image (timeline filmstrip)
    Filmstrip {
        file: PathBuf,
        #[arg(long, default_value_t = 10)]
        count: usize,
        #[arg(long, default_value_t = 90)]
        height: u32,
        #[arg(short, long)]
        out: PathBuf,
    },
    /// Waveform peaks (audiowaveform v2 JSON: min/max per channel per bucket)
    Waveform {
        file: PathBuf,
        #[arg(long, default_value_t = 480)]
        samples_per_pixel: u32,
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Silent spans of the audio (and the speech between them), measured from decoded PCM (mosio.silences/1)
    Silences {
        file: PathBuf,
        /// frames quieter than this (RMS dBFS over 10 ms) are silent
        #[arg(long, default_value_t = crate::silences::DEFAULT_THRESHOLD_DB, allow_hyphen_values = true)]
        threshold_db: f64,
        /// shortest silence to report, in milliseconds
        #[arg(long, default_value_t = crate::silences::DEFAULT_MIN_MS)]
        min_ms: u32,
        /// room left around speech: each silence is shrunk by this on the sides that touch speech
        #[arg(long, default_value_t = crate::silences::DEFAULT_PAD_MS)]
        pad_ms: u32,
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Speech to text with a local model (mosio.transcript/1): segments, approximate word times, Indonesian filler flags.
    /// Needs a model installed with `mosio models pull`; nothing is downloaded here
    Transcribe(crate::transcript::TranscribeArgs),
    /// Cut plan for a talking head from its word timings (mosio.tighten/1): drops fillers, repeated words and long
    /// pauses, cuts between words on the frame grid, and retimes the kept words for captions
    Tighten {
        /// word timings: a mosio.transcript/1 file, a {"words": [...]} caption list, or a Deepgram response
        words: PathBuf,
        /// the project's frame rate (or --project)
        #[arg(long)]
        fps: Option<u32>,
        #[arg(long)]
        project: Option<PathBuf>,
        /// the clip file to name in every planned clip (`src`), e.g. assets/media/talk.mp4
        #[arg(long)]
        src: Option<String>,
        /// a pause longer than this (seconds) inside the speech is cut
        #[arg(long, default_value_t = 0.45)]
        max_pause: f64,
        /// room tone kept before the first and after the last word of each clip (seconds)
        #[arg(long, default_value_t = 0.08)]
        pad: f64,
        /// keep hesitation fillers ("uh", "um", "eee")
        #[arg(long)]
        keep_fillers: bool,
        /// keep words said twice in a row ("is is")
        #[arg(long)]
        keep_repeats: bool,
        /// also drop these words (indices in the input list: a false start, an aside)
        #[arg(long, value_delimiter = ',')]
        drop_index: Vec<usize>,
        /// use only the words between these source times (seconds)
        #[arg(long)]
        from: Option<f64>,
        #[arg(long)]
        to: Option<f64>,
        /// stop before the edit gets longer than this (seconds)
        #[arg(long)]
        max_s: Option<f64>,
        /// write the retimed words ({"words": [...]}) for a word-highlight caption track
        #[arg(long)]
        words_out: Option<PathBuf>,
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Music beats: tempo, beat times, downbeat guess and onset strengths (deterministic JSON, mosio.beats/1)
    Beats {
        file: PathBuf,
        /// quantise times to this project's frame rate (and the target of --write-markers)
        #[arg(long)]
        project: Option<PathBuf>,
        /// quantise times to this frame rate (without a project)
        #[arg(long, conflicts_with = "project")]
        fps: Option<u32>,
        #[arg(long, default_value_t = 4)]
        beats_per_bar: u32,
        /// write beat and downbeat markers to the project's extensions."mosio.markers" (records a revision)
        #[arg(long, requires = "project")]
        write_markers: bool,
        /// with --write-markers: fail with E_REVISION_CONFLICT unless the working-tree token equals this
        #[arg(long, requires = "write_markers")]
        base_tree: Option<String>,
        /// with --write-markers: fail with E_REVISION_CONFLICT unless .mosio/HEAD equals this ("none" = no revision yet)
        #[arg(long, requires = "write_markers")]
        base_rev: Option<String>,
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Low-resolution editing proxy (same frame timestamps as the source)
    Proxy {
        file: PathBuf,
        #[arg(long, default_value_t = 540)]
        height: u32,
        #[arg(short, long)]
        out: PathBuf,
    },
    /// Decode benchmark: first frame, sequential throughput, random seek p50/p95 (verified), CPU, memory
    Bench {
        file: PathBuf,
        #[arg(long, default_value_t = 40)]
        seeks: usize,
        #[arg(long, default_value_t = 7)]
        seed: u64,
        #[arg(long)]
        width: Option<u32>,
    },
    /// Strict integrity check: full decode with -xerror (concealed corruption becomes E_MEDIA_CORRUPT)
    Verify { file: PathBuf },
    /// Parse SRT/VTT captions into cues
    Captions { file: PathBuf },
    /// Copy a media file into a project's assets and declare it
    Import {
        project: PathBuf,
        file: PathBuf,
        #[arg(long = "as")]
        as_path: Option<String>,
        /// largest file to import, in GiB
        #[arg(long, default_value_t = crate::media_edit::DEFAULT_MAX_IMPORT_GIB)]
        max_gib: u64,
    },
    /// List clips with their resolved source ranges
    Clips { project: PathBuf },
    /// Declared assets (mosio.json `assets`, the authoritative set) with their kind and what uses them
    Assets { project: PathBuf },
    /// Structured clip edit (records a revision)
    Edit {
        project: PathBuf,
        /// Fail with E_REVISION_CONFLICT unless the working-tree token (`mosio status`) equals this
        #[arg(long, global = true)]
        base_tree: Option<String>,
        /// Fail with E_REVISION_CONFLICT unless .mosio/HEAD equals this ("none" = no revision yet)
        #[arg(long, global = true)]
        base_rev: Option<String>,
        #[command(subcommand)]
        op: EditCmd,
    },
    /// Follow a subject through a clip and plan `transform_keys` that keep it in frame (`--apply` writes them)
    Track {
        project: PathBuf,
        clip: String,
        /// the subject on the clip's first frame, source pixels: x,y,w,h (see `mosio media still`)
        #[arg(long = "box")]
        bx: String,
        /// where the subject's centre sits on the canvas, fractions of width,height
        #[arg(long, default_value = "0.5,0.42")]
        anchor: String,
        /// scale on top of the fit (default: the clip's transform scale)
        #[arg(long)]
        scale: Option<f64>,
        /// path smoothing, seconds
        #[arg(long, default_value_t = 0.4)]
        smooth: f64,
        /// a key every N clip frames
        #[arg(long, default_value_t = 6)]
        every: u32,
        /// write the keys to the clip (one revision)
        #[arg(long)]
        apply: bool,
    },
    /// One exact composited frame of a hybrid project (native preview). A scene with no cached run is rendered from
    /// frame 0 to its end first (cached for the next frame and the render), unless --direct or the scene's
    /// "seek": "direct" seeks straight to the one frame needed (not cached, "exact": false)
    Frame {
        project: PathBuf,
        #[arg(long)]
        frame: u64,
        /// seek straight to the scene frames this frame shows instead of rendering their scenes from frame 0
        #[arg(long)]
        direct: bool,
        #[arg(short, long)]
        out: PathBuf,
        #[command(flatten)]
        r: RenderArgs,
    },
    /// Mix the project's audio only (WAV) and report placement, crossfades and the PCM hash
    Mix {
        project: PathBuf,
        #[arg(short, long)]
        out: PathBuf,
    },
    /// Validate an external-renderer artifact (mosio.render-artifact/1)
    Artifact {
        manifest: PathBuf,
        /// skip re-hashing every file
        #[arg(long)]
        shallow: bool,
        /// fill in file hashes and content_key and write v2 artifact.json (renderer worker's final step), then validate
        #[arg(long, conflicts_with = "upgrade")]
        seal: bool,
        /// rewrite a v1 manifest (NM artifact.json or 3D manifest.json) as v2 artifact.json next to it
        #[arg(long)]
        upgrade: bool,
    },
    /// Cut a person (or, for stills, an object) out as a WebM with alpha or a PNG sequence (MODNet, offline; see docs/media/CUTOUT.md)
    Cutout(crate::cutout::CutoutArgs),
    /// Curated recorded sound effects (earshot MIT, Kenney CC0): list, fetch the pack, add one to a project (docs/media/SFX.md)
    Sfx {
        #[command(subcommand)]
        cmd: crate::sfx::SfxCmd,
    },
    /// Put a photo, footage or sound file into the signed-in workspace's Mosio Cloud media library and print the path a
    /// cloud composition loads it from (assets/media/<id>.<ext>; needs `mosio login` or MOSIO_API_KEY)
    #[command(after_help = UPLOAD_AUTH_HELP)]
    Upload(crate::media_upload::UploadArgs),
    /// Native media capabilities of this Core build (for the SDK / Studio)
    Capabilities,
}

#[derive(Subcommand)]
pub enum EditCmd {
    /// Move the clip's edges: --head N trims N frames from the start (negative extends), --tail from the end
    Trim {
        clip: String,
        #[arg(long, default_value_t = 0, allow_hyphen_values = true)]
        head: i64,
        #[arg(long, default_value_t = 0, allow_hyphen_values = true)]
        tail: i64,
    },
    /// Cut a clip in two at a global frame
    Split {
        clip: String,
        #[arg(long)]
        at: u32,
        #[arg(long)]
        new_id: Option<String>,
    },
    /// Move the source under the clip by seconds (decimal or a/b, may be negative)
    Slip {
        clip: String,
        #[arg(long, allow_hyphen_values = true)]
        by: String,
    },
    /// Move the clip to a new start frame
    Move {
        clip: String,
        #[arg(long)]
        to: u32,
    },
    /// Playback rate (exact rational, 0 = freeze); --keep-source-range changes the length instead
    Speed {
        clip: String,
        speed: String,
        #[arg(long)]
        keep_source_range: bool,
    },
    /// Hold the frame at a global frame for N frames (inserts a freeze clip)
    Freeze {
        clip: String,
        #[arg(long)]
        at: u32,
        #[arg(long)]
        frames: u32,
    },
    /// Remove source pixels from each edge
    Crop {
        clip: String,
        #[arg(long, default_value_t = 0)]
        left: u32,
        #[arg(long, default_value_t = 0)]
        top: u32,
        #[arg(long, default_value_t = 0)]
        right: u32,
        #[arg(long, default_value_t = 0)]
        bottom: u32,
    },
    /// contain | cover | fill | none
    Fit {
        clip: String,
        fit: String,
    },
    /// Position (offset from centre), scale and clockwise rotation
    Transform {
        clip: String,
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        x: f64,
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        y: f64,
        #[arg(long, default_value_t = 1.0)]
        scale: f64,
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        rotation: f64,
    },
    Opacity {
        clip: String,
        opacity: f64,
    },
    /// Clip gain in dB
    Gain {
        clip: String,
        #[arg(allow_hyphen_values = true)]
        db: f64,
    },
    /// Fades in frames (picture opacity on video tracks, gain on audio)
    Fade {
        clip: String,
        #[arg(long = "in")]
        fade_in: Option<u32>,
        #[arg(long = "out")]
        fade_out: Option<u32>,
    },
    Mute {
        clip: String,
    },
    Unmute {
        clip: String,
    },
    /// Entry transition over the clip's first frames: crossfade | wipe-left | none
    Transition {
        clip: String,
        kind: String,
        #[arg(long, default_value_t = 15)]
        frames: u32,
    },
    /// Track mix: gain, mute, solo
    Track {
        track: String,
        #[arg(long, allow_hyphen_values = true)]
        gain_db: Option<f64>,
        #[arg(long)]
        mute: Option<bool>,
        #[arg(long)]
        solo: Option<bool>,
    },
    /// Replace the text of one caption cue (timing kept)
    CaptionText {
        captions: String,
        index: usize,
        text: String,
    },
}

fn to_op(e: &EditCmd) -> Result<Option<Op>> {
    Ok(Some(match e {
        EditCmd::Trim { clip, head, tail } => Op::Trim { clip: clip.clone(), head: *head, tail: *tail },
        EditCmd::Split { clip, at, new_id } => Op::Split { clip: clip.clone(), at: *at, new_id: new_id.clone() },
        EditCmd::Slip { clip, by } => Op::Slip { clip: clip.clone(), by: Rational::parse(by)? },
        EditCmd::Move { clip, to } => Op::Move { clip: clip.clone(), to: *to },
        EditCmd::Speed { clip, speed, keep_source_range } => {
            Op::Speed { clip: clip.clone(), speed: Rational::parse(speed)?, keep_source_range: *keep_source_range }
        }
        EditCmd::Freeze { clip, at, frames } => Op::Freeze { clip: clip.clone(), at: *at, frames: *frames },
        EditCmd::Crop { clip, left, top, right, bottom } => {
            Op::Crop { clip: clip.clone(), crop: Crop { left: *left, top: *top, right: *right, bottom: *bottom } }
        }
        EditCmd::Fit { clip, fit } => Op::Fit { clip: clip.clone(), fit: fit.clone() },
        EditCmd::Transform { clip, x, y, scale, rotation } => {
            Op::Transform { clip: clip.clone(), t: Transform { x: *x, y: *y, scale: *scale, rotation: *rotation } }
        }
        EditCmd::Opacity { clip, opacity } => Op::Opacity { clip: clip.clone(), opacity: *opacity },
        EditCmd::Gain { clip, db } => Op::Gain { clip: clip.clone(), db: *db },
        EditCmd::Fade { clip, fade_in, fade_out } => Op::Fade { clip: clip.clone(), fade_in: *fade_in, fade_out: *fade_out },
        EditCmd::Mute { clip } => Op::Mute { clip: clip.clone(), mute: true },
        EditCmd::Unmute { clip } => Op::Mute { clip: clip.clone(), mute: false },
        EditCmd::Transition { clip, kind, frames } => {
            Op::Transition { clip: clip.clone(), kind: (kind != "none").then(|| kind.clone()), frames: *frames }
        }
        EditCmd::Track { track, gain_db, mute, solo } => Op::TrackMix { track: track.clone(), gain_db: *gain_db, mute: *mute, solo: *solo },
        EditCmd::CaptionText { .. } => return Ok(None),
    }))
}

pub fn capabilities() -> Value {
    json!({
        "schema": "mosio.media-capabilities/1",
        "probe": { "supported": true, "fields": ["streams", "rational time base", "frame index", "vfr", "gop", "rotation", "colour", "alpha", "audio layout"] },
        "still": { "supported": true, "exact": true },
        "filmstrip": { "supported": true },
        "waveform": { "supported": true, "format": "audiowaveform-v2" },
        "silences": { "supported": true, "schema": crate::silences::SCHEMA, "defaults": { "threshold_db": crate::silences::DEFAULT_THRESHOLD_DB, "min_ms": crate::silences::DEFAULT_MIN_MS, "pad_ms": crate::silences::DEFAULT_PAD_MS } },
        "transcribe": crate::transcript::capability(),
        "beats": { "supported": true, "schema": crate::beats::SCHEMA, "markers": crate::beats::MARKERS_KEY },
        "frame_range": { "supported": true, "via": "mosio media frame (one composited timeline frame) / still (one source frame)" },
        "proxy": { "supported": true, "codec": "h264 short-GOP + aac" },
        "render": { "supported": true, "progress": "jsonl on stderr (--progress jsonl)", "cancel": "SIGTERM/SIGINT; finished units stay cached, partial output removed" },
        "cache_status": { "supported": true, "via": "mosio plan (per-window status, path, reason)" },
        "edit_ops": ["trim", "split", "slip", "move", "speed", "freeze", "crop", "fit", "transform", "opacity", "gain", "fade", "mute", "transition", "track", "caption-text"],
        "composite": { "cpu": true, "gpu": false, "alpha": ["straight", "premultiplied", "ignore"], "color": "SDR BT.709/sRGB only (HDR refused: E_MEDIA_HDR_UNSUPPORTED)" },
        "captions": { "native": ["srt", "vtt", "ass"], "presets": { "word-highlight": ["json word list", "vtt inline timestamps", "srt/vtt (spread by length)"] }, "renderer": "libass via FFmpeg ass filter (SRT/VTT converted to a Mosio-generated ASS script; no demuxer reads caption files)", "rich_captions": "HTML scenes (Chromium)" },
        "external_artifacts": { "schema": crate::artifact::SCHEMA, "reads": [crate::artifact::SCHEMA, "mosio.render-artifact/1 (NM and 3D layouts, W_ARTIFACT_V1)"], "outputs": ["image_sequence (PNG rgba8 / rgb8 opaque)"], "refused": ["proxy quality", "partial/failed/cancelled", "media outputs", "scene_linear / rgba16 / rgba_f16"] },
        "stream_copy": { "supported": true, "codecs": ["h264"], "rule": "window = one untouched clip, same codec configuration as the Mosio encoder, keyframe-aligned, CFR at project fps" },
        "cutout": { "supported": true, "schema": crate::cutout::SCHEMA, "models": ["portrait (MODNet, video and stills)", "subject (BiRefNet_lite, stills only, optional download)"],
            "outputs": ["webm vp9 yuva420p bt709", "png sequence", "png (images)"], "progress": "jsonl on stderr (--progress jsonl)", "cancel": "SIGTERM/SIGINT; partial output removed",
            "determinism": "byte-identical alpha for the same fingerprint with 1 thread (docs/media/CUTOUT.md)" },
        "project_fps": "integer (format v0); sources may be any rational or variable rate",
    })
}

fn commit(project: &Path, msg: &str) -> Result<Value> {
    let (rev, created) = revision::Store::open(project)?.commit(msg)?;
    Ok(json!({ "id": rev.id, "created": created }))
}

pub fn run(cmd: &MediaCmd, lock: Option<&Path>, opts: impl Fn(&RenderArgs, bool, bool) -> Result<export::Opts>) -> Result<Value> {
    Ok(match cmd {
        MediaCmd::Probe { file, index } => {
            let (info, ix) = crate::media::probe(file)?;
            let mut v = json!({ "ok": true, "media": info });
            if *index && let Some(ix) = ix {
                v["index"] = serde_json::to_value(&ix)?;
            }
            v
        }
        MediaCmd::Still { file, time, frame, width, out } => {
            let at = time.as_deref().map(Rational::parse).transpose()?;
            crate::media::still(file, at, *frame, *width, out)?
        }
        MediaCmd::Filmstrip { file, count, height, out } => {
            let mut v = serde_json::to_value(crate::media::filmstrip(file, *count, *height, out)?)?;
            v["ok"] = json!(true);
            v
        }
        MediaCmd::Waveform { file, samples_per_pixel, out } => {
            let p = crate::audio::file_peaks(file, *samples_per_pixel)?;
            match out {
                Some(o) => {
                    std::fs::write(o, serde_json::to_vec(&p)?)?;
                    json!({ "ok": true, "out": o, "length": p.length, "samples_per_pixel": p.samples_per_pixel, "duration_us": p.duration_us })
                }
                None => {
                    let mut v = serde_json::to_value(&p)?;
                    v["ok"] = json!(true);
                    v
                }
            }
        }
        MediaCmd::Silences { file, threshold_db, min_ms, pad_ms, out } => {
            let v = crate::silences::file_silences(
                file,
                &crate::silences::Params { threshold_db: *threshold_db, min_ms: *min_ms, pad_ms: *pad_ms },
            )?;
            if let Some(o) = out {
                std::fs::write(o, serde_json::to_vec(&v)?)?;
            }
            v
        }
        MediaCmd::Transcribe(a) => crate::transcript::run(a, crate::lock_path(lock).ok().as_deref())?,
        MediaCmd::Tighten {
            words,
            fps,
            project,
            src,
            max_pause,
            pad,
            keep_fillers,
            keep_repeats,
            drop_index,
            from,
            to,
            max_s,
            words_out,
            out,
        } => {
            let fps = match (project, fps) {
                (Some(dir), _) => Project::load_checked(dir)?.fps_int(),
                (None, Some(f)) => *f,
                (None, None) => bail!("E_TIGHTEN_ARGS: give --fps or --project"),
            };
            let o = crate::tighten::Opts {
                fps,
                max_pause: *max_pause,
                pad: *pad,
                drop_fillers: !keep_fillers,
                drop_repeats: !keep_repeats,
                drop_index: drop_index.clone(),
                from: *from,
                to: *to,
                max_s: *max_s,
                src: src.clone(),
                ..Default::default()
            };
            let v = crate::tighten::run(words, &o, words_out.as_deref())?;
            if let Some(o) = out {
                std::fs::write(o, serde_json::to_vec(&v)?)?;
            }
            v
        }
        MediaCmd::Beats { file, project, fps, beats_per_bar, write_markers, base_tree, base_rev, out } => {
            let fps = match project {
                Some(dir) => Some(Project::load_checked(dir)?.fps_int()),
                None => {
                    ensure!(fps.is_none_or(|f| (1..=120).contains(&f)), "E_ARGS: --fps must be 1..=120");
                    *fps
                }
            };
            let mut v = crate::beats::file_beats(file, fps, *beats_per_bar)?;
            if let Some(o) = out {
                std::fs::write(o, serde_json::to_vec(&v)?)?;
            }
            if *write_markers && let Some(dir) = project {
                let _lock = crate::media_edit::lock(dir)?;
                crate::media_edit::check_base(dir, base_tree.as_deref(), base_rev.as_deref())?;
                let (n, past) = crate::beats::write_markers(dir, &v)?;
                let warnings: Vec<Value> = if past > 0 {
                    vec![
                        json!({ "code": "W_MARKERS_PAST_END", "message": format!("{past} beats after the end of the project were not written") }),
                    ]
                } else {
                    Vec::new()
                };
                v["markers"] = json!({ "written": n, "key": crate::beats::MARKERS_KEY, "warnings": warnings,
                    "revision": commit(dir, "media beats: markers")?, "tree": crate::media_edit::tree_token(dir)? });
            }
            if out.is_some() {
                json!({ "ok": true, "out": out, "tempo": v["tempo"], "beats": v["beats"].as_array().map_or(0, Vec::len),
                    "onsets": v["onsets"].as_array().map_or(0, Vec::len), "markers": v.get("markers") })
            } else {
                v["ok"] = json!(true);
                v
            }
        }
        MediaCmd::Proxy { file, height, out } => crate::media::proxy(file, *height, out)?,
        MediaCmd::Bench { file, seeks, seed, width } => crate::media::bench(file, *seeks, *seed, *width)?,
        MediaCmd::Verify { file } => crate::media::verify(file)?,
        MediaCmd::Captions { file } => {
            let cues = crate::captions::parse(&std::fs::read_to_string(file).context("E_ASSET_MISSING")?)?;
            json!({ "ok": true, "cues": cues })
        }
        MediaCmd::Import { project, file, as_path, max_gib } => {
            crate::media_edit::import(project, file, as_path.as_deref(), max_gib.saturating_mul(1 << 30))?
        }
        MediaCmd::Assets { project } => {
            let p = Project::load_checked(project)?;
            crate::media_edit::assets(&p)
        }
        MediaCmd::Clips { project } => {
            let p = Project::load_checked(project)?;
            let tl = hybrid::resolve(&p, project)?;
            json!({ "ok": true, "total_frames": tl.total, "scene_program_frames": tl.program, "scenes": crate::scene_edit::layout(&p),
                "tracks": p.tracks.iter().map(|t| json!({ "id": t.id, "kind": t.kind, "z": t.z, "gain_db": t.gain_db, "mute": t.mute, "solo": t.solo })).collect::<Vec<_>>(),
                "clips": tl.clips.iter().map(|c| json!({ "id": c.clip.id, "label": c.clip.label, "track": c.track_id, "src": c.clip.src, "start": c.clip.start, "frames": c.clip.frames,
                    "source_in": c.source_in, "speed": c.speed, "source_size": [c.src_size.0, c.src_size.1],
                    "first_source_frame": c.source_frame(0, p.fps_int()), "last_source_frame": c.source_frame(c.clip.frames - 1, p.fps_int()),
                    "source_out_s": c.source_time_of(c.clip.frames, p.fps_int()).f64() })).collect::<Vec<_>>(),
                "warnings": crate::media_edit::source_warnings(&p, project) })
        }
        MediaCmd::Edit { project, base_tree, base_rev, op } => {
            // one locked transaction: preconditions, read, apply, validate, atomic write, revision commit
            let _lock = crate::media_edit::lock(project)?;
            crate::media_edit::check_base(project, base_tree.as_deref(), base_rev.as_deref())?;
            let mut v = match (to_op(op)?, op) {
                (Some(o), _) => crate::media_edit::edit(project, &o)?,
                (None, EditCmd::CaptionText { captions, index, text }) => crate::media_edit::caption_text(project, captions, *index, text)?,
                _ => unreachable!(),
            };
            let msg =
                format!("media edit: {}", v["edited"]["op"].as_str().or(v["captions"].as_str().map(|_| "caption-text")).unwrap_or("edit"));
            v["revision"] = commit(project, &msg)?;
            v["tree"] = json!(crate::media_edit::tree_token(project)?);
            v
        }
        MediaCmd::Track { project, clip, bx, anchor, scale, smooth, every, apply } => {
            let nums = |s: &str, n: usize, what: &str| -> Result<Vec<f64>> {
                let v: Vec<f64> = s
                    .split(',')
                    .map(|x| x.trim().parse::<f64>())
                    .collect::<Result<_, _>>()
                    .map_err(|_| anyhow::anyhow!("E_TRACK_ARGS: {what} is {n} numbers separated by commas"))?;
                ensure!(v.len() == n && v.iter().all(|x| x.is_finite()), "E_TRACK_ARGS: {what} is {n} numbers separated by commas");
                Ok(v)
            };
            let b = nums(bx, 4, "--box")?;
            let a = nums(anchor, 2, "--anchor")?;
            ensure!(a.iter().all(|v| (0.0..=1.0).contains(v)), "E_TRACK_ARGS: --anchor fractions are 0..1");
            ensure!(scale.is_none_or(|s| s.is_finite() && s > 0.0 && s <= 20.0), "E_TRACK_ARGS: --scale is in (0, 20]");
            let o =
                crate::track::Opts { bx: [b[0], b[1], b[2], b[3]], anchor: (a[0], a[1]), scale: *scale, smooth_s: *smooth, every: *every };
            let mut v = crate::track::plan(project, clip, &o)?;
            if *apply {
                let keys: Vec<crate::project::TransformKey> = serde_json::from_value(v["keys"].clone())?;
                let _lock = crate::media_edit::lock(project)?;
                let e = crate::media_edit::edit(project, &Op::TransformKeys { clip: clip.clone(), keys })?;
                v["edited"] = e["edited"].clone();
                v["revision"] = commit(project, "media track: transform-keys")?;
            }
            v
        }
        MediaCmd::Frame { project, frame, direct, out, r } => {
            let p = Project::load_checked(project)?;
            ensure!(p.is_hybrid(), "E_NOT_HYBRID: project has no media tracks or captions (use mosio preview)");
            let env = render::Env::from_lock(&crate::lock_path(lock)?)?;
            let mut o = opts(r, false, false)?;
            o.direct_seek = *direct;
            hybrid::compose_one(&p, project, &env, *frame, out, &o)?
        }
        MediaCmd::Mix { project, out } => {
            let p = Project::load_checked(project)?;
            let tl = hybrid::resolve(&p, project)?;
            match hybrid::mix_timeline(&p, project, &tl)? {
                Some((m, info)) => {
                    let pcm = crate::audio::to_s16(&m);
                    crate::audio::write_wav(&pcm, out)?;
                    json!({ "ok": true, "out": out, "pcm_blake3": blake3::hash(&pcm).to_hex().to_string(), "mix": info })
                }
                None => json!({ "ok": true, "out": null, "note": "no audio in this project" }),
            }
        }
        MediaCmd::Artifact { manifest, shallow, seal, upgrade } => {
            if *upgrade {
                serde_json::to_value(crate::artifact::upgrade(manifest)?)?
            } else if *seal {
                serde_json::to_value(crate::artifact::seal(manifest)?)?
            } else {
                serde_json::to_value(crate::artifact::validate(manifest, !*shallow)?.1)?
            }
        }
        MediaCmd::Cutout(a) => crate::cutout::run(a, &crate::lock_path(lock)?)?,
        MediaCmd::Sfx { cmd } => crate::sfx::run(cmd, &crate::lock_path(lock)?)?,
        MediaCmd::Upload(a) => crate::media_upload::run(a)?,
        MediaCmd::Capabilities => {
            let mut v = capabilities();
            v["ok"] = json!(true);
            v
        }
    })
}
