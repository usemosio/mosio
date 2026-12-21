//! Native media ingestion (NM1): probing, a packet-level frame index, frame-accurate decoding and seeking,
//! a bounded frame cache, filmstrips, proxies and a decode benchmark.
//!
//! FFmpeg stays a separate process (docs/DEPENDENCIES.md). Every decoded frame carries its source timestamp,
//! reported by FFmpeg's `showinfo` filter and checked against the index, so a seek that lands on the wrong
//! frame is an error (`E_MEDIA_SEEK`), never a silently wrong picture.
//!
//! Time model: a media file's time zero is the presentation time of its first video frame (or of its first
//! audio sample when it has no video). Timestamps stay in the stream's rational time base; seconds are only
//! used to talk to FFmpeg's `-ss`, floored to microseconds and then verified.

use crate::cache::hash_file;
use crate::lifecycle::LockRecover;
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

// ---------------------------------------------------------------- rational time

/// An exact rational, always reduced with `den >= 1`.
///
/// Values from outside (project files, renderer manifests, CLI arguments) only enter through `parse`, `from_json`,
/// `try_new` or serde, which reject a zero or negative denominator and bound both parts to `|x| <= MAX_PART`
/// (`E_RATIONAL`). With those bounds every product the timeline computes fits the i128 intermediates and the i64
/// result, so `new` (used for derived values) cannot hit its zero-denominator assertion from user input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct Rational {
    pub num: i64,
    pub den: i64,
}

/// Largest width or height of a decoded video: a frame is `w * h * 4` bytes and is held in memory, so a file that
/// declares more (or a value that does not fit 32 bits and would wrap) is refused instead of allocating gigabytes.
pub const MAX_VIDEO_DIM: u64 = 16384;

fn checked_dims(w: u64, h: u64) -> Result<(u32, u32)> {
    ensure!(w > 0 && h > 0, "E_MEDIA_CORRUPT: video has no dimensions");
    ensure!(w <= MAX_VIDEO_DIM && h <= MAX_VIDEO_DIM, "E_MEDIA_UNSUPPORTED: video is {w}x{h}, larger than {MAX_VIDEO_DIM} on a side");
    Ok((w as u32, h as u32))
}

/// Bound on the numerator and denominator of any rational read from outside (2^31 - 1).
pub const MAX_PART: i64 = i32::MAX as i64;

impl<'de> Deserialize<'de> for Rational {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Raw {
            num: i64,
            den: i64,
        }
        let r = Raw::deserialize(d)?;
        Rational::try_new(r.num as i128, r.den as i128).map_err(|e| serde::de::Error::custom(format!("{e:#}")))
    }
}

fn gcd(a: i128, b: i128) -> i128 {
    let (mut a, mut b) = (a.abs(), b.abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.max(1)
}

impl Rational {
    /// Checked constructor for values from outside: `den > 0`, both parts within `MAX_PART` after reduction.
    pub fn try_new(num: i128, den: i128) -> Result<Rational> {
        ensure!(den > 0, "E_RATIONAL: denominator {den} must be positive");
        let g = gcd(num, den);
        let (n, d) = (num / g, den / g);
        ensure!(
            n.abs() <= MAX_PART as i128 && d <= MAX_PART as i128,
            "E_RATIONAL: {num}/{den} is outside the supported range (|num|, den <= {MAX_PART})"
        );
        Ok(Rational { num: n as i64, den: d as i64 })
    }
    /// Derived values (inputs went through `try_new`). Narrowing to i64 is checked: a value that does not
    /// fit is a bug or an unforeseen input, reported as `E_RATIONAL` (the panic hook keeps the code) rather than a
    /// silently truncated, wrong time.
    pub fn new(num: i128, den: i128) -> Rational {
        assert!(den != 0, "E_RATIONAL: zero denominator in derived arithmetic");
        let s = if den < 0 { -1 } else { 1 };
        let g = gcd(num, den);
        match (i64::try_from(s * num / g), i64::try_from(s * den / g)) {
            (Ok(num), Ok(den)) => Rational { num, den },
            _ => panic!("E_RATIONAL: {num}/{den} overflows i64 in derived arithmetic"),
        }
    }
    pub fn int(v: i64) -> Rational {
        Rational { num: v, den: 1 }
    }
    pub const ZERO: Rational = Rational { num: 0, den: 1 };
    /// "30000/1001", "30", "2.5", "-0.25" (decimals are exact).
    pub fn parse(s: &str) -> Result<Rational> {
        let s = s.trim();
        if let Some((a, b)) = s.split_once('/') {
            let (a, b): (i128, i128) = (
                a.trim().parse().map_err(|_| anyhow!("E_RATIONAL: cannot parse '{s}'"))?,
                b.trim().parse().map_err(|_| anyhow!("E_RATIONAL: cannot parse '{s}'"))?,
            );
            return Rational::try_new(a, b).with_context(|| format!("E_RATIONAL: '{s}'"));
        }
        let neg = s.starts_with('-');
        let body = s.trim_start_matches(['-', '+']);
        let (ip, fp) = body.split_once('.').unwrap_or((body, ""));
        ensure!(fp.len() <= 9 && ip.chars().chain(fp.chars()).all(|c| c.is_ascii_digit()), "E_RATIONAL: cannot parse '{s}'");
        let den = 10i128.pow(fp.len() as u32);
        ensure!(ip.len() <= 12, "E_RATIONAL: '{s}' is outside the supported range");
        let num = format!("{}{}", if ip.is_empty() { "0" } else { ip }, fp)
            .parse::<i128>()
            .map_err(|_| anyhow!("E_RATIONAL: cannot parse '{s}'"))?;
        Rational::try_new(if neg { -num } else { num }, den).with_context(|| format!("E_RATIONAL: '{s}'"))
    }
    pub fn from_json(v: &Value) -> Result<Rational> {
        match v {
            Value::Number(n) => Rational::parse(&n.to_string()),
            Value::String(s) => Rational::parse(s),
            Value::Object(o) => {
                ensure!(o.keys().all(|k| k == "num" || k == "den"), "E_RATIONAL: only num and den are allowed");
                Rational::try_new(
                    o.get("num").and_then(Value::as_i64).context("E_RATIONAL: num must be an integer")? as i128,
                    o.get("den").and_then(Value::as_i64).context("E_RATIONAL: den must be an integer")? as i128,
                )
            }
            _ => bail!("E_RATIONAL: expected a number, \"a/b\" string or {{num, den}}"),
        }
    }
    pub fn f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }
    pub fn mul(self, o: Rational) -> Rational {
        Rational::new(self.num as i128 * o.num as i128, self.den as i128 * o.den as i128)
    }
    pub fn div(self, o: Rational) -> Rational {
        Rational::new(self.num as i128 * o.den as i128, self.den as i128 * o.num as i128)
    }
    pub fn add(self, o: Rational) -> Rational {
        Rational::new(self.num as i128 * o.den as i128 + o.num as i128 * self.den as i128, self.den as i128 * o.den as i128)
    }
    pub fn sub(self, o: Rational) -> Rational {
        self.add(Rational { num: -o.num, den: o.den })
    }
    /// self >= o (exact)
    pub fn cmp_ge(self, o: Rational) -> bool {
        self.num as i128 * o.den as i128 >= o.num as i128 * self.den as i128
    }
    pub fn floor(self) -> i64 {
        (self.num as i128).div_euclid(self.den as i128) as i64
    }
    pub fn round(self) -> i64 {
        (2 * self.num as i128 + self.den as i128).div_euclid(2 * self.den as i128) as i64
    }
    /// Microseconds, floored (what FFmpeg's `-ss` gets).
    pub fn floor_us(self) -> i64 {
        self.mul(Rational::int(1_000_000)).floor()
    }
}

