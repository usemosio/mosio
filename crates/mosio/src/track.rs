//! `mosio media track P CLIP --box x,y,w,h`: follow a subject through a clip and write the `transform_keys` that
//! keep it in frame (landscape footage reframed to 9:16, a product that drifts, a speaker who walks).
//!
//! 1. The box is the subject on the clip's first frame, in source pixels (display orientation): look at
//!    `mosio media still FILE --time SOURCE_IN` and pick it.
//! 2. Frames are decoded once, grey, about 320 px wide. Each frame the box is found again by normalised
//!    cross-correlation inside a search window around the last position. The template adapts slowly (10 % per
//!    confident frame) so a turning head stays matched; when the match is weak (score < `LOST`) the last position
//!    is held and the frame is reported as lost.
//! 3. The path is smoothed with a Gaussian (`--smooth` seconds), so the frame glides instead of jittering.
//! 4. Keys: every `--every` frames (and the last), the transform that puts the box centre at `--anchor` on the
//!    canvas, clamped so the picture always covers the canvas. Linear between keys (the path is already smooth).
//!
//! Deterministic: integer-free but pure f64 on decoded pixels from Mosio's FFmpeg; no model, no network.

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::io::Read;
use std::path::Path;
use std::process::Stdio;

use crate::composite::place;
use crate::project::{Transform, TransformKey};

/// Width of the frames the tracker searches (source scaled down, aspect kept).
const TW: u32 = 320;
/// A match below this correlation is not trusted: the last position holds.
const LOST: f64 = 0.35;

#[derive(Debug, Clone)]
pub struct Opts {
    /// subject box on the clip's first frame, source pixels
    pub bx: [f64; 4],
    /// where the box centre should sit on the canvas, as fractions of its width and height
    pub anchor: (f64, f64),
    /// scale on top of the fit (1 keeps the clip's own transform scale)
    pub scale: Option<f64>,
    /// smoothing, seconds (Gaussian sigma)
    pub smooth_s: f64,
    /// a key every this many clip frames
    pub every: u32,
}

