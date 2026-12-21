//! `mosio media cutout`: a person (or, for stills, an object) cut out of a video or an image as a matte, written as a
//! WebM VP9 clip with alpha (or a PNG sequence), so the result is an ordinary media track.
//!
//! Pieces (see docs/media/CUTOUT.md):
//! - a model registry read from `toolchain.lock.json` (`cutout.models`): adding a model is a new row, not new code;
//! - the pinned ONNX Runtime CPU library and the models, installed under `$MOSIO_HOME/cutout` and verified by sha256;
//! - FFmpeg (separate process) decodes and encodes; inference runs in a re-exec'd helper (`mosio __infer`);
//! - every step after the network is integer code (`cutout_math.rs`), so the alpha is byte-identical for the same
//!   fingerprint (docs/media/CUTOUT.md says exactly what is and is not guaranteed).

use crate::cache::{Cache, Entry, KEY_SCHEMA};
use crate::cutout_math::{self as m, InputPolicy, OutKind};
use crate::ffjob::{StderrRing, Watchdog};
use crate::lifecycle;
use crate::media::{self, Decoder, Rational};
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

mod helper;
mod run;
#[cfg(test)]
mod tests;
mod toolchain;

use self::helper::*;
pub use self::run::*;
pub use self::toolchain::*;

pub const SCHEMA: &str = "mosio.cutout/1";
/// Bumped when any integer step changes its output; part of the fingerprint and so of every cache key.
const ALGORITHM: &str = "cutout-alg/2";
const DEFAULT_CLAMP: &str = "12,243";
/// Encoder settings (part of the cache key through `ENCODER`).
const ENCODER: &str = "libvpx-vp9 yuva420p crf24 good cpu4 threads1 row-mt0 auto-alt-ref0 bitexact bt709/tv";

#[derive(clap::Args, Debug, Clone)]
pub struct CutoutArgs {
    /// video or image to cut out (omit with --fetch)
    pub input: Option<PathBuf>,
    /// output: a .webm file (default <name>-cutout.webm), a directory with --png, a .png for an image input
    #[arg(short, long)]
    pub out: Option<PathBuf>,
    /// registry id or role: portrait (default, people, video and stills) or subject (objects, stills only)
    #[arg(long, default_value = "portrait")]
    pub model: String,
    /// soften the matte edge by this many pixels (box blur radius)
    #[arg(long, default_value_t = 1)]
    pub feather: u32,
    /// pull the matte in from the edge by this many pixels before feathering
    #[arg(long, default_value_t = 1)]
    pub erode: u32,
    /// levels clamp LO,HI: alpha at or below LO becomes 0, at or above HI becomes 255
    #[arg(long, default_value = DEFAULT_CLAMP)]
    pub clamp: String,
    /// opt-in temporal smoothing: mean of the mattes of the N frames either side (a window per frame, no carried state)
    #[arg(long, default_value_t = 0)]
    pub smooth: u32,
    /// static garbage matte: alpha outside this box becomes 0. x,y,w,h in pixels or percent (`10%,0,50%,100%`); repeat to
    /// keep a union of boxes. Applied before the clean-up; agents fill it from a still
    #[arg(long, value_name = "x,y,w,h")]
    pub keep: Vec<String>,
    /// static garbage matte: alpha inside this box becomes 0 (same units; repeatable; wins over --keep)
    #[arg(long, value_name = "x,y,w,h")]
    pub drop: Vec<String>,
    /// keep every foreground blob instead of only the main subject(s)
    #[arg(long)]
    pub keep_all: bool,
    /// keep the source colour at the matte edge (default: replaced by the nearby opaque colour, which removes dark halos)
    #[arg(long)]
    pub no_decontaminate: bool,
    /// frames where the subject covers less than PCT percent of the frame (default 3) become fully transparent
    #[arg(long, value_name = "PCT", num_args = 0..=1, default_missing_value = "3")]
    pub skip_empty: Option<u32>,
    /// write a PNG sequence (RGBA) into a directory instead of a WebM
    #[arg(long)]
    pub png: bool,
    /// inference threads. Byte-identical output is guaranteed only with 1
    #[arg(long, default_value_t = 1)]
    pub threads: u32,
    /// download and verify the runtime and the chosen model, then exit (no input needed)
    #[arg(long)]
    pub fetch: bool,
    /// never touch the network (also MOSIO_OFFLINE=1): a missing model is E_CUTOUT_MODEL_MISSING
    #[arg(long)]
    pub offline: bool,
    /// do not read or write the cutout cache
    #[arg(long)]
    pub no_cache: bool,
    /// `jsonl`: progress events on stderr ({"event":"progress","frames_done":N,"frames_total":M})
    #[arg(long)]
    pub progress: Option<String>,
}

/// The parameters that change the output (everything but model, threads and paths). Part of the cache key.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Params {
    pub feather: u32,
    pub erode: u32,
    pub clamp: [u8; 2],
    pub smooth: u32,
    /// garbage matte boxes as given (sorted, so their order does not change the cache key)
    pub keep: Vec<String>,
    pub drop: Vec<String>,
    pub keep_all: bool,
    pub decontaminate: bool,
    /// subject coverage below this many basis points makes the frame transparent (None = off)
    pub skip_empty_bp: Option<u32>,
}

impl Params {
    pub fn from_args(a: &CutoutArgs) -> Result<Params> {
        let clamp = parse_clamp(&a.clamp)?;
        ensure!(a.feather <= 32, "E_CUTOUT_PARAM: --feather must be 0..=32");
        ensure!(a.erode <= 16, "E_CUTOUT_PARAM: --erode must be 0..=16");
        ensure!(a.smooth <= 8, "E_CUTOUT_PARAM: --smooth must be 0..=8");
        ensure!((1..=64).contains(&a.threads), "E_CUTOUT_PARAM: --threads must be 1..=64");
        ensure!(a.skip_empty.is_none_or(|p| p <= 90), "E_CUTOUT_PARAM: --skip-empty must be 0..=90 (percent)");
        if let Some(p) = &a.progress {
            ensure!(p == "jsonl", "E_CUTOUT_PARAM: --progress must be jsonl");
        }
        // shape only here; the frame size is known once the input is probed
        for b in a.keep.iter().chain(&a.drop) {
            m::parse_box(b, 1_000_000, 1_000_000).map_err(|e| anyhow!("E_CUTOUT_PARAM: {e}"))?;
        }
        ensure!(a.keep.len() <= 8 && a.drop.len() <= 16, "E_CUTOUT_PARAM: at most 8 --keep and 16 --drop boxes");
        let norm = |v: &[String]| {
            let mut v: Vec<String> = v.iter().map(|s| s.split_whitespace().collect::<String>()).collect();
            v.sort();
            v
        };
        Ok(Params {
            keep: norm(&a.keep),
            drop: norm(&a.drop),
            feather: a.feather,
            erode: a.erode,
            clamp,
            smooth: a.smooth,
            keep_all: a.keep_all,
            decontaminate: !a.no_decontaminate,
            skip_empty_bp: a.skip_empty.map(|p| p * 100),
        })
    }
}

pub fn parse_clamp(s: &str) -> Result<[u8; 2]> {
    let bad = || anyhow!("E_CUTOUT_PARAM: --clamp must be LO,HI with 0 <= LO < HI <= 255, got {s:?}");
    let (lo, hi) = s.split_once(',').ok_or_else(bad)?;
    let (lo, hi): (u8, u8) = (lo.trim().parse().map_err(|_| bad())?, hi.trim().parse().map_err(|_| bad())?);
    ensure!(lo < hi, "{}", bad());
    Ok([lo, hi])
}