impl std::fmt::Display for Rational {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.num, self.den)
    }
}

fn us_arg(us: i64) -> String {
    format!("{}{}.{:06}", if us < 0 { "-" } else { "" }, us.abs() / 1_000_000, us.abs() % 1_000_000)
}

// ---------------------------------------------------------------- probe

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Color {
    pub matrix: String,
    pub primaries: String,
    pub transfer: String,
    pub range: String,
    /// true when the file did not say and Mosio assumed (bt709 for >= 720 lines, else bt601; tv range for YUV)
    pub assumed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoInfo {
    pub stream: u32,
    pub codec: String,
    pub profile: Option<String>,
    pub coded_width: u32,
    pub coded_height: u32,
    /// after applying the display matrix (what the viewer sees)
    pub width: u32,
    pub height: u32,
    pub rotation: i32,
    pub pix_fmt: String,
    pub alpha: bool,
    /// decoder forced to keep alpha (VP8/VP9 alpha lives in side data only libvpx decodes)
    pub decoder: Option<String>,
    pub time_base: Rational,
    pub r_frame_rate: Rational,
    pub avg_frame_rate: Rational,
    pub frames: u64,
    pub keyframes: u64,
    pub max_gop_frames: u64,
    pub vfr: bool,
    pub frame_duration_min_us: i64,
    pub frame_duration_max_us: i64,
    pub duration_us: i64,
    pub field_order: String,
    pub color: Color,
    pub hdr: bool,
    pub extradata_blake3: Option<String>,
    pub level: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioInfo {
    pub stream: u32,
    pub codec: String,
    pub sample_rate: u32,
    pub channels: u32,
    pub channel_layout: String,
    pub sample_fmt: String,
    /// first sample's presentation time relative to media time zero
    pub start_us: i64,
    pub duration_us: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaIssue {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaInfo {
    pub schema: String,
    pub path: PathBuf,
    pub blake3: String,
    pub size_bytes: u64,
    /// video | image | audio
    pub kind: String,
    pub container: String,
    pub duration_us: Option<i64>,
    pub video: Option<VideoInfo>,
    pub audio: Option<AudioInfo>,
    pub warnings: Vec<MediaIssue>,
}

/// Display-order frame timestamps of one video stream (from packets: demux only, no decode).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrameIndex {
    pub time_base: Rational,
    /// presentation timestamps, ascending, in `time_base` units
    pub pts: Vec<i64>,
    pub key: Vec<bool>,
    /// container start_time in seconds as a rational (FFmpeg's -ss is relative to it)
    pub format_start: Rational,
}

impl FrameIndex {
    pub fn len(&self) -> usize {
        self.pts.len()
    }
    pub fn is_empty(&self) -> bool {
        self.pts.is_empty()
    }
    /// media time of frame i (relative to the first frame)
    pub fn time(&self, i: usize) -> Rational {
        Rational::int(self.pts[i] - self.pts[0]).mul(self.time_base)
    }
    /// The frame on screen at media time t: the last frame whose pts <= t (sample-and-hold, the same rule a
    /// `<video>` element uses after a seek). Before the first frame -> frame 0.
    pub fn frame_at(&self, t: Rational) -> usize {
        let target = t.div(self.time_base).floor() + self.pts[0];
        match self.pts.binary_search(&target) {
            Ok(i) => i,
            Err(0) => 0,
            Err(i) => i - 1,
        }
    }
    fn seek_arg(&self, i: usize) -> String {
        // absolute presentation time minus the container start (what -ss means), floored to µs, so the
        // decoder's accurate-seek trim keeps frame i and drops i-1.
        let abs = Rational::int(self.pts[i]).mul(self.time_base).sub(self.format_start);
        us_arg(abs.floor_us())
    }
}

fn ffprobe(args: &[&str], input: &Path) -> Result<Value> {
    let mut cmd = crate::childenv::command("ffprobe");
    cmd.args(["-v", "error", "-of", "json"]).args(crate::ffjob::untrusted_input(input)?).args(args).arg(input);
    let out = crate::ffjob::run(&mut cmd, "ffprobe", std::time::Duration::from_secs(60))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let code = crate::ffjob::classify_input(&err, input);
        bail!("{code}: {} cannot be read: {}", input.display(), err.lines().last().unwrap_or("unknown error"));
    }
    serde_json::from_slice(&out.stdout).context("E_MEDIA_CORRUPT: ffprobe output")
}

fn rat_field(v: &Value) -> Option<Rational> {
    let s = v.as_str()?;
    let r = Rational::parse(s).ok()?;
    (r.num > 0 && r.den > 0).then_some(r)
}

fn str_field(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or("").to_string()
}

const IMAGE_CODECS: &[&str] = &["png", "mjpeg", "webp", "bmp", "tiff", "gif", "jpegxl", "qoi"];

/// Probe a media file into typed metadata. Builds the frame index too (needed for frame counts, VFR and GOPs).
pub fn probe(path: &Path) -> Result<(MediaInfo, Option<FrameIndex>)> {
    ensure!(path.is_file(), "E_MEDIA_MISSING: {} not found", path.display());
    let size_bytes = std::fs::metadata(path)?.len();
    ensure!(size_bytes > 0, "E_MEDIA_CORRUPT: {} is empty", path.display());
    let v = ffprobe(&["-show_format", "-show_streams", "-show_data"], path)?;
    let streams = v["streams"].as_array().cloned().unwrap_or_default();
    let fmt = &v["format"];
    let mut warnings = Vec::new();
    let format_start = fmt["start_time"].as_str().and_then(|s| Rational::parse(s).ok()).unwrap_or(Rational::ZERO);
    let vs = streams.iter().find(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"].as_i64() != Some(1));
    let as_ = streams.iter().find(|s| s["codec_type"] == "audio");
    if vs.is_none() && as_.is_none() {
        bail!("E_MEDIA_NO_STREAMS: {} has no video or audio stream", path.display());
    }
    let mut video = None;
    let mut index = None;
    let mut kind = "audio";
    if let Some(s) = vs {
        let codec = str_field(s, "codec_name");
        if codec.is_empty() || codec == "none" {
            bail!("E_MEDIA_UNSUPPORTED: video codec of {} is unknown to this FFmpeg build", path.display());
        }
        let si = s["index"].as_u64().unwrap_or(0) as u32;
        let tb = rat_field(&s["time_base"]).context("E_MEDIA_CORRUPT: video time_base")?;
        let idx = build_index(path, si, tb, format_start)?;
        ensure!(!idx.is_empty(), "E_MEDIA_CORRUPT: {} has a video stream without frames", path.display());
        let rotation = s["side_data_list"]
            .as_array()
            .and_then(|l| l.iter().find_map(|d| d["rotation"].as_i64()))
            .or_else(|| s["tags"]["rotate"].as_str().and_then(|r| r.parse().ok()))
            .unwrap_or(0);
        let rotation = (((-rotation) % 360 + 360) % 360) as i32; // ffprobe reports counter-clockwise; we store clockwise
        let (cw, ch) = checked_dims(s["width"].as_u64().unwrap_or(0), s["height"].as_u64().unwrap_or(0))?;
        let (w, h) = if rotation % 180 == 90 { (ch, cw) } else { (cw, ch) };
        if rotation % 90 != 0 {
            bail!("E_MEDIA_UNSUPPORTED: rotation {rotation}° is not a multiple of 90");
        }
        let pix_fmt = str_field(s, "pix_fmt");
        let tags_alpha = s["tags"]["alpha_mode"].as_str().or(s["tags"]["ALPHA_MODE"].as_str()) == Some("1");
        let decoder = match codec.as_str() {
            "vp9" if tags_alpha => Some("libvpx-vp9".to_string()),
            "vp8" if tags_alpha => Some("libvpx".to_string()),
            _ => None,
        };
        let alpha = tags_alpha
            || pix_fmt.contains('a')
                && (pix_fmt.starts_with("yuva")
                    || pix_fmt.starts_with("rgba")
                    || pix_fmt.starts_with("bgra")
                    || pix_fmt.starts_with("argb")
                    || pix_fmt.starts_with("abgr")
                    || pix_fmt.starts_with("gbrap")
                    || pix_fmt.starts_with("ya")
                    || pix_fmt.starts_with("pal8"));
        // Colour fields missing at stream level (H.264/HEVC VUI in containers without colour atoms) are read from
        // the first decoded frame instead of being assumed: a PQ/HLG file must never pass as SDR.
        let mut s = s.clone();
        if ["color_transfer", "color_space", "color_primaries", "color_range"]
            .iter()
            .any(|k| s[*k].as_str().is_none_or(|v| v.is_empty() || v == "unknown"))
            && let Ok(fv) = ffprobe(
                &[
                    "-select_streams",
                    &si.to_string(),
                    "-read_intervals",
                    "%+#1",
                    "-show_entries",
                    "frame=color_transfer,color_space,color_primaries,color_range",
                ],
                path,
            )
            && let Some(f0) = fv["frames"].as_array().and_then(|a| a.first())
        {
            for k in ["color_transfer", "color_space", "color_primaries", "color_range"] {
                if s[k].as_str().is_none_or(|v| v.is_empty() || v == "unknown")
                    && let Some(v) = f0[k].as_str().filter(|v| !v.is_empty() && *v != "unknown")
                {
                    s[k] = Value::String(v.to_string());
                }
            }
        }
        let s = &s;
        let transfer = str_field(s, "color_transfer");
        let hdr = matches!(transfer.as_str(), "smpte2084" | "arib-std-b67");
        let is_rgb = pix_fmt.starts_with("rgb")
            || pix_fmt.starts_with("bgr")
            || pix_fmt.starts_with("gbr")
            || pix_fmt.starts_with("argb")
            || pix_fmt.starts_with("abgr")
            || pix_fmt == "pal8"
            || pix_fmt.starts_with("gray")
            || pix_fmt.starts_with("ya");
        let given_matrix = str_field(s, "color_space");
        let given_range = str_field(s, "color_range");
        let mut assumed = false;
        let matrix = if is_rgb {
            "rgb".to_string()
        } else if given_matrix.is_empty() || given_matrix == "unknown" {
            assumed = true;
            if h >= 720 || w >= 1280 { "bt709" } else { "smpte170m" }.to_string()
        } else {
            given_matrix
        };
        let range = if is_rgb || pix_fmt.starts_with("yuvj") {
            "pc".to_string()
        } else if given_range.is_empty() || given_range == "unknown" {
            assumed = true;
            "tv".to_string()
        } else {
            given_range
        };
        let mut durs: Vec<i64> = idx.pts.windows(2).map(|w| w[1] - w[0]).collect();
        durs.sort_unstable();
        let to_us = |t: i64| Rational::int(t).mul(tb).floor_us();
        let (dmin, dmax) = (durs.first().copied().unwrap_or(0), durs.last().copied().unwrap_or(0));
        // VFR: frame durations differ by more than one tick (timestamp rounding in the container is not VFR)
        let vfr = dmax - dmin > 1;
        let avg = rat_field(&s["avg_frame_rate"]);
        let r = rat_field(&s["r_frame_rate"]);
        let last_dur = avg.map(|a| Rational::int(1).div(a).div(tb).round()).unwrap_or(dmax.max(1));
        let duration = to_us(idx.pts[idx.len() - 1] - idx.pts[0] + last_dur.max(1));
        let mut gop = 0u64;
        let mut cur = 0u64;
        for &k in &idx.key {
            if k {
                cur = 0;
            }
            cur += 1;
            gop = gop.max(cur);
        }
        let field_order = s["field_order"].as_str().unwrap_or("progressive").to_string();
        if !matches!(field_order.as_str(), "progressive" | "unknown") {
            warnings.push(MediaIssue {
                code: "W_INTERLACED".into(),
                message: format!("field order {field_order}: frames are composited as stored (no deinterlace)"),
            });
        }
        if assumed {
            warnings.push(MediaIssue {
                code: "W_COLOR_ASSUMED".into(),
                message: format!("colour metadata missing; assuming {matrix}, {range} range"),
            });
        }
        if vfr {
            warnings.push(MediaIssue {
                code: "W_VFR".into(),
                message: format!(
                    "variable frame rate: frame durations {}..{} µs; frames are sampled by timestamp",
                    to_us(dmin),
                    to_us(dmax)
                ),
            });
        }
        let ed = s["extradata"].as_str().map(|e| blake3::hash(e.as_bytes()).to_hex()[..16].to_string());
        let image = idx.len() == 1 && IMAGE_CODECS.contains(&codec.as_str());
        if image {
            kind = "image";
        } else {
            kind = "video";
        }
        video = Some(VideoInfo {
            stream: si,
            profile: s["profile"].as_str().map(String::from),
            level: s["level"].as_i64(),
            coded_width: cw,
            coded_height: ch,
            width: w,
            height: h,
            rotation,
            alpha,
            decoder,
            time_base: tb,
            r_frame_rate: r.unwrap_or(Rational::int(0)),
            avg_frame_rate: avg.unwrap_or(Rational::int(0)),
            frames: idx.len() as u64,
            keyframes: idx.key.iter().filter(|k| **k).count() as u64,
            max_gop_frames: gop,
            vfr,
            frame_duration_min_us: to_us(dmin),
            frame_duration_max_us: to_us(dmax),
            duration_us: duration,
            field_order,
            color: Color { matrix, primaries: str_field(s, "color_primaries"), transfer, range, assumed },
            hdr,
            extradata_blake3: ed,
            pix_fmt,
            codec,
        });
        index = Some(idx);
    }
    let t0 = index.as_ref().map(|i| Rational::int(i.pts[0]).mul(i.time_base));
    let audio = as_.map(|s| {
        let start = s["start_time"].as_str().and_then(|x| Rational::parse(x).ok()).unwrap_or(Rational::ZERO);
        AudioInfo {
            stream: s["index"].as_u64().unwrap_or(0) as u32,
            codec: str_field(s, "codec_name"),
            sample_rate: s["sample_rate"].as_str().and_then(|x| x.parse().ok()).unwrap_or(0),
            channels: s["channels"].as_u64().unwrap_or(0) as u32,
            channel_layout: str_field(s, "channel_layout"),
            sample_fmt: str_field(s, "sample_fmt"),
            start_us: start.sub(t0.unwrap_or(start)).floor_us(),
            duration_us: s["duration"].as_str().and_then(|x| Rational::parse(x).ok()).map(|d| d.floor_us()),
        }
    });
    if let Some(a) = &audio
        && (a.sample_rate == 0 || a.channels == 0)
    {
        bail!("E_MEDIA_CORRUPT: audio stream without sample rate or channels");
    }
    let duration_us = video
        .as_ref()
        .filter(|_| kind == "video")
        .map(|v| v.duration_us)
        .or_else(|| audio.as_ref().and_then(|a| a.duration_us))
        .or_else(|| fmt["duration"].as_str().and_then(|x| Rational::parse(x).ok()).map(|d| d.floor_us()));
    Ok((
        MediaInfo {
            schema: "mosio.media-info/1".into(),
            path: path.to_path_buf(),
            blake3: hash_file(path)?,
            size_bytes,
            kind: kind.into(),
            container: str_field(fmt, "format_name"),
            duration_us,
            video,
            audio,
            warnings,
        },
        index,
    ))
}

fn build_index(path: &Path, stream: u32, tb: Rational, format_start: Rational) -> Result<FrameIndex> {
    let mut cmd = crate::childenv::command("ffprobe");
    cmd.args(["-v", "error"])
        .args(crate::ffjob::untrusted_input(path)?)
        .args(["-select_streams", &stream.to_string(), "-show_entries", "packet=pts,dts,flags", "-of", "csv=p=0"])
        .arg(path);
    let out = crate::ffjob::run(&mut cmd, "ffprobe packet scan", std::time::Duration::from_secs(600))?;
    if !out.status.success() {
        bail!("E_MEDIA_CORRUPT: packet scan failed: {}", String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or(""));
    }
    let mut v: Vec<(i64, bool)> = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let f: Vec<&str> = line.split(',').collect();
        if f.len() < 3 {
            continue;
        }
        if f[2].contains('D') {
            continue; // discarded by the container's edit list
        }
        let pts = f[0].parse::<i64>().or_else(|_| f[1].parse::<i64>());
        let Ok(pts) = pts else { continue };
        v.push((pts, f[2].contains('K')));
    }
    v.sort_by_key(|x| x.0);
    v.dedup_by_key(|x| x.0);
    if v.first().is_some_and(|x| !x.1) {
        // open-GOP / broken leading frames: the first decodable frame is the first keyframe
        let k = v.iter().position(|x| x.1).ok_or_else(|| anyhow!("E_MEDIA_CORRUPT: no keyframe in {}", path.display()))?;
        v.drain(..k);
    }
    Ok(FrameIndex { time_base: tb, pts: v.iter().map(|x| x.0).collect(), key: v.iter().map(|x| x.1).collect(), format_start })
}

// ---------------------------------------------------------------- decode

#[expect(dead_code)] // pts is part of the decoder API (callers map frames by index)
pub struct DecodedFrame {
    pub index: usize,
    pub pts: i64,
    pub rgba: Vec<u8>,
}

pub struct Decoder {
    child: Child,
    stdout: ChildStdout,
    pts_rx: Receiver<i64>,
    errors: Arc<Mutex<Vec<String>>>,
    pub width: u32,
    pub height: u32,
    index: Arc<FrameIndex>,
    pub next: usize,
    path: PathBuf,
    watchdog: crate::ffjob::Watchdog,
}

/// RGBA conversion filter for a stream (explicit matrix and range; bit-exact scaler flags).
pub fn rgba_filter(v: &VideoInfo, w: u32, h: u32) -> String {
    let m = match v.color.matrix.as_str() {
        "bt709" => "bt709",
        "smpte170m" | "bt470bg" | "bt601" => "bt601",
        "bt2020nc" | "bt2020c" => "bt2020",
        "smpte240m" => "smpte240m",
        "fcc" => "fcc",
        _ => "bt709",
    };
    let r = if v.color.range == "pc" { "pc" } else { "tv" };
    let mut f = String::new();
    if w != v.width || h != v.height {
        f.push_str(&format!("scale={w}:{h}:in_color_matrix={m}:in_range={r}:flags=bicubic+accurate_rnd+full_chroma_int+bitexact,"));
    } else {
        f.push_str(&format!("scale=in_color_matrix={m}:in_range={r}:flags=accurate_rnd+full_chroma_int+bitexact,"));
    }
    f.push_str("format=rgba");
    f
}

impl Decoder {
    /// Decode from source frame `start` (frame-accurate seek when start > 0), optionally scaled to w x h.
    pub fn open(path: &Path, info: &VideoInfo, index: Arc<FrameIndex>, start: usize, size: Option<(u32, u32)>) -> Result<Decoder> {
        ensure!(start < index.len(), "E_FRAME_RANGE: frame {start} of {}", index.len());
        if info.hdr {
            bail!("E_MEDIA_HDR_UNSUPPORTED: {} is HDR ({}); the SDR baseline does not tone-map", path.display(), info.color.transfer);
        }
        let (w, h) = size.unwrap_or((info.width, info.height));
        let mut cmd = crate::childenv::command("ffmpeg");
        cmd.args(["-hide_banner", "-nostdin", "-nostats", "-loglevel", "info", "-threads", "1", "-copyts"]);
        if let Some(d) = &info.decoder {
            cmd.args(["-c:v", d]);
        }
        if start > 0 {
            cmd.args(["-ss", &index.seek_arg(start)]);
        }
        cmd.args(crate::ffjob::untrusted_input(path)?).arg("-i").arg(path);
        cmd.args(["-map", &format!("0:{}", info.stream), "-an", "-sn", "-dn"])
            .args(["-vf", &format!("showinfo=checksum=0,{}", rgba_filter(info, w, h))])
            .args(["-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // hardened (dies with mosio), memory-limited, and watched: cancel or a 60 s stall kills it
        let mut child = crate::ffjob::prepare(&mut cmd).spawn().context("E_FFMPEG_MISSING: spawning ffmpeg")?;
        let watchdog = crate::ffjob::Watchdog::start(child.id(), std::time::Duration::from_secs(60));
        // judged only while a frame is being waited for (see `next_frame`)
        watchdog.pause();
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let (tx, rx) = channel();
        let errors = Arc::new(Mutex::new(Vec::new()));
        let errs = errors.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if line.contains("Parsed_showinfo") && line.contains(" n:") {
                    if let Some(p) = line.split("pts:").nth(1).and_then(|r| r.split_whitespace().next()).and_then(|x| x.parse::<i64>().ok())
                        && tx.send(p).is_err()
                    {
                        return;
                    }
                } else if line.contains("rror") || line.contains("nvalid") || line.contains("orrupt") {
                    let mut e = errs.lock_or_recover();
                    if e.len() < 20 {
                        e.push(line);
                    }
                }
            }
        });
        Ok(Decoder { child, stdout, pts_rx: rx, errors, width: w, height: h, index, next: start, path: path.to_path_buf(), watchdog })
    }

    /// Next frame in presentation order, or None at the end of the stream.
    pub fn next_frame(&mut self) -> Result<Option<DecodedFrame>> {
        let mut buf = vec![0u8; self.width as usize * self.height as usize * 4];
        let mut got = 0;
        self.watchdog.resume();
        while got < buf.len() {
            match self.stdout.read(&mut buf[got..]) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    self.watchdog.pause();
                    return Err(e.into());
                }
            }
        }
        self.watchdog.pause();
        if let Some(code) = self.watchdog.fired() {
            self.watchdog.disarm();
            let _ = self.child.wait();
            bail!(
                "{code}: decoding {} stopped at frame {} ({})",
                self.path.display(),
                self.next,
                if code == "E_CANCELLED" { "cancelled" } else { "no progress for 60 s" }
            );
        }
        if got == 0 {
            if self.next < self.index.len() {
                self.watchdog.disarm();
                let _ = self.child.wait();
                let errs = self.errors.lock_or_recover().join(" | ");
                bail!(
                    "E_MEDIA_DECODE: {} ended after frame {} of {} ({})",
                    self.path.display(),
                    self.next,
                    self.index.len(),
                    if errs.is_empty() { "truncated or undecodable frames".into() } else { errs }
                );
            }
            return Ok(None);
        }
        ensure!(got == buf.len(), "E_MEDIA_DECODE: short frame from {}", self.path.display());
        let pts = self.pts_rx.recv().map_err(|_| anyhow!("E_MEDIA_DECODE: decoder stopped reporting timestamps"))?;
        let idx = self
            .index
            .pts
            .binary_search(&pts)
            .map_err(|_| anyhow!("E_MEDIA_TIMESTAMP: decoded pts {pts} is not in the index of {}", self.path.display()))?;
        if idx != self.next {
            bail!(
                "E_MEDIA_SEEK: expected source frame {} (pts {}), decoder produced frame {idx} (pts {pts}) in {}",
                self.next,
                self.index.pts.get(self.next).copied().unwrap_or(-1),
                self.path.display()
            );
        }
        self.next += 1;
        self.watchdog.tick();
        Ok(Some(DecodedFrame { index: idx, pts, rgba: buf }))
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        self.watchdog.disarm();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// ---------------------------------------------------------------- source with cache

/// Bounded LRU of decoded frames shared by every source in a process (bytes budget).
pub struct FrameCache {
    budget: usize,
    used: usize,
    map: HashMap<(String, usize, u32, u32), Arc<Vec<u8>>>,
    order: VecDeque<(String, usize, u32, u32)>,
    pub hits: u64,
    pub misses: u64,
}

impl FrameCache {
    pub fn new(budget_bytes: usize) -> FrameCache {
        FrameCache { budget: budget_bytes, used: 0, map: HashMap::new(), order: VecDeque::new(), hits: 0, misses: 0 }
    }
    pub fn get(&mut self, k: &(String, usize, u32, u32)) -> Option<Arc<Vec<u8>>> {
        let v = self.map.get(k).cloned();
        if v.is_some() {
            self.hits += 1;
            if let Some(p) = self.order.iter().position(|x| x == k) {
                let k = self.order.remove(p).unwrap();
                self.order.push_back(k);
            }
        } else {
            self.misses += 1;
        }
        v
    }
    pub fn put(&mut self, k: (String, usize, u32, u32), v: Arc<Vec<u8>>) {
        if v.len() > self.budget || self.map.contains_key(&k) {
            return;
        }
        self.used += v.len();
        self.map.insert(k.clone(), v);
        self.order.push_back(k);
        while self.used > self.budget {
            let Some(old) = self.order.pop_front() else { break };
            if let Some(b) = self.map.remove(&old) {
                self.used -= b.len();
            }
        }
    }
    #[cfg(test)]
    pub fn used_bytes(&self) -> usize {
        self.used
    }
}

/// Random access to one video stream: sequential reads reuse the running decoder; jumps further than
/// `forward_limit` frames ahead (or backwards) restart it with a frame-accurate seek.
pub struct VideoSource {
    pub path: PathBuf,
    pub info: MediaInfo,
    pub index: Arc<FrameIndex>,
    dec: Option<Decoder>,
    pub size: (u32, u32),
    pub forward_limit: usize,
    pub seeks: u64,
    pub decoded: u64,
}

impl VideoSource {
    pub fn open(path: &Path, size: Option<(u32, u32)>) -> Result<VideoSource> {
        let (info, index) = probe(path)?;
        let index = Arc::new(index.ok_or_else(|| anyhow!("E_MEDIA_NO_VIDEO: {} has no video stream", path.display()))?);
        let v = info.video.as_ref().unwrap();
        let size = size.unwrap_or((v.width, v.height));
        let forward_limit = (v.max_gop_frames as usize).clamp(8, 300);
        Ok(VideoSource { path: path.to_path_buf(), info, index, dec: None, size, forward_limit, seeks: 0, decoded: 0 })
    }
    pub fn from_probe(path: &Path, info: MediaInfo, index: Arc<FrameIndex>, size: (u32, u32)) -> VideoSource {
        let forward_limit = info.video.as_ref().map(|v| v.max_gop_frames as usize).unwrap_or(30).clamp(8, 300);
        VideoSource { path: path.to_path_buf(), info, index, dec: None, size, forward_limit, seeks: 0, decoded: 0 }
    }
    fn key(&self, i: usize) -> (String, usize, u32, u32) {
        (self.info.blake3.clone(), i, self.size.0, self.size.1)
    }
    pub fn frame(&mut self, i: usize, cache: &Mutex<FrameCache>) -> Result<Arc<Vec<u8>>> {
        let i = i.min(self.index.len() - 1);
        if let Some(f) = cache.lock_or_recover().get(&self.key(i)) {
            return Ok(f);
        }
        let reuse = self.dec.as_ref().is_some_and(|d| d.next <= i && i - d.next <= self.forward_limit);
        if !reuse {
            let v = self.info.video.as_ref().unwrap();
            self.dec = Some(Decoder::open(&self.path, v, self.index.clone(), i, Some(self.size))?);
            if i > 0 {
                self.seeks += 1;
            }
        }
        let d = self.dec.as_mut().unwrap();
        loop {
            let f = d.next_frame()?.ok_or_else(|| anyhow!("E_MEDIA_DECODE: stream ended before frame {i}"))?;
            self.decoded += 1;
            let at = f.index;
            let buf = Arc::new(f.rgba);
            if at == i {
                cache.lock_or_recover().put(self.key(i), buf.clone());
                return Ok(buf);
            }
        }
    }
}

// ---------------------------------------------------------------- stills, filmstrip, proxy

/// Encode RGBA to PNG or JPEG with FFmpeg (one process, explicit argv).
pub fn write_image(rgba: &[u8], w: u32, h: u32, out: &Path) -> Result<()> {
    if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).with_context(|| format!("E_MEDIA_OUT: cannot create {}", dir.display()))?;
    }
    let jpeg = out.extension().is_some_and(|e| e == "jpg" || e == "jpeg");
    let mut cmd = crate::childenv::command("ffmpeg");
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-y",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "-s",
        &format!("{w}x{h}"),
        "-i",
        "pipe:0",
    ]);
    if jpeg {
        cmd.args(["-vf", "scale=out_color_matrix=bt601:out_range=pc:flags=accurate_rnd+full_chroma_int,format=yuvj420p", "-q:v", "3"]);
    }
    cmd.args(["-frames:v", "1", "-fflags", "+bitexact", "-flags:v", "+bitexact", "-map_metadata", "-1"]).arg(out);
    let mut c = crate::ffjob::prepare(&mut cmd).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn()?;
    // stderr is drained concurrently while stdin is written (ffmpeg -loglevel error writes little, but never risk it)
    let ring = crate::ffjob::StderrRing::drain(c.stderr.take().unwrap(), 50, |_| {});
    let w = c.stdin.take().unwrap().write_all(rgba);
    let st = c.wait()?;
    w?;
    let o = std::process::Output { status: st, stdout: vec![], stderr: ring.text().into_bytes() };
    ensure!(o.status.success(), "E_ENCODE: image write failed: {}", String::from_utf8_lossy(&o.stderr).trim());
    Ok(())
}

