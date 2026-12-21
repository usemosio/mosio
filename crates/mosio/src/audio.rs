//! Native audio pipeline (NM2): decode to 48 kHz stereo f32, sample-exact placement and trimming on the project
//! frame clock, gain / mute / solo, fades, equal-power crossfades, multi-track mixing, waveform peaks.
//!
//! There is one clock: the project frame clock. A clip placed at frame `f` starts at sample `f * 48000 / fps`
//! (exact for every integer fps that divides 48000 and floored otherwise; the same rule as the M2 mixer), and
//! its source offset is a rational number of seconds converted to samples once. Nothing accumulates floating
//! point time, so there is no drift however long the timeline is.

use crate::media::Rational;
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use std::path::Path;
use std::process::Command;

pub const RATE: u32 = 48000;

/// Sample index (48 kHz) at the start of project frame `f`.
pub fn frame_to_sample(f: u64, fps: u32) -> u64 {
    f * RATE as u64 / fps as u64
}

/// Speeds the audio path supports (and the project check enforces): 0 = freeze (silent), else 1/4..=8.
pub fn speed_supported(r: Rational) -> bool {
    r.num == 0 || (r.cmp_ge(Rational::new(1, 4)) && Rational::int(8).cmp_ge(r))
}

/// Interleaved-sample shift (stereo pairs × 2) for a stream that starts `offset_us` after media time zero, after a
/// time stretch by `tempo`: exact rational arithmetic, `round(offset · 48000 / 10⁶ / tempo)` samples.
pub fn stretched_shift(offset_us: i64, tempo: Rational) -> i64 {
    if tempo.num == 0 {
        return 0;
    }
    Rational::new(offset_us as i128 * RATE as i128, 1_000_000).div(tempo).round() * 2
}

/// Decode an audio stream to interleaved stereo f32 at 48 kHz, starting at media time zero of the file (the
/// first video frame when there is video; `offset_us` shifts by the stream's own start).
/// Channel mapping is explicit: mono is duplicated to both channels at unity gain; more than two channels use
/// FFmpeg's standard downmix matrix. `tempo` != 1 applies pitch-preserving time stretch (atempo).
/// `until` bounds the decode to the source seconds actually used (plus a margin), so memory follows the used range
/// and not the file length.
pub fn decode(
    path: &Path,
    stream: Option<u32>,
    channels: u32,
    offset_us: i64,
    tempo: Rational,
    until: Option<Rational>,
) -> Result<Vec<f32>> {
    let (mut cmd, span_s) = decode_cmd(path, stream, channels, tempo, until, offset_us)?;
    let out = crate::ffjob::run(&mut cmd, "ffmpeg audio decode", crate::ffjob::deadline(60, 1.0, span_s))?;
    if !out.status.success() {
        bail!(decode_error(path, &out.stderr));
    }
    let mut s: Vec<f32> = out.stdout.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    drop(out);
    // the stream starts `offset_us` after media time zero: pad with silence (or drop pre-roll when negative)
    let shift = stretched_shift(offset_us, tempo);
    if shift > 0 {
        let mut v = vec![0.0; shift as usize];
        v.extend(s);
        s = v;
    } else if shift < 0 {
        s.drain(..((-shift) as usize).min(s.len()));
    }
    Ok(s)
}

/// The typed error of a failed decode, from FFmpeg's stderr.
pub fn decode_error(path: &Path, stderr: &[u8]) -> String {
    let err = String::from_utf8_lossy(stderr);
    let code = if crate::ffjob::classify(&err) == "E_MEDIA_UNSUPPORTED" { "E_MEDIA_UNSUPPORTED" } else { "E_MEDIA_DECODE" };
    format!("{code}: audio of {} failed: {}", path.display(), err.trim().lines().last().unwrap_or("decoder error"))
}

/// The `aresample` engine: soxr (in the Linux and Windows builds the lock pins) or, for an FFmpeg built without
/// libsoxr (the macOS static builds), swresample at high quality. A 48 kHz source passes through either way; the
/// FFmpeg build is part of every cache key (`encode::ffmpeg_build_id`), so a key never mixes the two.
fn resampler() -> &'static str {
    static R: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let conf = crate::lifecycle::output(
            crate::childenv::command("ffmpeg").args(["-hide_banner", "-buildconf"]),
            "ffmpeg -buildconf",
            crate::lifecycle::global(),
        );
        // unknown (FFmpeg not runnable yet): keep soxr, the decode itself then reports the missing FFmpeg
        if conf.is_ok_and(|o| !String::from_utf8_lossy(&o.stdout).contains("--enable-libsoxr")) {
            "resampler=swr:filter_size=64:phase_shift=14:cutoff=0.97"
        } else {
            "resampler=soxr:precision=28"
        }
    })
}