/// Grey frames, `w x h`, one per source frame from `t0` for `n` frames.
fn decode_grey(file: &Path, t0: f64, dur: f64, w: u32, h: u32) -> Result<Vec<Vec<u8>>> {
    let mut cmd = crate::childenv::command("ffmpeg");
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-ss", &format!("{t0:.6}"), "-t", &format!("{dur:.6}"), "-i"])
        .arg(file)
        .args(["-map", "0:v:0", "-vf", &format!("scale={w}:{h}:flags=area,format=gray"), "-f", "rawvideo", "-pix_fmt", "gray", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = crate::ffjob::prepare(&mut cmd).spawn().context("E_FFMPEG_MISSING")?;
    let mut out = child.stdout.take().unwrap();
    let mut frames = Vec::new();
    loop {
        let mut b = vec![0u8; (w * h) as usize];
        match out.read_exact(&mut b) {
            Ok(()) => frames.push(b),
            Err(_) => break,
        }
    }
    let st = child.wait_with_output()?;
    ensure!(st.status.success() && !frames.is_empty(), "E_TRACK_DECODE: {}", String::from_utf8_lossy(&st.stderr).trim());
    Ok(frames)
}

struct Tracker {
    w: usize,
    tw: usize,
    th: usize,
    tmpl: Vec<f64>,
}

impl Tracker {
    fn patch(&self, f: &[u8], x: usize, y: usize) -> Vec<f64> {
        let mut p = Vec::with_capacity(self.tw * self.th);
        for r in 0..self.th {
            p.extend(f[(y + r) * self.w + x..(y + r) * self.w + x + self.tw].iter().map(|&v| v as f64));
        }
        p
    }
    /// Normalised cross-correlation of the template with the frame at (x, y).
    fn ncc(&self, f: &[u8], x: usize, y: usize) -> f64 {
        let n = (self.tw * self.th) as f64;
        let (mut sa, mut sb, mut sab, mut saa, mut sbb) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for r in 0..self.th {
            let row = &f[(y + r) * self.w + x..(y + r) * self.w + x + self.tw];
            let t = &self.tmpl[r * self.tw..(r + 1) * self.tw];
            for (a, &b) in t.iter().zip(row) {
                let b = b as f64;
                sa += a;
                sb += b;
                sab += a * b;
                saa += a * a;
                sbb += b * b;
            }
        }
        let cov = sab - sa * sb / n;
        let va = saa - sa * sa / n;
        let vb = sbb - sb * sb / n;
        if va <= 1e-9 || vb <= 1e-9 { 0.0 } else { cov / (va * vb).sqrt() }
    }
}

/// Box top-left per frame (tracker pixels) and the match score of each frame.
fn follow(frames: &[Vec<u8>], w: usize, h: usize, b: [usize; 4]) -> (Vec<(f64, f64)>, Vec<f64>) {
    let [bx, by, bw, bh] = b;
    let mut t = Tracker { w, tw: bw, th: bh, tmpl: Vec::new() };
    t.tmpl = t.patch(&frames[0], bx, by);
    let (mut x, mut y) = (bx, by);
    let mut path = vec![(bx as f64, by as f64)];
    let mut scores = vec![1.0];
    let r = (bw.max(bh) / 2).max(8);
    for f in &frames[1..] {
        let (x0, x1) = (x.saturating_sub(r), (x + r).min(w - bw));
        let (y0, y1) = (y.saturating_sub(r), (y + r).min(h - bh));
        let mut best = (f64::MIN, x, y);
        for yy in y0..=y1 {
            for xx in x0..=x1 {
                let s = t.ncc(f, xx, yy);
                if s > best.0 {
                    best = (s, xx, yy);
                }
            }
        }
        if best.0 >= LOST {
            (x, y) = (best.1, best.2);
            let p = t.patch(f, x, y);
            for (a, b) in t.tmpl.iter_mut().zip(p) {
                *a = *a * 0.9 + b * 0.1;
            }
        }
        path.push((x as f64, y as f64));
        scores.push(best.0);
    }
    (path, scores)
}

/// Gaussian smoothing (sigma in samples), edges clamped.
fn smooth(v: &[f64], sigma: f64) -> Vec<f64> {
    if sigma < 0.5 {
        return v.to_vec();
    }
    let r = (sigma * 3.0).ceil() as i64;
    let wts: Vec<f64> = (-r..=r).map(|i| (-(i * i) as f64 / (2.0 * sigma * sigma)).exp()).collect();
    let n = v.len() as i64;
    (0..n)
        .map(|i| {
            let (mut s, mut ws) = (0.0, 0.0);
            for (j, w) in (-r..=r).zip(&wts) {
                let k = (i + j).clamp(0, n - 1) as usize;
                s += v[k] * w;
                ws += w;
            }
            s / ws
        })
        .collect()
}

/// The transform that puts source point (sx, sy) at `anchor` on a `cw x ch` canvas, clamped so the picture
/// (displayed `dw x dh`) still covers the canvas. `fs` is the fit scale x scale, `(ccx, ccy)` the crop centre.
#[expect(clippy::too_many_arguments, reason = "plain geometry inputs; a struct would only rename them")]
fn frame_on(sx: f64, sy: f64, ccx: f64, ccy: f64, fs: f64, cw: f64, ch: f64, dw: f64, dh: f64, anchor: (f64, f64)) -> (f64, f64) {
    let x = (anchor.0 - 0.5) * cw - (sx - ccx) * fs;
    let y = (anchor.1 - 0.5) * ch - (sy - ccy) * fs;
    let mx = ((dw - cw) / 2.0).max(0.0);
    let my = ((dh - ch) / 2.0).max(0.0);
    (x.clamp(-mx, mx), y.clamp(-my, my))
}

/// Track `clip` in project `dir` and plan its keys.
pub fn plan(dir: &Path, clip: &str, o: &Opts) -> Result<Value> {
    let p = crate::project::Project::load_checked(dir)?;
    let tl = crate::hybrid::resolve(&p, dir)?;
    let Some(c) = tl.clips.iter().find(|c| c.clip.id == clip) else {
        bail!("E_UNKNOWN_CLIP: no clip '{clip}' (mosio media clips P lists them)")
    };
    ensure!(c.track_kind == "video", "E_TRACK_ARGS: clip '{clip}' is not on a video track");
    let crate::hybrid::Source::Video { info, .. } = &c.source else { bail!("E_TRACK_ARGS: clip '{clip}' is not a video file") };
    let v = info.video.as_ref().context("E_MEDIA_NO_VIDEO")?;
    let (sw, sh) = c.src_size;
    let [bx, by, bw, bh] = o.bx;
    ensure!(
        bw >= 8.0 && bh >= 8.0 && bx >= 0.0 && by >= 0.0 && bx + bw <= sw as f64 && by + bh <= sh as f64,
        "E_TRACK_ARGS: box {bx},{by},{bw},{bh} must lie inside the {sw}x{sh} source and be at least 8 px"
    );
    ensure!(o.every >= 1 && o.smooth_s >= 0.0, "E_TRACK_ARGS: --every is at least 1, --smooth at least 0");
    let fps = tl.fps;
    let speed = c.speed.f64();
    ensure!(speed > 0.0, "E_TRACK_ARGS: a frozen clip (speed 0) has nothing to track");
    let t0 = c.source_in.f64();
    let dur = c.clip.frames as f64 * speed / fps as f64;
    // tracker frames: TW wide, even height
    let k = TW as f64 / sw as f64;
    let (tw, th) = (TW, ((sh as f64 * k / 2.0).round() as u32 * 2).max(2));
    let frames = decode_grey(&info.path, t0, dur + 1.0 / v.avg_frame_rate.f64().max(1.0), tw, th)?;
    let b = [
        (bx * k).round() as usize,
        (by * k).round() as usize,
        ((bw * k).round() as usize).clamp(4, tw as usize - 1),
        ((bh * k).round() as usize).clamp(4, th as usize - 1),
    ];
    let b = [b[0].min(tw as usize - b[2]), b[1].min(th as usize - b[3]), b[2], b[3]];
    let (path, scores) = follow(&frames, tw as usize, th as usize, b);
    let src_fps = v.avg_frame_rate.f64().max(1.0);
    let sigma = o.smooth_s * src_fps;
    // box centre in source pixels
    let cx = smooth(&path.iter().map(|p| (p.0 + b[2] as f64 / 2.0) / k).collect::<Vec<_>>(), sigma);
    let cy = smooth(&path.iter().map(|p| (p.1 + b[3] as f64 / 2.0) / k).collect::<Vec<_>>(), sigma);
    // geometry of the clip on the canvas
    let base = c.clip.transform.clone().unwrap_or(Transform { x: 0.0, y: 0.0, scale: 1.0, rotation: 0.0 });
    let scale = o.scale.unwrap_or(base.scale);
    let fit = c.clip.fit.as_deref().unwrap_or("contain");
    let unit = Transform { x: 0.0, y: 0.0, scale, rotation: 0.0 };
    let pl = place(c.canvas.0, c.canvas.1, sw, sh, c.clip.crop.as_ref(), fit, Some(&unit));
    let fs = pl.output_scale();
    let [x0, y0, x1, y1] = pl.rect;
    let (ccx, ccy) = ((x0 + x1) as f64 / 2.0, (y0 + y1) as f64 / 2.0);
    let (dw, dh) = ((x1 - x0) as f64 * fs, (y1 - y0) as f64 * fs);
    let (cw, ch) = (c.canvas.0 as f64, c.canvas.1 as f64);
    let mut keys = Vec::new();
    let last = c.clip.frames.saturating_sub(1);
    let mut kf = 0;
    loop {
        // the source frame this clip frame shows (same mid-interval rule as the renderer)
        let t = (kf as f64 + 0.5) * speed / fps as f64;
        let i = ((t * src_fps).floor() as usize).min(cx.len() - 1);
        let (x, y) = frame_on(cx[i], cy[i], ccx, ccy, fs, cw, ch, dw, dh, o.anchor);
        keys.push(TransformKey {
            frame: kf,
            x: Some((x * 10.0).round() / 10.0),
            y: Some((y * 10.0).round() / 10.0),
            scale: Some(scale),
            rotation: None,
            ease: Some("linear".into()),
        });
        if kf == last {
            break;
        }
        kf = (kf + o.every).min(last);
    }
    let lost = scores.iter().filter(|&&s| s < LOST).count();
    let min_score = scores.iter().cloned().fold(f64::INFINITY, f64::min);
    let mut warnings = Vec::new();
    if lost > 0 {
        warnings.push(format!(
            "W_TRACK_LOST: the subject was not found in {lost} of {} frames (held in place); check those frames, or track a larger or more distinct box",
            scores.len()
        ));
    }
    if dw <= cw + 0.5 && dh <= ch + 0.5 {
        warnings.push(
            "W_TRACK_NO_ROOM: the picture does not overflow the canvas at this scale, so it cannot move; use fit cover or --scale above 1"
                .into(),
        );
    }
    Ok(json!({
        "schema": "mosio.track/1",
        "clip": clip,
        "keys": keys,
        "summary": { "source_frames": scores.len(), "lost_frames": lost, "min_score": (min_score * 1000.0).round() / 1000.0,
            "keys": keys.len(), "scale": scale, "travel_px": [ (cx.iter().cloned().fold(f64::MIN, f64::max) - cx.iter().cloned().fold(f64::MAX, f64::min)).round(),
            (cy.iter().cloned().fold(f64::MIN, f64::max) - cy.iter().cloned().fold(f64::MAX, f64::min)).round() ] },
        "warnings": warnings,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bright square moving right across a noisy background is followed to within a pixel.
    #[test]
    fn follows_a_moving_square() {
        let (w, h) = (120usize, 80usize);
        let mut seed = 7u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 24) as u8 / 4
        };
        let frames: Vec<Vec<u8>> = (0..30)
            .map(|i| {
                let mut f: Vec<u8> = (0..w * h).map(|_| 60 + noise()).collect();
                let (x0, y0) = (10 + 2 * i, 30 + i / 3);
                for y in y0..y0 + 12 {
                    for x in x0..x0 + 12 {
                        // a pattern inside the square, so the match has texture
                        f[y * w + x] = if (x - x0) < 6 { 230 } else { 170 };
                    }
                }
                f
            })
            .collect();
        let (path, scores) = follow(&frames, w, h, [10, 30, 12, 12]);
        for (i, p) in path.iter().enumerate() {
            assert!((p.0 - (10 + 2 * i) as f64).abs() <= 1.0 && (p.1 - (30 + i / 3) as f64).abs() <= 1.0, "frame {i}: {p:?}");
        }
        assert!(scores.iter().all(|&s| s > 0.8), "{scores:?}");
    }

    #[test]
    fn smoothing_keeps_a_ramp_and_removes_jitter() {
        let ramp: Vec<f64> = (0..50).map(|i| i as f64).collect();
        let s = smooth(&ramp, 3.0);
        assert!((s[25] - 25.0).abs() < 1e-9);
        let jitter: Vec<f64> = (0..50).map(|i| if i % 2 == 0 { 10.0 } else { -10.0 }).collect();
        assert!(smooth(&jitter, 3.0)[25].abs() < 1.0);
    }

    #[test]
    fn framing_centres_the_subject_and_never_uncovers_the_canvas() {
        // 1920x1080 source, cover on 1080x1920: fit scale 1920/1080, displayed 3413x1920
        let fs = 1920.0 / 1080.0;
        let (dw, dh) = (1920.0 * fs, 1080.0 * fs);
        let (x, y) = frame_on(1200.0, 540.0, 960.0, 540.0, fs, 1080.0, 1920.0, dw, dh, (0.5, 0.5));
        assert!((x + 240.0 * fs).abs() < 1e-6 && y == 0.0);
        // a subject at the far left edge: clamped so the left edge of the picture stays on the canvas
        let (x, _) = frame_on(0.0, 540.0, 960.0, 540.0, fs, 1080.0, 1920.0, dw, dh, (0.5, 0.5));
        assert!((x - (dw - 1080.0) / 2.0).abs() < 1e-6);
    }
}