#[derive(Debug, Serialize)]
pub struct Filmstrip {
    pub schema: &'static str,
    pub media: String,
    pub image: PathBuf,
    pub tile_width: u32,
    pub tile_height: u32,
    pub tiles: Vec<FilmTile>,
    pub decode_ms: f64,
}

#[derive(Debug, Serialize)]
pub struct FilmTile {
    pub x: u32,
    pub frame: usize,
    pub time_us: i64,
}

/// `count` evenly spaced thumbnails, `height` px tall, laid out left to right in one image.
pub fn filmstrip(path: &Path, count: usize, height: u32, out: &Path) -> Result<Filmstrip> {
    ensure!((1..=200).contains(&count), "E_ARG: count must be 1..=200");
    let mut src = VideoSource::open(path, None)?;
    let v = src.info.video.clone().unwrap();
    let tw = ((v.width as u64 * height as u64 / v.height as u64) as u32).max(2) & !1;
    let th = height & !1;
    src.size = (tw, th);
    let cache = Mutex::new(FrameCache::new(0));
    let n = src.index.len();
    let dur = Rational::new(v.duration_us as i128, 1_000_000);
    let mut img = vec![0u8; (tw as usize * count) * th as usize * 4];
    let mut tiles = Vec::new();
    let t = Instant::now();
    for k in 0..count {
        // tile k shows the middle of its time slot
        let at = dur.mul(Rational::new(2 * k as i128 + 1, 2 * count as i128));
        let fi = src.index.frame_at(at).min(n - 1);
        let f = src.frame(fi, &cache)?;
        for row in 0..th as usize {
            let d0 = (row * tw as usize * count + k * tw as usize) * 4;
            img[d0..d0 + tw as usize * 4].copy_from_slice(&f[row * tw as usize * 4..(row + 1) * tw as usize * 4]);
        }
        tiles.push(FilmTile { x: k as u32 * tw, frame: fi, time_us: src.index.time(fi).floor_us() });
    }
    let decode_ms = t.elapsed().as_secs_f64() * 1000.0;
    if let Some(p) = out.parent() {
        std::fs::create_dir_all(p)?;
    }
    write_image(&img, tw * count as u32, th, out)?;
    Ok(Filmstrip {
        schema: "mosio.filmstrip/1",
        media: src.info.blake3.clone(),
        image: out.to_path_buf(),
        tile_width: tw,
        tile_height: th,
        tiles,
        decode_ms,
    })
}

