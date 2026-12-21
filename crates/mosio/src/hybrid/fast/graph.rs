//! Footage in FFmpeg: one decode process per run (consecutive frames of one clip), its filter graph generated here:
//! reframe (fit/crop/transform scale and offset, a punch-in is a per-frame scale) in YUV, raw yuv420p out.

use super::super::*;
use std::io::Read;
use std::process::{Child, Stdio};

fn unit() -> crate::project::Transform {
    // `Transform::default()` has scale 0: the identity is scale 1
    crate::project::Transform { x: 0.0, y: 0.0, scale: 1.0, rotation: 0.0 }
}

/// Source-to-output scale and where the canvas sits on the scaled picture, for one decoded frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tr {
    pub sx: f64,
    pub sy: f64,
    pub x0: f64,
    pub y0: f64,
}

/// Consecutive output frames of one clip: `first_src..first_src + n_src` are decoded, `map[i]` (an index into the decoded
/// frames) is what output frame `i` of the run shows.
#[derive(Clone, Debug)]
pub struct Run {
    pub clip: usize,
    pub first_src: usize,
    pub n_src: usize,
    pub map: Vec<usize>,
    pub tr: Vec<Tr>,
}

impl Run {
    pub fn is_static(&self) -> bool {
        self.tr.windows(2).all(|w| w[0] == w[1])
    }
}

/// The transform of the picture for clip-local frame `k`, or why it cannot be a scale and crop.
pub fn transform_at(c: &RClip, k: u32, cw: u32, ch: u32) -> Result<Tr, String> {
    let t = if c.keys.is_empty() { c.clip.transform.clone().unwrap_or_else(unit) } else { crate::keyframes::at(&c.keys, k) };
    if t.rotation.rem_euclid(360.0) != 0.0 {
        return Err("rotated footage".into());
    }
    let fit = c.clip.fit.as_deref().unwrap_or("contain");
    let p = place(cw, ch, c.src_size.0, c.src_size.1, c.clip.crop.as_ref(), fit, Some(&t));
    let (sx, sy) = (1.0 / p.m[0], 1.0 / p.m[4]);
    // canvas pixel x is scaled-picture pixel x + x0 (the crop rectangle's origin is not part of it)
    let (x0, y0) = ((p.m[2] - p.rect[0] as f64) * sx, (p.m[5] - p.rect[1] as f64) * sy);
    let (pw, ph) = ((p.rect[2] - p.rect[0]) as f64 * sx, (p.rect[3] - p.rect[1]) as f64 * sy);
    let eps = 0.75;
    if x0 < -eps || y0 < -eps || x0 + cw as f64 > pw + eps || y0 + ch as f64 > ph + eps {
        return Err("footage does not cover the canvas (bars)".into());
    }
    Ok(Tr { sx, sy, x0, y0 })
}

/// A piecewise-linear expression of `n` through `(frame, value)` samples, with at most `tol` error at the samples.
pub fn pw_expr(vals: &[f64], tol: f64) -> String {
    if vals.len() == 1 || vals.iter().all(|v| (v - vals[0]).abs() <= tol * 0.01) {
        return format!("{:.6}", vals[0]);
    }
    // greedy segments
    let mut segs: Vec<(usize, usize)> = Vec::new();
    let mut a = 0;
    while a < vals.len() - 1 {
        let mut b = a + 1;
        while b + 1 < vals.len() {
            let nb = b + 1;
            let slope = (vals[nb] - vals[a]) / (nb - a) as f64;
            if (a..=nb).all(|i| (vals[a] + slope * (i - a) as f64 - vals[i]).abs() <= tol) {
                b = nb;
            } else {
                break;
            }
        }
        segs.push((a, b));
        a = b;
    }
    let mut e = format!("{:.6}", vals[vals.len() - 1]);
    for &(a, b) in segs.iter().rev() {
        let slope = (vals[b] - vals[a]) / (b - a) as f64;
        e = format!("if(lt(n,{b}),{:.6}+(n-{a})*{:.8},{e})", vals[a], slope);
    }
    e
}

