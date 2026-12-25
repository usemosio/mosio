//! Hybrid export (NM3–NM5): HTML scenes rendered by Chromium (with alpha), decoded footage, stills,
//! external-renderer frame sequences and native captions, composited natively and encoded with the existing
//! segment encoder. It extends the export planner instead of replacing it:
//!
//! - **Units.** The output timeline is cut into windows of one GOP (`gop_frames`). Each window is one closed-GOP
//!   segment and one cache unit. Its key is the hash of the exact per-frame layer stack that produces its pixels
//!   (scene-run key + scene frame for HTML, media content hash + source frame index + placement for footage,
//!   artifact cache key + frame for external renders, the cues that overlap the window for captions), so an edit
//!   invalidates exactly the windows whose pixels it changes.
//! - **HTML layers** reuse the canonical-history scene runs (one sequential run per scene, ADR determinism
//!   finding 1), captured with a transparent page background and stored as PNG blobs in the CAS.
//! - **Paths** per window: `reuse` (cache hit), `stream_copy` (the window is one untouched source clip whose
//!   packets can be copied, checked parameter by parameter), or `composite` (decode → composite → encode).
//! - **Audio** is mixed natively on the project frame clock every time (sample-exact, cheap), as in M2.
//! - **Cancellation:** SIGTERM/SIGINT stop every worker at the next frame; finished units stay cached (atomic
//!   writes), the partial output is removed, and a re-run resumes from the cache.

use crate::artifact::{self, Artifact};
use crate::audio::{self, Clip as AClip, Curve, TrackMix};
use crate::cache::{Cache, Entry, KEY_SCHEMA, hash_file};
use crate::captions::{self, CaptionRender, Cue};
use crate::cdp::Browser;
use crate::composite::{Alpha, Layer, Placement, parse_color, place};
use crate::encode::{self, OutputPreset, SegmentEncoder};
use crate::export::{self, Opts, h};
use crate::lifecycle::LockRecover;
use crate::media::{self, FrameCache, FrameIndex, MediaInfo, Rational, VideoSource};
use crate::project::{Clip, Project};
use crate::render::{Env, SceneCtx, ScenePage};
use crate::server::AssetServer;
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

mod exec;
mod fast;
mod mix;
mod planning;
mod run;
mod timeline;
mod workers;

use self::exec::*;
pub use self::mix::*;
pub use self::planning::*;
pub use self::run::*;
pub use self::timeline::*;
pub use self::workers::*;

pub const HVER: &str = "mosio-hybrid-1";

// ---------------------------------------------------------------- cancellation + progress

/// When this export's job token (`Opts::cancel`, or any ancestor such as the process root) is cancelled, report
/// `E_CANCELLED` rather than the secondary error it caused (a killed ffmpeg child surfaces first as `E_ENCODE` /
/// `E_MEDIA_DECODE`). Not the workers' own child token: `fail()` cancels that one for ordinary failures too.
fn prefer_cancel(e: anyhow::Error, job: &crate::lifecycle::CancelToken) -> anyhow::Error {
    if job.is_cancelled() && !format!("{e}").starts_with("E_CANCELLED") {
        return anyhow!("E_CANCELLED: render cancelled; finished units are cached, re-run to resume (cause: {e})");
    }
    e
}