/// One frame at media time `t` (or source frame index) as PNG/JPEG.
pub fn still(path: &Path, at: Option<Rational>, frame: Option<usize>, width: Option<u32>, out: &Path) -> Result<Value> {
    let mut src = VideoSource::open(path, None)?;
    let v = src.info.video.clone().unwrap();
    if let Some(w) = width {
        src.size = (w & !1, ((v.height as u64 * w as u64 / v.width as u64) as u32).max(2) & !1);
    }
    let fi = match (frame, at) {
        (Some(f), _) => f,
        (None, Some(t)) => src.index.frame_at(t),
        _ => 0,
    };
    ensure!(fi < src.index.len(), "E_FRAME_RANGE: frame {fi} of {}", src.index.len());
    let t = Instant::now();
    let f = src.frame(fi, &Mutex::new(FrameCache::new(0)))?;
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    write_image(&f, src.size.0, src.size.1, out)?;
    Ok(
        serde_json::json!({ "ok": true, "frame": fi, "pts": src.index.pts[fi], "time_us": src.index.time(fi).floor_us(), "image": out, "width": src.size.0, "height": src.size.1, "rgba_blake3": blake3::hash(&f).to_hex().to_string(), "decode_ms": ms }),
    )
}

/// Low-resolution editing proxy: H.264, short GOP, AAC; colour tags explicit. Same timestamps as the source
/// (frame rate is not changed, so proxy frame i == source frame i).
pub fn proxy(path: &Path, height: u32, out: &Path) -> Result<Value> {
    let (info, _) = probe(path)?;
    let v = info.video.as_ref().ok_or_else(|| anyhow!("E_MEDIA_NO_VIDEO: proxy needs video"))?;
    let h = height.min(v.height) & !1;
    let w = ((v.width as u64 * h as u64 / v.height as u64) as u32).max(2) & !1;
    let t = Instant::now();
    let mut cmd = crate::childenv::command("ffmpeg");
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"]).args(crate::ffjob::untrusted_input(path)?);
    if let Some(d) = &v.decoder {
        cmd.args(["-c:v", d]);
    }
    let vf =
        format!("{},scale=out_color_matrix=bt709:out_range=tv:flags=accurate_rnd+full_chroma_int,format=yuv420p", rgba_filter(v, w, h));
    cmd.arg("-i").arg(path).args(["-map", &format!("0:{}", v.stream), "-map", "0:a:0?", "-vf", &vf, "-fps_mode", "passthrough"]);
    cmd.args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "26", "-g", "15", "-bf", "0"]);
    cmd.args(["-color_primaries", "bt709", "-color_trc", "bt709", "-colorspace", "bt709", "-color_range", "tv"]);
    cmd.args(["-c:a", "aac", "-b:a", "128k", "-movflags", "+faststart", "-map_metadata", "-1"]).arg(out);
    let o = crate::ffjob::run(&mut cmd, "ffmpeg proxy", crate::ffjob::deadline(120, 10.0, v.duration_us as f64 / 1e6))?;
    ensure!(o.status.success(), "E_ENCODE: proxy failed: {}", String::from_utf8_lossy(&o.stderr).trim());
    // computed, not assumed: proxy frame i must be at the same media time as source frame i
    let (_, pix) = probe(out)?;
    let (_, six) = probe(path)?;
    let times = |ix: &FrameIndex| (0..ix.len()).map(|i| ix.time(i)).collect::<Vec<_>>();
    let (pt, st) = (pix.as_ref().map(times).unwrap_or_default(), six.as_ref().map(times).unwrap_or_default());
    let first_mismatch = pt.iter().zip(&st).position(|(a, b)| a != b);
    let matches = pt.len() == st.len() && first_mismatch.is_none();
    Ok(
        serde_json::json!({ "ok": true, "proxy": out, "width": w, "height": h, "source": info.blake3, "ms": t.elapsed().as_secs_f64() * 1000.0,
        "bytes": std::fs::metadata(out)?.len(), "frames_match_source": matches, "proxy_frames": pt.len(), "source_frames": st.len(), "first_mismatch": first_mismatch }),
    )
}