/// The `-vf` of a run: crop the source to the part of the picture the run ever shows (the reframe keeps a fraction of
/// a 16:9 frame, so scaling the whole frame would be most of the work), scale it, crop the canvas out.
pub fn filter_for(run: &Run, c: &RClip, cw: u32, ch: u32) -> String {
    let fit = c.clip.fit.as_deref().unwrap_or("contain");
    let t0 = c.clip.transform.clone().unwrap_or_else(unit);
    let p = place(cw, ch, c.src_size.0, c.src_size.1, c.clip.crop.as_ref(), fit, Some(&t0));
    let (rw, rh) = ((p.rect[2] - p.rect[0]) as f64, (p.rect[3] - p.rect[1]) as f64);
    // source range (in the crop rectangle's own pixels) every frame of the run needs, with a margin for the filter taps
    let (mut xs0, mut xs1, mut ys0, mut ys1) = (f64::MAX, 0f64, f64::MAX, 0f64);
    for t in &run.tr {
        xs0 = xs0.min(t.x0 / t.sx);
        xs1 = xs1.max((t.x0 + cw as f64) / t.sx);
        ys0 = ys0.min(t.y0 / t.sy);
        ys1 = ys1.max((t.y0 + ch as f64) / t.sy);
    }
    let lo = |v: f64| ((v.floor() as i64 - 2).max(0) & !1) as f64;
    let hi = |v: f64, max: f64| (((v.ceil() as i64 + 2 + 1) & !1) as f64).min(max);
    let (x0, y0) = (lo(xs0), lo(ys0));
    let (pw, ph) = (hi(xs1, rw) - x0, hi(ys1, rh) - y0);
    let mut f = vec![format!("crop={pw}:{ph}:{}:{}:exact=1", p.rect[0] as f64 + x0, p.rect[1] as f64 + y0)];
    let even = |v: &str| format!("2*round(({v})/2)");
    if run.is_static() {
        let t = run.tr[0];
        let (w, h) = ((pw * t.sx / 2.0).round() * 2.0, (ph * t.sy / 2.0).round() * 2.0);
        f.push(format!("scale={w}:{h}:flags=bilinear+accurate_rnd"));
        let (ox, oy) = ((t.x0 - x0 * t.sx) * w / (pw * t.sx), (t.y0 - y0 * t.sy) * h / (ph * t.sy));
        f.push(format!("crop={cw}:{ch}:{}:{}:exact=1", ox.round().max(0.0), oy.round().max(0.0)));
    } else {
        let sx = pw_expr(&run.tr.iter().map(|t| pw * t.sx).collect::<Vec<_>>(), 0.8);
        let sy = pw_expr(&run.tr.iter().map(|t| ph * t.sy).collect::<Vec<_>>(), 0.8);
        // the offset is a fraction of the rounded picture size, so the framing stays put while the picture grows
        let ox = pw_expr(&run.tr.iter().map(|t| (t.x0 - x0 * t.sx) / (pw * t.sx)).collect::<Vec<_>>(), 0.0001);
        let oy = pw_expr(&run.tr.iter().map(|t| (t.y0 - y0 * t.sy) / (ph * t.sy)).collect::<Vec<_>>(), 0.0001);
        f.push(format!("scale=w='{}':h='{}':eval=frame:flags=bilinear+accurate_rnd", even(&sx), even(&sy)));
        f.push(format!("crop={cw}:{ch}:x='clip(({ox})*iw,0,iw-ow)':y='clip(({oy})*ih,0,ih-oh)':exact=1"));
    }
    f.join(",")
}

/// A running decode of one run: raw yuv420p frames in order.
pub struct Decoder {
    child: Child,
    stdout: std::process::ChildStdout,
    pub frame_bytes: usize,
    left: usize,
    filter: String,
}

impl Decoder {
    pub fn start(sh: &Shared, run: &Run) -> Result<Decoder> {
        let c = &sh.plan.tl.clips[run.clip];
        let Source::Video { info, index } = &c.source else { bail!("E_INTERNAL: fast path run on a non-video clip") };
        let src = sh.dir.join(&c.clip.src);
        let seek = Rational::int(index.pts[run.first_src]).mul(index.time_base).sub(index.format_start).floor_us();
        let (w, h) = (sh.p.width, sh.p.height);
        let mut cmd = crate::childenv::command("ffmpeg");
        cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-threads", "2", "-filter_threads", "2"])
            .args(crate::ffjob::untrusted_input(&src)?)
            .args(["-ss", &format!("{}.{:06}", seek / 1_000_000, seek % 1_000_000), "-i"])
            .arg(&src)
            .args(["-map", &format!("0:{}", info.video.as_ref().unwrap().stream), "-vf", &filter_for(run, c, w, h)])
            .args([
                "-frames:v",
                &run.n_src.to_string(),
                "-fps_mode",
                "passthrough",
                "-an",
                "-sn",
                "-dn",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "yuv420p",
                "pipe:1",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        crate::lifecycle::harden(&mut cmd);
        let mut child = cmd.spawn().context("spawning ffmpeg (fast footage)")?;
        let stdout = child.stdout.take().context("decoder without output")?;
        Ok(Decoder { child, stdout, frame_bytes: super::blend::yuv_len(w, h), left: run.n_src, filter: filter_for(run, c, w, h) })
    }

    pub fn next(&mut self, buf: &mut Vec<u8>) -> Result<()> {
        ensure!(self.left > 0, "E_INTERNAL: decoder asked for more frames than planned");
        buf.resize(self.frame_bytes, 0);
        if let Err(e) = self.stdout.read_exact(buf) {
            let mut err = String::new();
            if let Some(mut se) = self.child.stderr.take() {
                let _ = se.read_to_string(&mut err);
            }
            bail!("E_MEDIA_DECODE: footage ended early in the fast path ({e}): {} [-vf {}]", err.trim(), self.filter);
        }
        self.left -= 1;
        Ok(())
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_values_are_one_number() {
        assert_eq!(pw_expr(&[3.0, 3.0, 3.0], 0.1), "3.000000");
    }

    #[test]
    fn a_ramp_is_one_segment_and_a_curve_is_a_few() {
        let ramp: Vec<f64> = (0..30).map(|i| 100.0 + i as f64 * 2.0).collect();
        assert_eq!(pw_expr(&ramp, 0.1).matches("if(").count(), 1);
        let curve: Vec<f64> = (0..30)
            .map(|i| {
                let u = i as f64 / 29.0;
                1000.0 + 150.0 * (u * u * u * (u * (u * 6.0 - 15.0) + 10.0))
            })
            .collect();
        let e = pw_expr(&curve, 0.8);
        let n = e.matches("if(").count();
        assert!((2..=16).contains(&n), "{n}: {e}");
    }
}