/// The FFmpeg command of [`decode`] (interleaved stereo f32le at 48 kHz on stdout, before the `offset_us` shift)
/// and the media span in seconds it covers (for the deadline).
pub fn decode_cmd(
    path: &Path,
    stream: Option<u32>,
    channels: u32,
    tempo: Rational,
    until: Option<Rational>,
    offset_us: i64,
) -> Result<(Command, f64)> {
    ensure!(speed_supported(tempo) && tempo.num != 0, "E_SPEED: audio speed {tempo} outside 1/4..=8");
    let mut af = Vec::new();
    if channels == 1 {
        af.push("pan=stereo|c0=c0|c1=c0".to_string());
    }
    af.push(format!("aresample={RATE}:{}", resampler()));
    if tempo != Rational::int(1) {
        // atempo takes 0.5..100 per instance; chain for slower rates
        let mut rest = tempo;
        while Rational::new(1, 2).cmp_ge(rest) && rest != Rational::new(1, 2) {
            af.push("atempo=0.5".into());
            rest = rest.mul(Rational::int(2));
        }
        af.push(format!("atempo={:.9}", rest.f64()));
    }
    af.push("aformat=sample_fmts=flt:channel_layouts=stereo".into());
    let mut cmd = crate::childenv::command("ffmpeg");
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-threads", "1"]).args(crate::ffjob::untrusted_input(path)?);
    let span_s = match until {
        Some(u) => {
            // input -t counts from the start of the file: add the stream offset and a 1 s margin
            let t = u.add(Rational::int(1)).add(Rational::new(offset_us.max(0) as i128, 1_000_000)).f64();
            cmd.args(["-t", &format!("{t:.6}")]);
            t
        }
        None => 3600.0,
    };
    cmd.arg("-i")
        .arg(path)
        .args(["-map", &stream.map(|s| format!("0:{s}")).unwrap_or_else(|| "0:a:0".into()), "-vn", "-sn", "-dn"])
        .args(["-af", &af.join(","), "-f", "f32le", "pipe:1"]);
    Ok((cmd, span_s))
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Curve {
    Linear,
    EqualPower,
}

fn ramp(curve: Curve, x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    match curve {
        Curve::Linear => x,
        Curve::EqualPower => (x * std::f64::consts::FRAC_PI_2).sin(),
    }
}

/// One placed clip, already resolved to samples.
#[derive(Debug, Clone)]
pub struct Clip {
    pub id: String,
    pub track: String,
    /// decoded source (stereo interleaved, 48 kHz, already time-stretched if the clip has a speed)
    pub source: std::sync::Arc<Vec<f32>>,
    /// first output sample
    pub start: u64,
    /// number of output samples
    pub len: u64,
    /// first source sample (in the decoded, stretched source)
    pub source_in: u64,
    pub gain: f64,
    pub fade_in: u64,
    pub fade_out: u64,
    pub fade_in_curve: Curve,
    pub fade_out_curve: Curve,
    pub muted: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrackMix {
    pub id: String,
    pub gain_db: f64,
    pub mute: bool,
    pub solo: bool,
    /// go down while another track sounds (`crate::audio_duck`)
    #[serde(skip)]
    pub duck: Option<crate::project::Duck>,
}

pub fn db(g: f64) -> f64 {
    10f64.powf(g / 20.0)
}

/// Overlapping clips on the same track get an automatic equal-power crossfade over the overlap, unless a
/// longer explicit fade is set. Returns the crossfades applied (for the plan / UI).
pub fn auto_crossfades(clips: &mut [Clip]) -> Vec<(String, String, u64)> {
    let mut out = Vec::new();
    let mut order: Vec<usize> = (0..clips.len()).collect();
    order.sort_by_key(|&i| (clips[i].track.clone(), clips[i].start));
    for w in order.windows(2) {
        let (a, b) = (w[0], w[1]);
        if clips[a].track != clips[b].track {
            continue;
        }
        let a_end = clips[a].start + clips[a].len;
        if clips[b].start < a_end {
            let ov = (a_end - clips[b].start).min(clips[b].len);
            if clips[a].fade_out < ov {
                clips[a].fade_out = ov;
                clips[a].fade_out_curve = Curve::EqualPower;
            }
            if clips[b].fade_in < ov {
                clips[b].fade_in = ov;
                clips[b].fade_in_curve = Curve::EqualPower;
            }
            out.push((clips[a].id.clone(), clips[b].id.clone(), ov));
        }
    }
    out
}

/// Mix every clip into `total` stereo samples. Solo: when any track is soloed, only soloed tracks play.
/// A ducked track goes down while its key track sounds (`crate::audio_duck`); the key is that track's own audible mix.
pub fn mix(clips: &[Clip], tracks: &[TrackMix], total: u64) -> Vec<f32> {
    let any_solo = tracks.iter().any(|t| t.solo);
    let audible = |c: &Clip| {
        let tr = tracks.iter().find(|t| t.id == c.track);
        !c.muted && tr.is_none_or(|t| !t.mute && (!any_solo || t.solo))
    };
    let mut ducks: Vec<(&str, Vec<f32>)> = Vec::new();
    for t in tracks {
        let Some(d) = &t.duck else { continue };
        let mut key = vec![0f64; total as usize * 2];
        for c in clips.iter().filter(|c| c.track == d.under && audible(c)) {
            add_clip(&mut key, c, tracks, total, None);
        }
        ducks.push((t.id.as_str(), crate::audio_duck::gain_curve(&key, total, d)));
    }
    let mut acc = vec![0f64; total as usize * 2];
    for c in clips.iter().filter(|c| audible(c)) {
        let curve = ducks.iter().find(|(id, _)| *id == c.track).map(|(_, g)| g.as_slice());
        add_clip(&mut acc, c, tracks, total, curve);
    }
    acc.into_iter().map(|x| x as f32).collect()
}

fn add_clip(acc: &mut [f64], c: &Clip, tracks: &[TrackMix], total: u64, curve: Option<&[f32]>) {
    let tr = tracks.iter().find(|t| t.id == c.track);
    let g = c.gain * tr.map_or(1.0, |t| db(t.gain_db));
    for k in 0..c.len {
        let o = c.start + k;
        if o >= total {
            break;
        }
        let si = (c.source_in + k) as usize * 2;
        if si + 1 >= c.source.len() {
            break; // source ran out: silence (a clip never reads past its media)
        }
        let mut e = g;
        if k < c.fade_in {
            e *= ramp(c.fade_in_curve, (k as f64 + 0.5) / c.fade_in as f64);
        }
        let from_end = c.len - k;
        if from_end <= c.fade_out {
            e *= ramp(c.fade_out_curve, (from_end as f64 - 0.5) / c.fade_out as f64);
        }
        if let Some(g) = curve {
            e *= f64::from(g[o as usize]);
        }
        acc[o as usize * 2] += c.source[si] as f64 * e;
        acc[o as usize * 2 + 1] += c.source[si + 1] as f64 * e;
    }
}

/// f32 -> s16 with clipping; deterministic rounding (round half away from zero).
pub fn to_s16(mix: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(mix.len() * 2);
    for &x in mix {
        let v = (x.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

pub fn write_wav(pcm_s16: &[u8], out: &Path) -> Result<()> {
    let data = u32::try_from(pcm_s16.len())
        .ok()
        .filter(|d| d.checked_add(36).is_some())
        .ok_or_else(|| anyhow::anyhow!("E_AUDIO_TOO_LONG: {} bytes of PCM exceed the WAV size limit", pcm_s16.len()))?;
    let mut w = Vec::with_capacity(44 + pcm_s16.len());
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&RATE.to_le_bytes());
    w.extend_from_slice(&(RATE * 4).to_le_bytes());
    w.extend_from_slice(&4u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data.to_le_bytes());
    w.extend_from_slice(pcm_s16);
    if let Some(p) = out.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(out, w)?;
    Ok(())
}

/// Waveform peaks in the audiowaveform v2 JSON layout (min/max pairs per channel, 16-bit), which existing
/// waveform UIs read directly.
#[derive(Debug, Serialize)]
pub struct Peaks {
    pub version: u32,
    pub channels: u32,
    pub sample_rate: u32,
    pub samples_per_pixel: u32,
    pub bits: u32,
    pub length: usize,
    pub data: Vec<i16>,
    pub media: String,
    pub duration_us: i64,
}

pub fn peaks(interleaved: &[f32], samples_per_pixel: u32, media: &str) -> Peaks {
    let spp = samples_per_pixel.max(1) as usize;
    let frames = interleaved.len() / 2;
    let mut data = Vec::with_capacity(frames / spp * 4 + 4);
    let mut i = 0;
    while i < frames {
        let end = (i + spp).min(frames);
        for ch in 0..2 {
            let (mut lo, mut hi) = (0f32, 0f32);
            for k in i..end {
                let v = interleaved[k * 2 + ch];
                lo = lo.min(v);
                hi = hi.max(v);
            }
            data.push((lo.clamp(-1.0, 1.0) * 32767.0).round() as i16);
            data.push((hi.clamp(-1.0, 1.0) * 32767.0).round() as i16);
        }
        i = end;
    }
    Peaks {
        version: 2,
        channels: 2,
        sample_rate: RATE,
        samples_per_pixel: spp as u32,
        bits: 16,
        length: data.len() / 4,
        data,
        media: media.into(),
        duration_us: (frames as i64) * 1_000_000 / RATE as i64,
    }
}

/// Peaks of a file (whole stream).
pub fn file_peaks(path: &Path, samples_per_pixel: u32) -> Result<Peaks> {
    let (info, _) = crate::media::probe(path)?;
    let a = info.audio.as_ref().context("E_MEDIA_NO_AUDIO: no audio stream")?;
    let s = decode(path, Some(a.stream), a.channels, 0, Rational::int(1), info.duration_us.map(|d| Rational::new(d as i128, 1_000_000)))?;
    Ok(peaks(&s, samples_per_pixel, &info.blake3))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn clip(id: &str, track: &str, src: Vec<f32>, start: u64, len: u64) -> Clip {
        Clip {
            id: id.into(),
            track: track.into(),
            source: Arc::new(src),
            start,
            len,
            source_in: 0,
            gain: 1.0,
            fade_in: 0,
            fade_out: 0,
            fade_in_curve: Curve::Linear,
            fade_out_curve: Curve::Linear,
            muted: false,
        }
    }

    #[test]
    fn stretched_shift_is_exact_for_slow_and_fractional_speeds() {
        // 0.5 used to truncate the divisor to 0 (panic) and 3/2 to 1 (wrong shift)
        let q = |a, b| Rational::new(a, b);
        assert_eq!(stretched_shift(0, q(1, 2)), 0);
        assert_eq!(stretched_shift(21_333, q(1, 4)), 2 * 4096); // 1024 samples of priming at 1/4 speed: 4× longer
        assert_eq!(stretched_shift(21_333, q(1, 2)), 2 * 2048);
        assert_eq!(stretched_shift(21_333, q(3, 2)), 2 * 683);
        assert_eq!(stretched_shift(21_333, q(2, 1)), 2 * 512);
        assert_eq!(stretched_shift(-10_000, q(1, 2)), -2 * 960);
        assert!(speed_supported(q(1, 4)) && speed_supported(q(0, 1)) && speed_supported(q(8, 1)));
        assert!(!speed_supported(q(1, 5)) && !speed_supported(q(9, 1)));
    }

    #[test]
    fn frame_to_sample_is_exact_and_monotonic() {
        assert_eq!(frame_to_sample(30, 30), 48000);
        assert_eq!(frame_to_sample(1, 24), 2000);
        // 10 hours at 30 fps: exact, no drift
        assert_eq!(frame_to_sample(30 * 36000, 30), 48000 * 36000);
    }

    #[test]
    fn placement_and_trim_are_sample_exact() {
        let src: Vec<f32> = (0..100).flat_map(|i| [i as f32 / 100.0, -(i as f32) / 100.0]).collect();
        let mut c = clip("a", "t", src, 10, 20);
        c.source_in = 5;
        let m = mix(&[c], &[], 40);
        assert_eq!(m[9 * 2], 0.0);
        assert_eq!(m[10 * 2], 0.05);
        assert_eq!(m[29 * 2], 0.24);
        assert_eq!(m[30 * 2], 0.0);
    }

    #[test]
    fn mute_solo_gain() {
        let one = vec![0.5f32; 20];
        let a = clip("a", "music", one.clone(), 0, 10);
        let b = clip("b", "vo", one, 0, 10);
        let t = |id: &str, solo, mute| TrackMix { id: id.into(), gain_db: 0.0, mute, solo, duck: None };
        let m = mix(&[a.clone(), b.clone()], &[t("music", false, false), t("vo", false, false)], 10);
        assert_eq!(m[0], 1.0);
        let m = mix(&[a.clone(), b.clone()], &[t("music", false, false), t("vo", true, false)], 10);
        assert_eq!(m[0], 0.5, "solo vo only");
        let m = mix(
            &[a, b],
            &[t("music", false, true), TrackMix { id: "vo".into(), gain_db: -6.0206, mute: false, solo: false, duck: None }],
            10,
        );
        assert!((m[0] - 0.25).abs() < 1e-4, "{}", m[0]);
    }

    #[test]
    fn a_ducked_track_goes_down_only_while_its_key_sounds() {
        let r = RATE as u64;
        let bed = clip("bed", "music", vec![0.5f32; (r * 6) as usize], 0, r * 3);
        let vo = clip("vo1", "vo", vec![0.3f32; (r * 2) as usize], r, r);
        let d = crate::project::Duck { under: "vo".into(), db: -12.0, attack_ms: 100, release_ms: 200, threshold_db: -45.0 };
        let tracks = [
            TrackMix { id: "music".into(), gain_db: 0.0, mute: false, solo: false, duck: Some(d) },
            TrackMix { id: "vo".into(), gain_db: 0.0, mute: false, solo: false, duck: None },
        ];
        let m = mix(&[bed.clone(), vo.clone()], &tracks, r * 3);
        let at = |s: u64| m[s as usize * 2];
        assert_eq!(at(r / 2), 0.5, "bed at full level before the voice");
        let low = 0.5 * crate::audio::db(-12.0) as f32 + 0.3;
        assert!((at(r + r / 2) - low).abs() < 1e-5, "bed ducked under the voice: {}", at(r + r / 2));
        assert_eq!(at(r * 2 + r / 2), 0.5, "back up after the release");
        // a muted voice ducks nothing
        let mut muted = tracks;
        muted[1].mute = true;
        assert_eq!(mix(&[bed, vo], &muted, r * 3)[(r + r / 2) as usize * 2], 0.5);
    }

    #[test]
    fn equal_power_crossfade_keeps_power_constant() {
        let a = clip("a", "t", vec![1.0f32; 2000], 0, 600);
        let b = clip("b", "t", vec![1.0f32; 2000], 400, 600);
        let mut v = vec![a, b];
        let x = auto_crossfades(&mut v);
        assert_eq!(x, vec![("a".into(), "b".into(), 200)]);
        // with uncorrelated signals power is constant; with identical ones the sum of sin+cos peaks at sqrt(2)
        let ga = ramp(Curve::EqualPower, 0.5);
        assert!((ga * ga * 2.0 - 1.0).abs() < 1e-9);
        let m = mix(&v, &[], 1000);
        assert_eq!(m[0], 1.0);
        assert!(m[500 * 2] > 1.0 && m[500 * 2] < 1.4143);
        assert_eq!(m[999 * 2], 1.0);
    }

    #[test]
    fn fades_reach_silence_at_the_edges() {
        let mut c = clip("a", "t", vec![1.0f32; 200], 0, 100);
        c.fade_in = 10;
        c.fade_out = 10;
        let m = mix(&[c], &[], 100);
        assert!(m[0] < 0.06 && m[0] > 0.0);
        assert!(m[99 * 2] < 0.06);
        assert_eq!(m[50 * 2], 1.0);
    }

    #[test]
    fn peaks_min_max_per_bucket() {
        let s: Vec<f32> = vec![0.5, -0.5, -1.0, 1.0, 0.0, 0.0];
        let p = peaks(&s, 2, "m");
        assert_eq!(p.length, 2);
        assert_eq!(&p.data[..4], &[-32767, 16384, -16384, 32767]);
    }

    #[test]
    fn s16_rounding_and_clipping() {
        assert_eq!(to_s16(&[2.0, -2.0, 0.5]), [0xff, 0x7f, 0x01, 0x80, 0x00, 0x40]);
    }
}