/// Strict integrity check: decode every stream completely with `-xerror` (decoders normally conceal damaged
/// packets and keep going, which would composite garbage frames silently).
pub fn verify(path: &Path) -> Result<Value> {
    let (info, index) = probe(path)?;
    let t = Instant::now();
    let mut cmd = crate::childenv::command("ffmpeg");
    cmd.args(["-hide_banner", "-nostdin", "-v", "error", "-xerror", "-err_detect", "crccheck+bitstream+buffer+explode"]);
    if let Some(d) = info.video.as_ref().and_then(|v| v.decoder.as_ref()) {
        cmd.args(["-c:v", d]);
    }
    cmd.args(crate::ffjob::untrusted_input(path)?).arg("-i").arg(path).args(["-map", "0:v?", "-map", "0:a?", "-f", "null", "-"]);
    let o = crate::ffjob::run(&mut cmd, "ffmpeg verify", crate::ffjob::deadline(120, 4.0, info.duration_us.unwrap_or(0) as f64 / 1e6))?;
    let stderr = String::from_utf8_lossy(&o.stderr);
    let err = verify_errors(&stderr);
    if !o.status.success() || !err.is_empty() {
        bail!("E_MEDIA_CORRUPT: {} fails a full decode: {}", path.display(), err.first().copied().unwrap_or("decoder error"));
    }
    Ok(serde_json::json!({ "ok": true, "media": info.blake3, "frames": index.map(|i| i.len()), "ms": t.elapsed().as_secs_f64() * 1000.0 }))
}