/// Samples the process tree's RSS until dropped.
struct RssSampler {
    stop: Arc<AtomicBool>,
    peak: Arc<Mutex<f64>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl RssSampler {
    fn start() -> RssSampler {
        let stop = Arc::new(AtomicBool::new(false));
        let peak = Arc::new(Mutex::new(0f64));
        let (st, pk, me) = (stop.clone(), peak.clone(), std::process::id());
        let handle = std::thread::spawn(move || {
            while !st.load(Ordering::Relaxed) {
                let r = export::rss_tree_mb(me);
                let mut g = pk.lock_or_recover();
                *g = g.max(r);
                drop(g);
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        });
        RssSampler { stop, peak, handle: Some(handle) }
    }
    fn peak(&self) -> f64 {
        *self.peak.lock_or_recover()
    }
}

impl Drop for RssSampler {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

pub struct ProgressSink {
    enabled: bool,
    frames_total: u64,
    frames_done: AtomicU64,
    t0: Instant,
}

impl ProgressSink {
    fn emit(&self, stage: &str, unit: &str, extra: Value) {
        if !self.enabled {
            return;
        }
        let mut v = json!({ "event": "progress", "stage": stage, "unit": unit, "frames_done": self.frames_done.load(Ordering::Relaxed),
            "frames_total": self.frames_total, "elapsed_ms": self.t0.elapsed().as_millis() as u64 });
        if let (Value::Object(a), Value::Object(b)) = (&mut v, extra) {
            a.extend(b);
        }
        let mut e = std::io::stderr().lock();
        let _ = writeln!(e, "{v}");
    }
}

#[cfg(test)]
mod scene_flag_tests {
    use super::*;

    #[test]
    fn hybrid_scene_pages_get_the_profile_flags_of_a_plain_render() {
        let p: Project = serde_json::from_value(serde_json::json!({
            "mosio": 0, "name": "t", "width": 2, "height": 2, "fps": 30, "scenes": [], "renderer": { "webgl": "gpu" }
        }))
        .unwrap();
        let expected = crate::render::profile_flags(&p);
        assert!(expected.iter().any(|f| f == crate::render::GPU_WEBGL_ANGLE), "{expected:?}");
        let env = Env {
            fingerprint: String::new(),
            chrome: PathBuf::new(),
            chrome_version: String::new(),
            lib_dir: PathBuf::new(),
            ffmpeg_build_id: String::new(),
            extra_flags: expected.clone(),
            renders: HashMap::new(),
            render_keys: BTreeMap::new(),
            lock: PathBuf::new(),
            gpu_pick: None,
            raster: Default::default(),
        };
        assert_eq!(scene_browser_flags(&env), expected);
    }

    /// The built-in draft halves a hybrid project: the canvas and every output-pixel length, and the source scale of an
    /// unfitted clip. Captions, an odd half size and keyed unfitted clips keep 1x.
    #[test]
    fn the_draft_halves_the_canvas_and_what_is_given_in_output_pixels() {
        let project = |w: u32, extra: serde_json::Value| -> Project {
            let mut v = serde_json::json!({
                "mosio": 1, "name": "t", "width": w, "height": 1920, "fps": 30, "scenes": [],
                "tracks": [{ "id": "v", "kind": "video", "clips": [
                    { "id": "a", "src": "a.mp4", "start": 0, "frames": 30, "fit": "cover", "transform": { "x": 200.0, "y": -500.0, "scale": 1.5 },
                      "transform_keys": [{ "frame": 0, "x": -300.0 }, { "frame": 29, "y": 600.0, "scale": 2.0 }] },
                    { "id": "b", "src": "a.mp4", "start": 30, "frames": 30, "fit": "none" }
                ] }]
            });
            v.as_object_mut().unwrap().extend(extra.as_object().cloned().unwrap_or_default());
            serde_json::from_value(v).unwrap()
        };
        let h = planning::draft_half(&project(1080, serde_json::json!({}))).unwrap();
        assert_eq!((h.width, h.height), (540, 960));
        let (a, b) = (&h.tracks[0].clips[0], &h.tracks[0].clips[1]);
        let t = a.transform.as_ref().unwrap();
        assert_eq!((t.x, t.y, t.scale), (100.0, -250.0, 1.5), "a fitted clip keeps its scale");
        assert_eq!((a.transform_keys[0].x, a.transform_keys[1].y, a.transform_keys[1].scale), (Some(-150.0), Some(300.0), Some(2.0)));
        assert_eq!(b.transform.as_ref().unwrap().scale, 0.5, "an unfitted clip is drawn at half its source size");
        assert!(planning::draft_half(&project(1082, serde_json::json!({}))).is_none(), "541 is odd");
        // captions are laid out at full size and drawn smaller, so they do not hold the draft back
        let captions = serde_json::json!({ "captions": [{ "id": "cc", "src": "c.srt" }] });
        assert_eq!(planning::draft_half(&project(1080, captions)).map(|h| h.width), Some(540));
        // an unfitted clip's scale keys are relative to its source size: halved with the canvas
        let mut keyed = project(1080, serde_json::json!({}));
        keyed.tracks[0].clips[1].transform_keys = vec![
            crate::project::TransformKey { frame: 0, scale: Some(3.0), ..Default::default() },
            crate::project::TransformKey { frame: 9, x: Some(40.0), ..Default::default() },
        ];
        let k = &planning::draft_half(&keyed).unwrap().tracks[0].clips[1];
        assert_eq!((k.transform.as_ref().unwrap().scale, k.transform_keys[0].scale, k.transform_keys[1].scale), (0.5, Some(1.5), None));
        assert_eq!(k.transform_keys[1].x, Some(20.0));
    }
}

#[cfg(test)]
mod window_worker_tests {
    use super::*;

    const GB: u64 = 1 << 30;

    #[test]
    fn worker_estimate_scales_with_resolution_and_decoders() {
        let base = window_worker_bytes(1080, 1920, &[]);
        assert!(window_worker_bytes(2160, 3840, &[]) > 3 * base, "4× the pixels");
        let one = window_worker_bytes(1080, 1920, &[(1920, 1080)]);
        let three = window_worker_bytes(1080, 1920, &[(1920, 1080), (1920, 1080), (1080, 1920)]);
        assert!(one > base && three > one);
        // a 1080×1920 worker with footage + two B-roll decoders is around a gigabyte
        assert!((700 << 20..2 * GB).contains(&three), "{} MB", three >> 20);
    }

    #[test]
    fn memory_caps_the_cpu_rule() {
        let per = window_worker_bytes(1080, 1920, &[(1920, 1080), (1920, 1080), (1080, 1920)]);
        // the sandbox that OOM-killed 4 workers: 8 vCPU, about 7.3 GB available
        let (n, why) = choose_window_workers(None, 20, 8, Some(7_300 << 20), per);
        assert!((1..4).contains(&n), "{why}");
        assert!(why.contains("by_mem"), "{why}");
        // plenty of memory: the CPU rule decides (half the cores, at most 4)
        assert_eq!(choose_window_workers(None, 20, 8, Some(64 * GB), per).0, 4);
        assert_eq!(choose_window_workers(None, 20, 4, Some(64 * GB), per).0, 2);
        // almost no memory: still one worker
        assert_eq!(choose_window_workers(None, 20, 8, Some(GB / 2), per).0, 1);
        // unknown memory (no /proc): the CPU rule
        assert_eq!(choose_window_workers(None, 20, 8, None, per).0, 4);
        // an explicit --workers wins, but never more than the windows to render
        assert_eq!(choose_window_workers(Some(6), 20, 8, Some(GB), per).0, 6);
        assert_eq!(choose_window_workers(Some(6), 2, 8, Some(64 * GB), per).0, 2);
        assert_eq!(choose_window_workers(None, 0, 8, Some(64 * GB), per).0, 1);
    }
}