/// The lines of a strict decode's stderr that mean damage. Left out: the MP3 decoder's `bits_left=N` with N >= 0
/// (unused bits at the end of a granule, which LAME and most encoders write; only `-err_detect buffer` reports it and
/// every player, and Mosio's own decode, plays the samples unchanged) and FFmpeg's "Last message repeated" lines.
fn verify_errors(stderr: &str) -> Vec<&str> {
    let benign = |l: &str| {
        let l = l.trim();
        l.starts_with("Last message repeated")
            || (l.starts_with("[mp3")
                && l.rsplit_once("] bits_left=").is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())))
    };
    stderr.lines().filter(|l| !l.trim().is_empty() && !benign(l)).collect()
}

// ---------------------------------------------------------------- benchmark

/// Windows has no `getrusage(RUSAGE_CHILDREN)`: the benchmark reports 0 for child CPU and memory there.
#[cfg(windows)]
fn children_rusage() -> (f64, f64) {
    (0.0, 0.0)
}

#[cfg(unix)]
fn children_rusage() -> (f64, f64) {
    // (cpu seconds user+sys of reaped children, max rss MB of the largest child)
    // SAFETY: getrusage writes into a zeroed struct we own.
    unsafe {
        let mut ru: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_CHILDREN, &mut ru);
        let cpu =
            ru.ru_utime.tv_sec as f64 + ru.ru_utime.tv_usec as f64 / 1e6 + ru.ru_stime.tv_sec as f64 + ru.ru_stime.tv_usec as f64 / 1e6;
        (cpu, ru.ru_maxrss as f64 / 1024.0)
    }
}

fn pct(v: &mut [f64], p: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let i = ((v.len() as f64 - 1.0) * p).round() as usize;
    v[i]
}

/// Decode benchmark: first-frame latency, sequential throughput, random seek p50/p95 (every seek verified by
/// timestamp), plus a determinism check (seeked frames hash-equal to the sequential decode).
pub fn bench(path: &Path, seeks: usize, seed: u64, width: Option<u32>) -> Result<Value> {
    let (info, index) = probe(path)?;
    let index = Arc::new(index.ok_or_else(|| anyhow!("E_MEDIA_NO_VIDEO"))?);
    let v = info.video.clone().unwrap();
    let size = match width {
        Some(w) => (w & !1, ((v.height as u64 * w as u64 / v.width as u64) as u32).max(2) & !1),
        None => (v.width, v.height),
    };
    let (cpu0, _) = children_rusage();
    let t = Instant::now();
    let mut d = Decoder::open(path, &v, index.clone(), 0, Some(size))?;
    let first = d.next_frame()?.context("E_MEDIA_DECODE: no first frame")?;
    let first_ms = t.elapsed().as_secs_f64() * 1000.0;
    let mut seq = vec![blake3::hash(&first.rgba).to_hex().to_string()];
    while let Some(f) = d.next_frame()? {
        seq.push(blake3::hash(&f.rgba).to_hex().to_string());
    }
    let seq_s = t.elapsed().as_secs_f64();
    drop(d);
    ensure!(seq.len() == index.len(), "E_MEDIA_DECODE: decoded {} frames, index has {}", seq.len(), index.len());
    let mut rng = seed.max(1);
    let mut lat = Vec::new();
    let mut mismatches = Vec::new();
    for _ in 0..seeks {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        let i = (rng % index.len() as u64) as usize;
        let t = Instant::now();
        let mut d = Decoder::open(path, &v, index.clone(), i, Some(size))?;
        let f = d.next_frame()?.context("E_MEDIA_SEEK: nothing decoded after seek")?;
        lat.push(t.elapsed().as_secs_f64() * 1000.0);
        if blake3::hash(&f.rgba).to_hex().as_str() != seq[i] {
            mismatches.push(i);
        }
    }
    let (cpu1, maxrss) = children_rusage();
    let wall = t.elapsed().as_secs_f64();
    let dur_s = v.duration_us as f64 / 1e6;
    Ok(serde_json::json!({
        "ok": mismatches.is_empty(),
        "media": info.blake3, "codec": v.codec, "width": v.width, "height": v.height, "decode_size": [size.0, size.1],
        "frames": index.len(), "vfr": v.vfr, "max_gop_frames": v.max_gop_frames,
        "first_frame_ms": first_ms,
        "sequential": { "frames": seq.len(), "seconds": seq_s, "fps": seq.len() as f64 / seq_s, "realtime_x": dur_s / seq_s },
        "random_seek": { "count": seeks, "seed": seed, "p50_ms": pct(&mut lat.clone(), 0.5), "p95_ms": pct(&mut lat, 0.95), "mismatched_frames": mismatches },
        "ffmpeg_children": { "cpu_s": cpu1 - cpu0, "cpu_utilisation": (cpu1 - cpu0) / wall, "max_rss_mb": maxrss },
        "deterministic_seek": "every seeked frame is compared with the sequential decode of the same index",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_ignores_mp3_granule_padding_only() {
        let lame = "[mp3float @ 0x56d21ef3e400] bits_left=46\n    Last message repeated 2 times\n[mp3float @ 0x5] bits_left=0\n";
        assert!(verify_errors(lame).is_empty());
        // a negative count is an overread: damage
        assert_eq!(verify_errors("[mp3float @ 0x5] bits_left=-12\n"), ["[mp3float @ 0x5] bits_left=-12"]);
        // other decoders and other mp3 messages still fail
        assert_eq!(verify_errors("[mp3float @ 0x5] invalid block type\n").len(), 1);
        assert_eq!(verify_errors("[h264 @ 0x5] bits_left=4\n").len(), 1);
        assert_eq!(verify_errors("[aac @ 0x5] Prediction is not allowed in AAC-LC.\n").len(), 1);
    }

    #[test]
    fn video_dimensions_are_bounded_and_never_wrap() {
        assert_eq!(checked_dims(1920, 1080).unwrap(), (1920, 1080));
        for (w, h) in [(0, 10), ((1u64 << 32) + 5, 10), (60000, 60000), (10, 16385)] {
            assert!(checked_dims(w, h).is_err(), "{w}x{h}");
        }
    }

    #[test]
    fn rationals_reduce_and_parse_exactly() {
        assert_eq!(Rational::parse("60000/2002").unwrap(), Rational { num: 30000, den: 1001 });
        assert_eq!(Rational::parse("2.5").unwrap(), Rational { num: 5, den: 2 });
        assert_eq!(Rational::parse("-0.25").unwrap(), Rational { num: -1, den: 4 });
        assert_eq!(Rational::parse("0.1").unwrap().add(Rational::parse("0.2").unwrap()), Rational::parse("0.3").unwrap());
        assert_eq!(Rational::new(-7, 2).floor(), -4);
        assert_eq!(Rational::new(7, 2).round(), 4);
        assert_eq!(us_arg(2_569_233), "2.569233");
    }

    #[test]
    fn outside_rationals_never_panic() {
        // zero, negative and overflowing denominators are typed errors, from every entry point
        for bad in [
            "1/0",
            "1/-2",
            "1/18446744073709551616",
            "18446744073709551616/1",
            "4294967296/1",
            "1/4294967296",
            "abc",
            "1/x",
            "1e9",
            "9999999999999.5",
        ] {
            let e = Rational::parse(bad).unwrap_err();
            assert!(format!("{e:#}").contains("E_RATIONAL"), "{bad}: {e:#}");
        }
        for bad in [
            serde_json::json!({"num": 1, "den": 0}),
            serde_json::json!({"num": 1, "den": -1}),
            serde_json::json!({"num": 1}),
            serde_json::json!({"num": 1, "den": 1, "x": 2}),
            serde_json::json!({"num": 1u64 << 40, "den": 1}),
        ] {
            assert!(format!("{:#}", Rational::from_json(&bad).unwrap_err()).contains("E_RATIONAL"), "{bad}");
            assert!(serde_json::from_value::<Rational>(bad.clone()).is_err(), "serde {bad}");
        }
        assert_eq!(serde_json::from_value::<Rational>(serde_json::json!({"num": 2002, "den": 60000})).unwrap(), Rational::new(1001, 30000));
        // derived arithmetic never truncates silently
        assert!(std::panic::catch_unwind(|| Rational::new(1 << 70, 3)).is_err());
        assert_eq!(Rational::new(1 << 70, 1 << 70), Rational::int(1));
        // reduction happens before the bound: 2^32/2^32 is 1
        assert_eq!(Rational::parse("4294967296/4294967296").unwrap(), Rational::int(1));
    }

    #[test]
    fn frame_at_is_sample_and_hold_on_vfr() {
        // 1/15360 time base, frames at 0, 512, 1024 (30 fps) then 2048 (a 15 fps gap)
        let ix = FrameIndex {
            time_base: Rational::new(1, 15360),
            pts: vec![0, 512, 1024, 2048],
            key: vec![true, false, false, false],
            format_start: Rational::ZERO,
        };
        assert_eq!(ix.frame_at(Rational::ZERO), 0);
        assert_eq!(ix.frame_at(Rational::new(1, 30)), 1);
        assert_eq!(ix.frame_at(Rational::new(1, 10)), 2); // 1536 ticks: still frame 2 (held)
        assert_eq!(ix.frame_at(Rational::new(2048, 15360)), 3);
        assert_eq!(ix.frame_at(Rational::int(100)), 3);
    }

    #[test]
    fn ntsc_frame_mapping_over_ten_hours_has_no_drift() {
        // 29.97 source, frame k at k*1001/30000 s. Sampling at the frame's own time must return k exactly.
        let n = 10 * 3600 * 30;
        let ix = FrameIndex {
            time_base: Rational::new(1, 30000),
            pts: (0..n as i64).map(|k| k * 1001).collect(),
            key: vec![false; n],
            format_start: Rational::ZERO,
        };
        for k in [0usize, 1, 29_999, 500_000, n - 1] {
            assert_eq!(ix.frame_at(Rational::new(k as i128 * 1001, 30000)), k);
            assert_eq!(ix.frame_at(Rational::new(k as i128 * 1001 + 1000, 30000)), k);
        }
    }

    #[test]
    fn frame_cache_is_bounded() {
        let mut c = FrameCache::new(10);
        for i in 0..5 {
            c.put(("m".into(), i, 1, 1), Arc::new(vec![0; 4]));
        }
        assert!(c.used_bytes() <= 10);
        assert!(c.get(&("m".into(), 0, 1, 1)).is_none());
        assert!(c.get(&("m".into(), 4, 1, 1)).is_some());
    }
}
