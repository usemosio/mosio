//! FFmpeg as a separate process: one closed-GOP segment per cache unit, fed raw RGBA through a
//! pipe (the pipe is the bounded queue: a full pipe blocks capture = backpressure), then concat by
//! stream copy and mux with the mixed audio. Colour tags are explicit and match the conversion done.
//! Every FFmpeg child is hardened (killed if mosio dies), cancellable, and an unfinished segment encoder kills its
//! FFmpeg and removes the partial file when dropped (error or cancel).

use crate::lifecycle::CancelToken;
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

/// A digest of the FFmpeg on PATH (its version line and build configuration): part of every cache key that holds
/// encoded output. Remembered per version of the binary (`binid`), so commands do not run FFmpeg twice to learn it.
pub fn ffmpeg_build_id() -> Result<String> {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    if let Some(id) = ID.get() {
        return Ok(id.clone());
    }
    let id = match crate::binid::ffmpeg_binary() {
        Some(bin) => crate::binid::remembered("ffmpeg-build-id", &bin, ffmpeg_build_id_now)?,
        None => ffmpeg_build_id_now()?,
    };
    Ok(ID.get_or_init(|| id).clone())
}

fn ffmpeg_build_id_now() -> Result<String> {
    let g = crate::lifecycle::global();
    let v = crate::lifecycle::output(crate::childenv::command("ffmpeg").args(["-hide_banner", "-version"]), "ffmpeg -version", g)
        .context("E_FFMPEG_MISSING: ffmpeg not runnable")?;
    let b = crate::lifecycle::output(crate::childenv::command("ffmpeg").args(["-hide_banner", "-buildconf"]), "ffmpeg -buildconf", g)?;
    let first = String::from_utf8_lossy(&v.stdout).lines().next().unwrap_or("").to_string();
    Ok(blake3::hash(format!("{first}\n{}", String::from_utf8_lossy(&b.stdout)).as_bytes()).to_hex()[..16].to_string())
}

/// Name of the built-in preview preset (`mosio render --preset draft`; the cloud's `QUALITY=draft`).
pub const DRAFT: &str = "draft";

#[derive(Debug, Clone, Serialize)]
pub struct OutputPreset {
    pub name: String,
    pub codec: String,
    pub crf: u32,
    pub preset: String,
    pub pix_fmt: String,
    pub gop_frames: u32,
    pub scale: f64,
    pub threads: u32,
    /// the built-in `draft` preset (the project defines no `draft` of its own)
    #[serde(skip)]
    pub builtin_draft: bool,
    /// a hardware H.264 encoder for this local render (`mosio render --encoder`); None = libx264
    #[serde(skip)]
    pub hw: Option<HwEncoder>,
    /// `mosio render --fast` ([`make_fast`](Self::make_fast)): the conversion to YUV without swscale's exact rounding
    #[serde(skip)]
    pub fast: bool,
    /// output.<preset>.audio (format 1); not part of any cache key (audio is mixed on every render)
    #[serde(skip)]
    pub audio: AudioSpec,
}

/// A hardware H.264 encoder (`mosio render --encoder`), local renders only. Its bytes depend on the GPU and driver,
/// so it is never the default, never used by the cloud, and its name is part of the preset key (segments it encodes
/// are cached apart from libx264's). Mosio's own static FFmpeg has none, so `ffmpeg` is one that has it:
/// `$MOSIO_HW_FFMPEG`, else the system's. Only the encode runs there; the conversion to YUV stays on Mosio's FFmpeg
/// (bit-exact unless `--fast`).
#[derive(Debug, Clone, PartialEq)]
pub struct HwEncoder {
    /// h264_nvenc | h264_vaapi | h264_qsv | h264_videotoolbox
    pub codec: &'static str,
    pub ffmpeg: PathBuf,
}

/// `--encoder` names and their FFmpeg encoders, in the order `auto` tries them.
pub const HW_ENCODERS: [(&str, &str); 4] =
    [("nvenc", "h264_nvenc"), ("vaapi", "h264_vaapi"), ("qsv", "h264_qsv"), ("videotoolbox", "h264_videotoolbox")];

/// The VAAPI render node (`$MOSIO_VAAPI_DEVICE`, else the first GPU's).
fn vaapi_device() -> String {
    std::env::var("MOSIO_VAAPI_DEVICE").unwrap_or_else(|_| "/dev/dri/renderD128".into())
}

/// Global FFmpeg options a hardware encoder needs before its input: VAAPI opens its device.
fn hw_global_args(codec: &str) -> Vec<String> {
    match codec {
        "h264_vaapi" => vec!["-vaapi_device".into(), vaapi_device()],
        _ => vec![],
    }
}

/// What a hardware encoder needs at the end of the filter chain: VAAPI encodes from GPU surfaces.
fn hw_upload_filter(codec: &str) -> &'static str {
    match codec {
        "h264_vaapi" => ",format=nv12,hwupload",
        _ => "",
    }
}

/// FFmpeg binaries that may carry a hardware encoder: `$MOSIO_HW_FFMPEG`, every `ffmpeg` on PATH, the usual system ones.
fn hw_ffmpegs() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::env::var_os("MOSIO_HW_FFMPEG").map(PathBuf::from).into_iter().collect();
    if let Some(path) = std::env::var_os("PATH") {
        v.extend(std::env::split_paths(&path).map(|d| d.join(format!("ffmpeg{}", std::env::consts::EXE_SUFFIX))));
    }
    v.extend(["/usr/bin/ffmpeg", "/usr/local/bin/ffmpeg", "/opt/homebrew/bin/ffmpeg"].map(PathBuf::from));
    let mut seen = std::collections::HashSet::new();
    v.retain(|p| p.is_file() && seen.insert(std::fs::canonicalize(p).unwrap_or_else(|_| p.clone())));
    v
}

/// Whether `ffmpeg` lists `codec` (`ffmpeg -encoders`) and can open it here (a two-frame test encode: a listed NVENC
/// without an NVIDIA GPU fails).
fn hw_works(ffmpeg: &Path, codec: &str) -> bool {
    let g = crate::lifecycle::global();
    let listed = crate::lifecycle::output(crate::childenv::command(ffmpeg).args(["-hide_banner", "-encoders"]), "ffmpeg -encoders", g)
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).split_whitespace().any(|w| w == codec));
    let vf = format!("format=yuv420p{}", hw_upload_filter(codec));
    listed
        && crate::lifecycle::output(
            crate::childenv::command(ffmpeg)
                .args(hw_global_args(codec))
                .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-f", "lavfi", "-i", "color=c=black:s=256x256:r=30"])
                .args(["-frames:v", "2", "-vf", &vf, "-c:v", codec, "-f", "null", "-"]),
            "ffmpeg hardware encoder probe",
            g,
        )
        .is_ok_and(|o| o.status.success())
}

/// `--encoder`: `libx264` (the default), `auto` (the first hardware encoder that works here), or `nvenc`, `vaapi`,
/// `qsv`, `videotoolbox`. A hardware encoder that is missing or does not fit the preset (only H.264 4:2:0 does) falls back
/// to libx264; the second value says why.
pub fn pick_encoder(choice: &str, preset: &OutputPreset) -> Result<(Option<HwEncoder>, Option<String>)> {
    let wanted: Vec<&(&str, &str)> = match choice {
        "libx264" => return Ok((None, None)),
        "auto" => HW_ENCODERS.iter().collect(),
        c => HW_ENCODERS.iter().filter(|(n, _)| *n == c).collect(),
    };
    ensure!(!wanted.is_empty(), "E_ENCODER: --encoder is libx264, auto, nvenc, vaapi, qsv or videotoolbox, not {choice:?}");
    if !(preset.codec == "h264" && preset.pix_fmt == "yuv420p") {
        let why = format!("preset '{}' is {} {}; hardware encoders cover H.264 yuv420p only", preset.name, preset.codec, preset.pix_fmt);
        return Ok((None, Some(why)));
    }
    let bins = hw_ffmpegs();
    for (_, codec) in &wanted {
        if let Some(ffmpeg) = bins.iter().find(|b| hw_works(b, codec)) {
            return Ok((Some(HwEncoder { codec, ffmpeg: ffmpeg.clone() }), None));
        }
    }
    let names: Vec<&str> = wanted.iter().map(|(_, c)| *c).collect();
    Ok((None, Some(format!("no FFmpeg here can encode with {} (set MOSIO_HW_FFMPEG to one that can)", names.join(" or ")))))
}

/// `output.<preset>.audio`. Defaults: AAC 192 kbit/s (Opus 160 for WebM, PCM for MOV), 48 kHz stereo, loudness
/// measured and reported, samples unchanged.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioSpec {
    pub bitrate_kbps: Option<u32>,
    pub loudness: Loudness,
}

/// EBU R128 loudness: `normalize` (the default) brings the mix to `target_lufs` (-14) with a true-peak limit (-1 dBTP) in
/// two passes; `measure` (the opt-out) only reports it.
#[derive(Debug, Clone, PartialEq)]
pub struct Loudness {
    pub mode: String,
    pub target_lufs: f64,
    pub true_peak_dbtp: f64,
    pub lra_max: f64,
}

/// libx264 parameters of every software H.264 encode: closed GOPs, and aq-mode 3 (more bits to dark and flat areas,
/// where blocking shows): about 6 % smaller at the same VMAF than the default aq-mode 1 on motion graphics over photos.
/// The x264 preset of an output preset that names none. `faster` instead of `medium` (10 s of motion graphics over a photo,
/// crf 18, VMAF against the lossless capture): 2x less x264 CPU, a smaller file (4.6 MB against 5.1), VMAF 97.0 against 97.1;
/// 38 s with transitions on 6 vCPU: 57 s against 64 s. On flat graphics `faster` is about 8 % larger than `medium`.
pub const DEFAULT_X264_PRESET: &str = "faster";

/// Closed GOPs (segments join by stream copy), and `sync-lookahead=0`: with x264's own lookahead thread
/// (`-threads 2` turns it on) the frame types it picks depend on thread timing, so the same frames encoded twice on a
/// busy machine could give different bytes (5 of 24 parallel 1080x1920 encodes differed). Without it 48 of 48 were
/// identical, and equal to what an idle machine wrote before, at the same speed.
const X264_PARAMS: &str = "open-gop=0:sync-lookahead=0";

/// x264 presets from fastest to slowest.
const X264_SPEEDS: [&str; 10] = ["ultrafast", "superfast", "veryfast", "faster", "fast", "medium", "slow", "slower", "veryslow", "placebo"];

/// The x264 preset of a `--quality fast` draft.
const DRAFT_X264: &str = "veryfast";

/// The pixel formats an output preset may name. `pix_fmt` is written into an FFmpeg filtergraph (`format=...`), so a
/// project (which may come from anyone) can only pick one of these names, never free text.
pub const PIX_FMTS: [&str; 11] = [
    "yuv420p",
    "yuv422p",
    "yuv444p",
    "yuv420p10le",
    "yuv422p10le",
    "yuv444p10le",
    "yuv444p12le",
    "yuva420p",
    "yuva444p10le",
    "yuva444p12le",
    "nv12",
];

/// What is wrong with the strings of one `output.<preset>` entry, if anything: `pix_fmt` must be one of [`PIX_FMTS`]
/// and `preset` one of the x264 presets. `mosio check` reports it (`E_OUTPUT_FORMAT`) and no encode starts with it.
pub fn preset_field_error(o: &Value) -> Option<String> {
    if let Some(v) = o.get("pix_fmt").filter(|v| !v.is_null()) {
        match v.as_str() {
            Some(f) if PIX_FMTS.contains(&f) => {}
            _ => return Some(format!("pix_fmt {v} is not a supported pixel format (use one of: {})", PIX_FMTS.join(", "))),
        }
    }
    if let Some(v) = o.get("preset").filter(|v| !v.is_null()) {
        match v.as_str() {
            Some(p) if X264_SPEEDS.contains(&p) => {}
            _ => return Some(format!("preset {v} is not an x264 preset (use one of: {})", X264_SPEEDS.join(", "))),
        }
    }
    None
}

impl OutputPreset {
    pub fn from_project(output: &std::collections::BTreeMap<String, Value>, name: &str, fps: u32) -> Result<OutputPreset> {
        let mut o = output.get(name).cloned().unwrap_or(Value::Null);
        // `draft`: a fast preview at half the size (a quarter of the pixels, so about a third of the capture time) with
        // a quicker, lighter encode, unless the project defines its own `draft`
        let builtin_draft = o.is_null() && name == DRAFT;
        if builtin_draft {
            o = serde_json::json!({ "scale": 0.5, "crf": 23 });
        }
        if o.is_null() && name != "default" {
            bail!("E_PRESET: output preset '{name}' not found in mosio.json");
        }
        if let Some(why) = preset_field_error(&o) {
            bail!("E_OUTPUT_FORMAT: output preset '{name}': {why}");
        }
        let codec = o["codec"].as_str().unwrap_or("h264").to_string();
        let pix_default = match codec.as_str() {
            "prores_ks" => "yuva444p10le",
            "libvpx-vp9" => "yuva420p",
            _ => "yuv420p",
        };
        Ok(OutputPreset {
            name: name.into(),
            crf: o["crf"].as_u64().unwrap_or(18) as u32,
            // a draft is encoded as fast as x264 goes, also where the project's own `draft` names a slower preset
            preset: match o["preset"].as_str() {
                _ if name == DRAFT && codec == "h264" => X264_SPEEDS[0],
                named => named.unwrap_or(DEFAULT_X264_PRESET),
            }
            .to_string(),
            pix_fmt: o["pix_fmt"].as_str().unwrap_or(pix_default).to_string(),
            gop_frames: o["gop_frames"].as_u64().unwrap_or(2 * fps as u64) as u32,
            scale: o["scale"].as_f64().unwrap_or(1.0),
            threads: o["threads"].as_u64().unwrap_or(2) as u32,
            builtin_draft,
            hw: None,
            fast: false,
            codec,
            audio: AudioSpec {
                bitrate_kbps: o["audio"]["bitrate_kbps"].as_u64().map(|b| b as u32),
                loudness: Loudness {
                    mode: o["audio"]["loudness"]["mode"].as_str().unwrap_or("normalize").to_string(),
                    target_lufs: o["audio"]["loudness"]["target_lufs"].as_f64().unwrap_or(-14.0),
                    true_peak_dbtp: o["audio"]["loudness"]["true_peak_dbtp"].as_f64().unwrap_or(-1.0),
                    lra_max: o["audio"]["loudness"]["lra_max"].as_f64().unwrap_or(11.0),
                },
            },
        })
    }

    pub fn container(&self) -> &'static str {
        match self.codec.as_str() {
            "prores_ks" => "mov",
            "libvpx-vp9" => "webm",
            _ => "mp4",
        }
    }

    /// `--quality fast` (the draft): an h264 preset slower than [`DRAFT_X264`] is replaced by it, crf unchanged; a
    /// faster one stays. Measured on a 690 frame 1080x1920 hybrid project: the encode drops from ~42 to ~13 CPU-s
    /// against `medium`, at VMAF 97.1 against the `medium` output.
    pub fn speed_up_for_draft(&mut self) {
        let speed = |p: &str| X264_SPEEDS.iter().position(|x| *x == p);
        if self.codec == "h264" && speed(&self.preset).zip(speed(DRAFT_X264)).is_some_and(|(have, want)| have > want) {
            self.preset = DRAFT_X264.into();
        }
    }

    /// `mosio render --fast`: the conversion to YUV without swscale's exact rounding (`accurate_rnd` keeps it on the
    /// C code; without it the SIMD code runs), and an h264 preset slower than [`DRAFT_X264`] replaced by it, as a
    /// draft does. Measured on 1080x1920: the JPEG conversion drops from ~37 to ~17 ms CPU per frame at PSNR 42.7 dB
    /// and SSIM 0.995 against the exact one; x264 `veryfast` takes ~40 % less CPU than `faster`, 9 % smaller, at
    /// 46.1 dB against 47.7 to the source. The capture is unchanged.
    pub fn make_fast(&mut self) {
        self.fast = true;
        self.speed_up_for_draft();
    }

    /// Canonical string of everything that changes encoded bytes (goes into segment keys).
    pub fn key(&self) -> String {
        let mut k =
            format!("{}|crf{}|{}|{}|g{}|t{}|bt709-tv", self.codec, self.crf, self.preset, self.pix_fmt, self.gop_frames, self.threads);
        if self.fast {
            k.push_str("|fast");
        }
        if let Some(h) = &self.hw {
            k.push_str(&format!("|enc={}", h.codec));
        }
        k
    }

    /// Re-encode `input` (video and any audio, the audio copied) with `vf` (libass filters) and this preset's encoder
    /// arguments, to `out`. For burning captions into a joined render.
    pub fn burn_cmd(&self, input: &Path, vf: &str, out: &Path) -> Command {
        let mut cmd = self.encoder_ffmpeg();
        cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i"])
            .arg(input)
            .args(self.encode_args(&format!("{vf},{}", self.setparams())))
            .args(["-c:a", "copy", "-fflags", "+bitexact", "-flags:v", "+bitexact", "-map_metadata", "-1"]);
        if self.container() == "mp4" {
            cmd.args(["-movflags", "+faststart"]);
        }
        cmd.arg(out);
        cmd
    }

    /// The FFmpeg that encodes: the hardware encoder's, else Mosio's own.
    fn encoder_ffmpeg(&self) -> Command {
        let mut c = crate::childenv::command(self.hw.as_ref().map_or(Path::new("ffmpeg"), |h| h.ffmpeg.as_path()));
        if let Some(h) = &self.hw {
            c.args(hw_global_args(h.codec));
        }
        c
    }

    /// swscale flags of the conversion to YUV: exact rounding (C code, bit-exact everywhere), or with `--fast` the
    /// SIMD code (still `bitexact`, so one machine repeats its bytes).
    fn sws_flags(&self) -> &'static str {
        if self.fast { "bicubic+bitexact" } else { "accurate_rnd+full_chroma_int+bitexact" }
    }

    fn range(&self) -> &'static str {
        if self.pix_fmt.starts_with("yuva444") { "pc" } else { "tv" }
    }

    /// The colour tags every encode path sets on its frames.
    fn setparams(&self) -> String {
        format!("setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range={}", self.range())
    }

    /// RGBA to the output pixel format, bit-exact (unless `--fast`). Everything the encoded bytes depend on besides the codec.
    fn convert_filter(&self) -> String {
        format!(
            "scale=out_color_matrix=bt709:out_range={}:flags={},format={},{}",
            self.range(),
            self.sws_flags(),
            self.pix_fmt,
            self.setparams()
        )
    }

    /// JPEG (JFIF: BT.601, full range, 4:2:0) to the output pixel format. Chromium's JPEG is already 4:2:0, so for the
    /// 8-bit 4:2:0 limited-range output this is one matrix and range change per sample: the `colorspace` filter does it
    /// directly in integer arithmetic. Its C and SIMD code give the same bytes (checked with `-cpuflags 0` and with 1
    /// and 3 filter threads), so the output stays the same on every machine. swscale has no YUV to YUV path between two
    /// matrices: it cascades through 16-bit RGB at full size, the single largest cost of a render (19 against 3 ms per
    /// 1080x1920 frame; 57.7 against 57.2 dB to the lossless RGB route on Chromium's own q95 JPEGs, where swscale
    /// without exact rounding gives 49.0 dB). Every other output format keeps the swscale route, whose matrices are
    /// named because swscale does not guess them for a YUV to YUV conversion.
    fn jpeg_convert_filter(&self) -> String {
        if self.pix_fmt == "yuv420p" && self.range() == "tv" {
            return format!(
                "colorspace=ispace=bt470bg:irange=pc:iprimaries=bt709:itrc=bt709:space=bt709:range=tv:primaries=bt709:trc=bt709:format=yuv420p,{}",
                self.setparams()
            );
        }
        format!(
            "scale=in_color_matrix=bt601:in_range=pc:out_color_matrix=bt709:out_range={}:flags={},format={},{}",
            self.range(),
            self.sws_flags(),
            self.pix_fmt,
            self.setparams()
        )
    }

    /// The size of the video made from frames of `width` x `height`: theirs, with an odd side one pixel longer for every
    /// pixel format but the 4:4:4 ones (the others halve their chroma planes, so no encoder takes an odd side). The
    /// half-size draft of a 1080x1350 project has frames of 540x675 and is a video of 540x676.
    pub fn video_size(&self, width: u32, height: u32) -> (u32, u32) {
        if self.pix_fmt.contains("444") { (width, height) } else { (width.next_multiple_of(2), height.next_multiple_of(2)) }
    }

    /// Whether frames can be converted once and repeated: libx264 on 8-bit 4:2:0, the default and the cached case.
    /// `MOSIO_ENCODE=single` forces the single FFmpeg path (A/B measurement, bisecting).
    pub fn splits(&self) -> bool {
        self.pix_fmt == "yuv420p"
            && !matches!(self.codec.as_str(), "prores_ks" | "libvpx-vp9")
            && !matches!(std::env::var("MOSIO_ENCODE").as_deref(), Ok("single"))
    }

    fn video_args(&self) -> Vec<String> {
        self.encode_args(&self.convert_filter())
    }

    /// `-vf <vf>` and the codec, thread and colour arguments.
    fn encode_args(&self, vf: &str) -> Vec<String> {
        let range = self.range();
        let up = self.hw.as_ref().map_or("", |h| hw_upload_filter(h.codec));
        let mut a: Vec<String> = vec!["-vf".into(), format!("{vf}{up}")];
        match self.codec.as_str() {
            "prores_ks" => a.extend(["-c:v", "prores_ks", "-profile:v", "4444", "-vendor", "apl0"].map(String::from)),
            "libvpx-vp9" => a.extend(
                [
                    "-c:v",
                    "libvpx-vp9",
                    "-b:v",
                    "0",
                    "-crf",
                    &self.crf.to_string(),
                    "-row-mt",
                    "0",
                    "-auto-alt-ref",
                    "0",
                    "-g",
                    &self.gop_frames.to_string(),
                ]
                .map(String::from),
            ),
            _ if self.hw.is_some() => {
                let (codec, g) = (self.hw.as_ref().map_or("", |h| h.codec), self.gop_frames.to_string());
                a.extend(["-c:v", codec, "-g", &g, "-bf", "0"].map(String::from));
                // the preset's crf as each encoder's constant-quality knob; every segment starts with a key frame
                let q = self.crf.to_string();
                match codec {
                    // --fast: cq = crf + 8 with spatial AQ writes the size of x264 `veryfast` at that crf, at a
                    // slightly higher PSNR (1080x1920, crf 18: 1.03 MB / 47.0 dB against 1.05 MB / 46.1); cq = crf
                    // wrote 2 to 5 times the bytes
                    "h264_nvenc" if self.fast => a.extend(
                        [
                            "-preset",
                            "p4",
                            "-rc",
                            "vbr",
                            "-cq",
                            &(self.crf + 8).to_string(),
                            "-spatial-aq",
                            "1",
                            "-b:v",
                            "0",
                            "-forced-idr",
                            "1",
                        ]
                        .map(String::from),
                    ),
                    "h264_nvenc" => a.extend(["-preset", "p4", "-rc", "vbr", "-cq", &q, "-b:v", "0", "-forced-idr", "1"].map(String::from)),
                    "h264_qsv" => a.extend(["-global_quality", &q, "-look_ahead", "0"].map(String::from)),
                    "h264_vaapi" => a.extend(["-rc_mode", "CQP", "-qp", &q].map(String::from)),
                    _ => a.extend(["-q:v", &(100u32.saturating_sub(self.crf * 2)).to_string()].map(String::from)),
                }
            }
            _ => a.extend(
                [
                    "-c:v",
                    "libx264",
                    "-preset",
                    &self.preset,
                    "-crf",
                    &self.crf.to_string(),
                    "-g",
                    &self.gop_frames.to_string(),
                    "-x264-params",
                    X264_PARAMS,
                ]
                .map(String::from),
            ),
        }
        a.extend(
            [
                "-threads",
                &self.threads.to_string(),
                "-color_primaries",
                "bt709",
                "-color_trc",
                "bt709",
                "-colorspace",
                "bt709",
                "-color_range",
                range,
            ]
            .map(String::from),
        );
        a
    }
}

/// The first stage of a split encode: RGBA to YUV 4:2:0 in one FFmpeg, then the repeats and the encoder in another.
struct Convert {
    child: Child,
    /// `true` = read the next converted frame from the converter and encode it, `false` = encode the last one again
    tx: Option<std::sync::mpsc::Sender<bool>>,
    relay: Option<std::thread::JoinHandle<std::io::Result<()>>>,
}

/// An RGBA frame of `from` with its last column and its last row repeated up to `to`: every pixel of the frame stays
/// where it is and as it is, which a frame scaled to the size would not.
fn pad_rgba(rgba: &[u8], from: (u32, u32), to: (u32, u32)) -> Vec<u8> {
    let (w, h, pw, ph) = (from.0 as usize, from.1 as usize, to.0 as usize, to.1 as usize);
    let mut out = Vec::with_capacity(pw * ph * 4);
    for y in 0..ph {
        let row = &rgba[y.min(h - 1) * w * 4..][..w * 4];
        out.extend_from_slice(row);
        for _ in w..pw {
            out.extend_from_slice(&row[(w - 1) * 4..]);
        }
    }
    out
}

/// Size of one yuv420p frame (chroma planes round up).
fn yuv420_bytes(w: u32, h: u32) -> usize {
    let (w, h) = (u64::from(w), u64::from(h));
    (w * h + 2 * w.div_ceil(2) * h.div_ceil(2)) as usize
}

pub struct SegmentEncoder {
    /// the encoder (the only FFmpeg of a single-stage encode)
    child: Child,
    finished: bool,
    token: CancelToken,
    /// where RGBA frames go: the encoder's input, or the converter's
    stdin: Option<ChildStdin>,
    conv: Option<Convert>,
    pub out: PathBuf,
    frame_bytes: usize,
    /// the size of the frames written and that of the video, where they differ ([`OutputPreset::video_size`])
    pad: Option<((u32, u32), (u32, u32))>,
    pub frames: u64,
}

impl SegmentEncoder {
    /// Start FFmpeg for one segment; `token` cancels writes and the final wait. Spawn, use and drop the encoder on one
    /// thread (PDEATHSIG follows the spawning thread).
    ///
    /// For libx264 on yuv420p the work is split over two FFmpeg processes joined by a relay thread: the first converts
    /// each distinct frame to YUV, the second encodes. A frame that is the same as the previous one ([`repeat`]) is
    /// not converted or sent again, only handed to the encoder again. The encoder receives exactly the frames the
    /// single-process chain would have produced (same conversion, same colour tags), so the bytes are identical.
    ///
    /// The frames written are `width` x `height`; the video is [`OutputPreset::video_size`] of that, and a frame with
    /// an odd side reaches FFmpeg with its last column or row repeated.
    pub fn start(out: &Path, width: u32, height: u32, fps: u32, preset: &OutputPreset, token: CancelToken) -> Result<SegmentEncoder> {
        Self::start_input(out, width, height, fps, preset, token, false)
    }

    /// [`start`](Self::start) fed JPEG images ([`write_jpeg`](Self::write_jpeg)): the converter's FFmpeg decodes them
    /// (`image2pipe`, mjpeg) and converts straight to YUV, so the host never decodes a frame. Needs
    /// [`OutputPreset::splits`] (the other presets are fed decoded RGBA).
    pub fn start_jpeg(out: &Path, width: u32, height: u32, fps: u32, preset: &OutputPreset, token: CancelToken) -> Result<SegmentEncoder> {
        ensure!(preset.splits(), "E_PRESET: jpeg input needs libx264 on yuv420p");
        Self::start_input(out, width, height, fps, preset, token, true)
    }

    fn start_input(
        out: &Path,
        width: u32,
        height: u32,
        fps: u32,
        preset: &OutputPreset,
        token: CancelToken,
        jpeg: bool,
    ) -> Result<SegmentEncoder> {
        ensure!(width > 0 && height > 0, "E_ENCODE: a video of {width}x{height}");
        let video = preset.video_size(width, height);
        let pad = (video != (width, height)).then_some(((width, height), video));
        // (an image goes to FFmpeg as it is: `export::jpeg_direct` sends none of an odd size)
        ensure!(!jpeg || pad.is_none(), "E_INTERNAL: jpeg input of the odd size {width}x{height}");
        let (width, height) = video;
        let size = format!("{width}x{height}");
        let frame_bytes = pad.map_or(video, |(from, _)| from);
        let frame_bytes = (u64::from(frame_bytes.0) * u64::from(frame_bytes.1) * 4) as usize;
        let tail = |cmd: &mut Command| {
            cmd.args(["-an", "-fflags", "+bitexact", "-flags:v", "+bitexact", "-map_metadata", "-1", "-f", preset.container()]).arg(out);
        };
        if !preset.splits() {
            let mut cmd = preset.encoder_ffmpeg();
            cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-f", "rawvideo", "-pix_fmt", "rgba"])
                .args(["-s", &size, "-framerate", &fps.to_string(), "-i", "pipe:0"])
                .args(preset.video_args());
            tail(&mut cmd);
            cmd.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
            crate::lifecycle::harden(&mut cmd);
            let mut child = cmd.spawn().context("spawning ffmpeg")?;
            let stdin = child.stdin.take();
            return Ok(SegmentEncoder {
                child,
                finished: false,
                token,
                stdin,
                conv: None,
                out: out.to_path_buf(),
                frame_bytes,
                pad,
                frames: 0,
            });
        }
        // `-filter_threads 2`: swscale converts in two slices; with `bitexact` the bytes do not depend on the slicing
        // (same framemd5), only the conversion time does (~10 → ~7 ms per 1080×1920 frame).
        let mut c1 = crate::childenv::command("ffmpeg");
        // two filter threads for the RGBA conversion; one for JPEG input, where the converter also decodes and two threads
        // cost 40% more CPU for 17% less time (measured on 1080x1920: 14.1 s CPU in 5.5 s against 10.1 s CPU in 6.6 s per 300 frames)
        c1.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-filter_threads", if jpeg { "1" } else { "2" }]);
        if jpeg {
            c1.args([
                "-f",
                "image2pipe",
                "-c:v",
                "mjpeg",
                "-framerate",
                &fps.to_string(),
                "-i",
                "pipe:0",
                "-vf",
                &preset.jpeg_convert_filter(),
            ]);
        } else {
            c1.args(["-f", "rawvideo", "-pix_fmt", "rgba", "-s", &size, "-framerate", &fps.to_string(), "-i", "pipe:0"])
                .args(["-vf", &preset.convert_filter()]);
        }
        c1.args(["-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "yuv420p", "pipe:1"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        crate::lifecycle::harden(&mut c1);
        let mut conv = c1.spawn().context("spawning ffmpeg")?;
        let (stdin, from_conv) = (conv.stdin.take(), conv.stdout.take().context("converter without output")?);
        let mut c2 = preset.encoder_ffmpeg();
        c2.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-f", "rawvideo", "-pix_fmt", "yuv420p"])
            .args(["-s", &size, "-framerate", &fps.to_string(), "-i", "pipe:0"])
            .args(preset.encode_args(&preset.setparams()));
        tail(&mut c2);
        c2.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
        crate::lifecycle::harden(&mut c2);
        let mut child = match c2.spawn().context("spawning ffmpeg") {
            Ok(c) => c,
            Err(e) => {
                let _ = conv.kill();
                let _ = conv.wait();
                return Err(e);
            }
        };
        let to_enc = child.stdin.take().context("encoder without input")?;
        let (tx, rx) = std::sync::mpsc::channel::<bool>();
        let yuv_bytes = yuv420_bytes(width, height);
        let relay = std::thread::spawn(move || {
            use std::io::Read;
            let (mut from, mut to) = (from_conv, to_enc);
            let mut last = vec![0u8; yuv_bytes];
            for fresh in rx {
                if fresh {
                    from.read_exact(&mut last)?;
                }
                to.write_all(&last)?;
            }
            Ok(())
        });
        Ok(SegmentEncoder {
            child,
            finished: false,
            token,
            stdin,
            conv: Some(Convert { child: conv, tx: Some(tx), relay: Some(relay) }),
            out: out.to_path_buf(),
            frame_bytes,
            pad,
            frames: 0,
        })
    }

    /// An encoder fed planar yuv420p frames directly (the fast hybrid path composes in YUV): the encoding half of
    /// [`start`](Self::start) with the same arguments, so its segments join the others by stream copy. Needs
    /// [`OutputPreset::splits`]. [`write`](Self::write) takes `width*height*3/2` bytes.
    pub fn start_yuv(out: &Path, width: u32, height: u32, fps: u32, preset: &OutputPreset, token: CancelToken) -> Result<SegmentEncoder> {
        ensure!(preset.splits(), "E_PRESET: yuv input needs libx264 on yuv420p");
        let size = format!("{width}x{height}");
        let mut c2 = preset.encoder_ffmpeg();
        c2.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-f", "rawvideo", "-pix_fmt", "yuv420p"])
            .args(["-s", &size, "-framerate", &fps.to_string(), "-i", "pipe:0"])
            .args(preset.encode_args(&preset.setparams()));
        c2.args(["-an", "-fflags", "+bitexact", "-flags:v", "+bitexact", "-map_metadata", "-1", "-f", preset.container()]).arg(out);
        c2.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
        crate::lifecycle::harden(&mut c2);
        let mut child = c2.spawn().context("spawning ffmpeg")?;
        let stdin = child.stdin.take();
        Ok(SegmentEncoder {
            child,
            finished: false,
            token,
            stdin,
            conv: None,
            out: out.to_path_buf(),
            frame_bytes: yuv420_bytes(width, height),
            pad: None,
            frames: 0,
        })
    }

    fn announce(&mut self, fresh: bool) -> Result<()> {
        if let Some(tx) = self.conv.as_ref().and_then(|c| c.tx.as_ref()) {
            tx.send(fresh).map_err(|_| anyhow::anyhow!("E_ENCODE: ffmpeg closed its input"))?;
        }
        Ok(())
    }

    pub fn write(&mut self, rgba: &[u8]) -> Result<()> {
        ensure!(rgba.len() == self.frame_bytes, "frame size {} != {}", rgba.len(), self.frame_bytes);
        match self.pad {
            Some((from, to)) => self.write_bytes(&pad_rgba(rgba, from, to)),
            None => self.write_bytes(rgba),
        }
    }

    /// One JPEG image for an encoder made by [`start_jpeg`](Self::start_jpeg).
    pub fn write_jpeg(&mut self, jpeg: &[u8]) -> Result<()> {
        self.write_bytes(jpeg)
    }

    fn write_bytes(&mut self, rgba: &[u8]) -> Result<()> {
        crate::lifecycle::checkpoint(&self.token, "encode")?;
        self.announce(true)?;
        let stdin = self.stdin.as_mut().context("encoder already finished")?;
        // 1 MiB slices: a cancel is seen between slices even if FFmpeg stalls on a full pipe for a while
        for chunk in rgba.chunks(1 << 20) {
            self.token.check("encode")?;
            stdin.write_all(chunk).context("E_ENCODE: ffmpeg closed its input")?;
        }
        self.frames += 1;
        Ok(())
    }

    /// Encode the previous frame again (a held frame). Needs a frame written before.
    pub fn repeat(&mut self) -> Result<()> {
        ensure!(self.frames > 0, "repeat before the first frame");
        crate::lifecycle::checkpoint(&self.token, "encode")?;
        if self.conv.is_none() {
            bail!("E_INTERNAL: repeat on a single-stage encoder");
        }
        self.announce(false)?;
        self.frames += 1;
        Ok(())
    }

    /// Whether [`repeat`] is available (the encode is split).
    pub fn can_repeat(&self) -> bool {
        self.conv.is_some()
    }

    /// Close the input and wait for FFmpeg; cancellable (the drop guard then kills it and removes the file).
    pub fn finish(mut self) -> Result<PathBuf> {
        use std::io::Read;
        drop(self.stdin.take());
        if let Some(c) = self.conv.as_mut() {
            drop(c.tx.take());
        }
        let status = loop {
            if let Some(st) = self.child.try_wait()? {
                break st;
            }
            self.token.check("encoder finish")?;
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        let mut err = String::new();
        if let Some(mut e) = self.child.stderr.take() {
            let _ = e.read_to_string(&mut err);
        }
        if let Some(mut c) = self.conv.take() {
            // the converter has seen end of input and the relay has drained it: both end on their own
            let cs = c.child.wait()?;
            let mut cerr = String::new();
            if let Some(mut e) = c.child.stderr.take() {
                let _ = e.read_to_string(&mut cerr);
            }
            let relay = c.relay.take().map(|h| h.join());
            if !cs.success() {
                bail!("E_ENCODE: ffmpeg (convert) failed: {}", cerr.trim());
            }
            if !status.success() {
                bail!("E_ENCODE: ffmpeg failed: {}", err.trim());
            }
            if let Some(Ok(Err(e))) = relay {
                bail!("E_ENCODE: ffmpeg pipe failed: {e}");
            }
        } else if !status.success() {
            bail!("E_ENCODE: ffmpeg failed: {}", err.trim());
        }
        self.finished = true;
        Ok(self.out.clone())
    }
}

impl Drop for SegmentEncoder {
    fn drop(&mut self) {
        if !self.finished {
            // error or cancel: never let FFmpeg finish a partial segment, never leave the partial file
            let _ = self.child.kill();
            let _ = self.child.wait();
            if let Some(mut c) = self.conv.take() {
                let _ = c.child.kill();
                let _ = c.child.wait();
                drop(c.tx.take());
                if let Some(h) = c.relay.take() {
                    let _ = h.join();
                }
            }
            let _ = std::fs::remove_file(&self.out);
        }
    }
}

pub struct AudioInput {
    pub path: PathBuf,
    pub start_frame: u32,
    pub gain_db: f64,
}

/// Mix all audio tracks to 48 kHz s16 stereo PCM of exactly `total_frames / fps` seconds.
/// Returns the WAV path and the BLAKE3 of its PCM (part of the oracle).
pub fn mix_audio(inputs: &[AudioInput], fps: u32, total_frames: u64, out: &Path, token: &CancelToken) -> Result<Option<(PathBuf, String)>> {
    if inputs.is_empty() {
        return Ok(None);
    }
    let samples = total_frames * 48000 / fps as u64;
    let mut cmd = crate::childenv::command("ffmpeg");
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"]);
    let mut fc = String::new();
    for (i, a) in inputs.iter().enumerate() {
        // project audio is untrusted: no playlists, only the local-file protocol and the allowlisted demuxers
        cmd.args(crate::ffjob::untrusted_input(&a.path)?).arg("-i").arg(&a.path);
        let delay = a.start_frame as u64 * 48000 / fps as u64;
        fc.push_str(&format!(
            "[{i}:a]aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo,volume={}dB,adelay=delays={delay}S:all=1[a{i}];",
            a.gain_db
        ));
    }
    for i in 0..inputs.len() {
        fc.push_str(&format!("[a{i}]"));
    }
    fc.push_str(&format!(
        "amix=inputs={}:normalize=0:duration=longest,apad,atrim=end_sample={samples},aformat=sample_fmts=s16[out]",
        inputs.len()
    ));
    cmd.args([
        "-filter_complex",
        &fc,
        "-map",
        "[out]",
        "-c:a",
        "pcm_s16le",
        "-fflags",
        "+bitexact",
        "-flags:a",
        "+bitexact",
        "-map_metadata",
        "-1",
    ])
    .arg(out);
    let o = crate::lifecycle::output(&mut cmd, "ffmpeg audio mix", token)?;
    if !o.status.success() {
        bail!("E_AUDIO: {}", String::from_utf8_lossy(&o.stderr).trim());
    }
    // PCM hash = hash of the data chunk (decode to raw s16le to be header-independent)
    let pcm = crate::lifecycle::output(
        crate::childenv::command("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-i"])
            .arg(out)
            .args(["-f", "s16le", "-ac", "2", "-ar", "48000", "-"]),
        "ffmpeg audio hash",
        token,
    )?;
    ensure!(pcm.status.success(), "E_AUDIO: decode for hashing failed");
    ensure!(pcm.stdout.len() as u64 == samples * 4, "E_AUDIO: mixed {} samples, expected {samples}", pcm.stdout.len() / 4);
    Ok(Some((out.to_path_buf(), blake3::hash(&pcm.stdout).to_hex().to_string())))
}

/// The oracle's PCM hash of a WAV file: BLAKE3 of its samples decoded to raw s16le stereo at 48 kHz.
pub fn pcm_hash(wav: &Path, token: &CancelToken) -> Result<String> {
    let pcm = crate::lifecycle::output(
        crate::childenv::command("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-i"])
            .arg(wav)
            .args(["-f", "s16le", "-ac", "2", "-ar", "48000", "-"]),
        "ffmpeg audio hash",
        token,
    )?;
    ensure!(pcm.status.success(), "E_AUDIO: decode for hashing failed");
    Ok(blake3::hash(&pcm.stdout).to_hex().to_string())
}

/// EBU R128 measurement of a mix: integrated loudness (LUFS), loudness range (LU), true peak (dBTP; `None` when the
/// mix is silent).
pub fn measure_loudness(wav: &Path, token: &CancelToken) -> Result<Value> {
    let o = crate::lifecycle::output(
        crate::childenv::command("ffmpeg").args(["-hide_banner", "-nostats", "-nostdin", "-i"]).arg(wav).args([
            "-af",
            "ebur128=peak=true",
            "-f",
            "null",
            "-",
        ]),
        "ffmpeg loudness measure",
        token,
    )?;
    ensure!(o.status.success(), "E_AUDIO: loudness measurement failed");
    let err = String::from_utf8_lossy(&o.stderr);
    // the summary comes last; take the last value of each field
    let field = |re: &str| -> Option<f64> {
        let r = regex::Regex::new(re).expect("static regex");
        r.captures_iter(&err).last().and_then(|c| c[1].parse::<f64>().ok()).filter(|v| v.is_finite())
    };
    Ok(serde_json::json!({
        "standard": "ebu-r128",
        "integrated_lufs": field(r"I:\s+(-?[0-9.]+) LUFS"),
        "lra_lu": field(r"LRA:\s+(-?[0-9.]+) LU"),
        "true_peak_dbtp": field(r"Peak:\s+(-?[0-9.]+) dBFS"),
    }))
}

/// Headroom under the true-peak limit for a lossy audio codec. AAC and Opus reconstruct peaks a few tenths of a dB
/// above the PCM they were given (measured: a -1 dBTP mix came out at -0.6 to -0.9 dBTP after AAC 192k), so the
/// limiter aims this much lower and the delivered file stays under the limit. PCM (MOV) needs none.
pub const LOSSY_TP_HEADROOM_DB: f64 = 0.5;

/// Apply `spec` to a mixed WAV: always measure; with `normalize`, two-pass loudnorm (linear, so the sound is not
/// compressed) into a new WAV. `lossy`: the mix will be encoded with AAC or Opus, so the true-peak limit gets
/// [`LOSSY_TP_HEADROOM_DB`]. Returns the WAV to mux (the normalized one or `None`) and the report.
pub fn apply_loudness(wav: &Path, spec: &Loudness, lossy: bool, work: &Path, token: &CancelToken) -> Result<(Option<PathBuf>, Value)> {
    if spec.mode != "normalize" {
        // informational only: a measurement problem never fails a render that changes no samples
        return Ok(match measure_loudness(wav, token) {
            Ok(m) => (None, serde_json::json!({ "mode": "measure", "measured": m })),
            Err(e) if e.to_string().starts_with("E_CANCELLED") => return Err(e),
            Err(e) => {
                (None, serde_json::json!({ "mode": "measure", "measured": null, "warning": format!("W_LOUDNESS_UNMEASURED: {e:#}") }))
            }
        });
    }
    let before = measure_loudness(wav, token)?;
    if before["integrated_lufs"].as_f64().is_none_or(|i| i <= -70.0) {
        return Ok((None, serde_json::json!({ "mode": "normalize", "skipped": "the mix is silent", "measured": before })));
    }
    let headroom = if lossy { LOSSY_TP_HEADROOM_DB } else { 0.0 };
    let tp = (spec.true_peak_dbtp - headroom).max(-9.0);
    let target = format!("I={}:TP={tp}:LRA={}", spec.target_lufs, spec.lra_max);
    let pass1 = crate::lifecycle::output(
        crate::childenv::command("ffmpeg").args(["-hide_banner", "-nostats", "-nostdin", "-i"]).arg(wav).args([
            "-af",
            &format!("loudnorm={target}:print_format=json"),
            "-f",
            "null",
            "-",
        ]),
        "ffmpeg loudnorm analysis",
        token,
    )?;
    ensure!(pass1.status.success(), "E_AUDIO: loudnorm analysis failed");
    let err = String::from_utf8_lossy(&pass1.stderr);
    let js = err
        .rfind('{')
        .map(|a| &err[a..])
        .and_then(|t| t.find('}').map(|b| &t[..=b]))
        .context("E_AUDIO: loudnorm printed no measurement")?;
    let m: Value = serde_json::from_str(js).context("E_AUDIO: loudnorm measurement")?;
    let g = |k: &str| m[k].as_str().unwrap_or("0").to_string();
    // loudnorm accepts measured_I only in -99..0; a clipped mix can measure above 0 LUFS
    let input_i = g("input_i").parse::<f64>().map_or_else(|_| g("input_i"), |v| v.clamp(-99.0, 0.0).to_string());
    let out = work.join("audio.normalized.wav");
    let filter = format!(
        "loudnorm={target}:measured_I={}:measured_TP={}:measured_LRA={}:measured_thresh={}:offset={}:linear=true:print_format=json,aresample=48000",
        input_i,
        g("input_tp"),
        g("input_lra"),
        g("input_thresh"),
        g("target_offset")
    );
    let pass2 = crate::lifecycle::output(
        crate::childenv::command("ffmpeg")
            .args(["-hide_banner", "-nostats", "-nostdin", "-y", "-i"])
            .arg(wav)
            .args([
                "-af",
                &filter,
                "-c:a",
                "pcm_s16le",
                "-ar",
                "48000",
                "-ac",
                "2",
                "-fflags",
                "+bitexact",
                "-flags:a",
                "+bitexact",
                "-map_metadata",
                "-1",
            ])
            .arg(&out),
        "ffmpeg loudnorm",
        token,
    )?;
    let e2 = String::from_utf8_lossy(&pass2.stderr);
    ensure!(pass2.status.success(), "E_AUDIO: loudness normalisation failed: {}", e2.trim().lines().last().unwrap_or("ffmpeg error"));
    // loudnorm stays linear (gain only) when the target is reachable within the true-peak limit, otherwise it falls back
    // to dynamic mode; the report says which
    let kind = e2
        .rfind('{')
        .and_then(|a| e2[a..].find('}').map(|b| &e2[a..=a + b]))
        .and_then(|j| serde_json::from_str::<Value>(j).ok())
        .and_then(|v| v["normalization_type"].as_str().map(String::from));
    let after = measure_loudness(&out, token)?;
    Ok((
        Some(out),
        serde_json::json!({ "mode": "normalize", "target_lufs": spec.target_lufs, "true_peak_dbtp": spec.true_peak_dbtp,
        "lra_max": spec.lra_max, "codec_headroom_db": headroom, "normalization_type": kind, "measured": before, "normalized": after }),
    ))
}

/// True when the file starts like an ISO/QuickTime or Matroska container (what the segment encoder writes).
pub(crate) fn is_media_container(p: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 12];
    let n = std::fs::File::open(p).and_then(|mut f| f.read(&mut head)).unwrap_or(0);
    n >= 8 && (head[..4] == [0x1a, 0x45, 0xdf, 0xa3] || matches!(&head[4..8], b"ftyp" | b"moov" | b"mdat" | b"free" | b"skip" | b"wide"))
}

/// Encode a WAV mix once as the output's audio stream (the codec and bitrate `concat_mux` would use), in a file the
/// final mux copies from: AAC in `.m4a` for MP4, Opus in `.webm`, PCM in `.mov`.
pub fn encode_audio_track(wav: &Path, preset: &OutputPreset, work: &Path, token: &CancelToken) -> Result<PathBuf> {
    let mut cmd = crate::childenv::command("ffmpeg");
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i"]).arg(wav).args(["-map", "0:a"]);
    let ext = match preset.container() {
        "mov" => {
            cmd.args(["-c:a", "pcm_s16le"]);
            "mov"
        }
        "webm" => {
            cmd.args(["-c:a", "libopus", "-b:a"]).arg(format!("{}k", preset.audio.bitrate_kbps.unwrap_or(160)));
            "webm"
        }
        _ => {
            cmd.args(["-c:a", "aac", "-b:a"]).arg(format!("{}k", preset.audio.bitrate_kbps.unwrap_or(192)));
            "m4a"
        }
    };
    cmd.args(["-fflags", "+bitexact", "-flags:a", "+bitexact", "-map_metadata", "-1"]);
    let out = work.join(format!("audio-track.{ext}"));
    let o = crate::lifecycle::output(cmd.arg(&out), "ffmpeg audio encode", token)?;
    if !o.status.success() {
        bail!("E_AUDIO: {}", String::from_utf8_lossy(&o.stderr).trim());
    }
    Ok(out)
}

/// Concatenate segments by stream copy and mux the audio.
pub fn concat_mux(
    segments: &[PathBuf],
    audio: Option<&Path>,
    preset: &OutputPreset,
    out: &Path,
    work: &Path,
    token: &CancelToken,
) -> Result<()> {
    let list = work.join("concat.txt");
    let mut s = String::new();
    for p in segments {
        // cached segments live in a directory the project owns: only a real media container may be listed (a text
        // playlist or manifest would make the concat demuxer open other files or addresses)
        ensure!(is_media_container(p), "E_CACHE: cached segment {} is not a media container; clear .mosio/cache", p.display());
        let abs = crate::platform::canonicalize(p)?.display().to_string();
        ensure!(!abs.contains(['\n', '\r']), "E_PATH: segment path {abs:?} contains a line break");
        s.push_str(&format!("file '{}'\n", abs.replace('\'', "'\\''")));
    }
    std::fs::write(&list, s)?;
    let mut cmd = crate::childenv::command("ffmpeg");
    // `-safe 0` is needed for the absolute cache paths, so the demuxer is held to the local-file protocol and the
    // container formats Mosio writes
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-protocol_whitelist", "file", "-format_whitelist"])
        .arg(format!("concat,{}", crate::ffjob::FORMATS))
        .args(["-f", "concat", "-safe", "0", "-i"])
        .arg(&list);
    if let Some(a) = audio {
        cmd.arg("-i").arg(a).args(["-map", "0:v", "-map", "1:a"]);
        // an audio track already encoded for this output (`encode_audio_track`) is copied; a WAV mix is encoded here
        if is_media_container(a) {
            cmd.args(["-c:a", "copy"]);
        } else {
            match preset.container() {
                "mov" => cmd.args(["-c:a", "pcm_s16le"]),
                "webm" => cmd.args(["-c:a", "libopus", "-b:a"]).arg(format!("{}k", preset.audio.bitrate_kbps.unwrap_or(160))),
                _ => cmd.args(["-c:a", "aac", "-b:a"]).arg(format!("{}k", preset.audio.bitrate_kbps.unwrap_or(192))),
            };
        }
    }
    let range = if preset.pix_fmt.starts_with("yuva444") { "pc" } else { "tv" };
    cmd.args(["-c:v", "copy", "-fflags", "+bitexact", "-flags:a", "+bitexact", "-map_metadata", "-1"]);
    // stream copy does not carry all colour tags through the concat demuxer: state them again
    cmd.args(["-color_primaries", "bt709", "-color_trc", "bt709", "-colorspace", "bt709", "-color_range", range]);
    if preset.container() == "mp4" {
        cmd.args(["-movflags", "+faststart"]);
    }
    let o = crate::lifecycle::output(cmd.arg(out), "ffmpeg concat/mux", token)?;
    if !o.status.success() {
        bail!("E_MUX: {}", String::from_utf8_lossy(&o.stderr).trim());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pix_fmt_and_x264_preset_are_names_from_a_list() {
        let out = |o: Value| std::collections::BTreeMap::from([("default".to_string(), o)]);
        let pick = |o: Value| OutputPreset::from_project(&out(o), "default", 30);
        // anything else would be pasted into the filtergraph (`format=<pix_fmt>`) or the encoder arguments
        for bad in [
            serde_json::json!({ "pix_fmt": "yuv420p,metadata=mode=print:file=x.txt" }),
            serde_json::json!({ "pix_fmt": "yuv420p[x];[x]null" }),
            serde_json::json!({ "pix_fmt": "" }),
            serde_json::json!({ "pix_fmt": "YUV420P" }),
            serde_json::json!({ "pix_fmt": 420 }),
            serde_json::json!({ "preset": "fast:opts" }),
            serde_json::json!({ "preset": ["medium"] }),
        ] {
            let e = pick(bad.clone()).unwrap_err().to_string();
            assert!(e.starts_with("E_OUTPUT_FORMAT"), "{bad}: {e}");
        }
        for f in PIX_FMTS {
            let p = pick(serde_json::json!({ "pix_fmt": f })).unwrap();
            assert!(p.convert_filter().contains(&format!("format={f},")));
        }
        assert_eq!(pick(serde_json::json!({ "preset": "slow", "pix_fmt": null })).unwrap().preset, "slow");
    }

    #[test]
    fn a_draft_speeds_up_a_slower_x264_preset_only() {
        let base = OutputPreset::from_project(&Default::default(), "default", 30).unwrap();
        let run = |preset: &str, codec: &str| {
            let mut p = base.clone();
            (p.preset, p.codec) = (preset.into(), codec.into());
            p.speed_up_for_draft();
            (p.preset, p.crf)
        };
        assert_eq!(run("medium", "h264"), (DRAFT_X264.to_string(), base.crf));
        assert_eq!(run("ultrafast", "h264").0, "ultrafast");
        assert_eq!(run("medium", "prores_ks").0, "medium");
    }

    #[test]
    fn presets_pick_container_and_alpha_pixel_format_from_codec() {
        let out = std::collections::BTreeMap::from([("alpha".to_string(), serde_json::json!({ "codec": "prores_ks" }))]);
        let a = OutputPreset::from_project(&out, "alpha", 30).unwrap();
        assert_eq!((a.container(), a.pix_fmt.as_str()), ("mov", "yuva444p10le"));
        let d = OutputPreset::from_project(&out, "default", 30).unwrap();
        assert_eq!((d.container(), d.gop_frames), ("mp4", 60));
        assert!(OutputPreset::from_project(&out, "missing", 30).is_err());
    }

    #[test]
    fn draft_is_built_in_at_half_size_unless_the_project_defines_it() {
        let none = std::collections::BTreeMap::new();
        let d = OutputPreset::from_project(&none, "draft", 30).unwrap();
        assert!(d.builtin_draft);
        assert_eq!((d.scale, d.preset.as_str(), d.crf), (0.5, "ultrafast", 23));
        let own = std::collections::BTreeMap::from([("draft".to_string(), serde_json::json!({ "crf": 30 }))]);
        let d = OutputPreset::from_project(&own, "draft", 30).unwrap();
        assert!(!d.builtin_draft);
        assert_eq!((d.scale, d.preset.as_str(), d.crf), (1.0, "ultrafast", 30));
        // a slower preset is replaced in the draft only
        let slow = serde_json::json!({ "preset": "slow" });
        let own = std::collections::BTreeMap::from([("draft".to_string(), slow.clone()), ("web".to_string(), slow)]);
        let speed = |name| OutputPreset::from_project(&own, name, 30).unwrap().preset;
        assert_eq!((speed("draft"), speed("web"), speed("default")), ("ultrafast".into(), "slow".into(), DEFAULT_X264_PRESET.into()));
    }

    #[test]
    fn preset_key_changes_with_any_encoding_parameter() {
        let out = std::collections::BTreeMap::new();
        let a = OutputPreset::from_project(&out, "default", 30).unwrap();
        let mut b = a.clone();
        b.crf += 1;
        assert_ne!(a.key(), b.key());
    }

    /// x264's asynchronous lookahead makes the bytes depend on thread timing: every libx264 encode turns it off.
    #[test]
    fn libx264_encodes_without_the_async_lookahead() {
        let p = OutputPreset::from_project(&Default::default(), "default", 30).unwrap();
        let a = p.encode_args("null");
        let i = a.iter().position(|x| x == "-x264-params").expect("x264 params");
        assert!(a[i + 1].split(':').any(|kv| kv == "sync-lookahead=0"), "{}", a[i + 1]);
        assert!(a[i + 1].split(':').any(|kv| kv == "open-gop=0"), "{}", a[i + 1]);
    }

    /// `--fast` drops only the exact rounding of the conversion and speeds up a slow x264 preset, and is cached apart.
    #[test]
    fn fast_is_keyed_apart_and_drops_only_the_exact_rounding() {
        let exact = OutputPreset::from_project(&Default::default(), "default", 30).unwrap();
        let mut fast = exact.clone();
        fast.make_fast();
        assert_ne!(exact.key(), fast.key());
        assert!(fast.key().ends_with("|fast"), "{}", fast.key());
        assert_eq!(fast.preset, DRAFT_X264);
        let (e, f) = (exact.convert_filter(), fast.convert_filter());
        assert!(e.contains("accurate_rnd") && !f.contains("accurate_rnd"), "{e} / {f}");
        assert!(f.contains("bitexact"), "{f}");
        assert_eq!(e.replace(exact.sws_flags(), ""), f.replace(fast.sws_flags(), ""), "only the flags differ");
        // JPEG to 8-bit 4:2:0 is the same direct, exact conversion with and without --fast
        assert_eq!(exact.jpeg_convert_filter(), fast.jpeg_convert_filter());
        assert_eq!(
            exact.jpeg_convert_filter(),
            format!(
                "colorspace=ispace=bt470bg:irange=pc:iprimaries=bt709:itrc=bt709:space=bt709:range=tv:primaries=bt709:trc=bt709:format=yuv420p,{}",
                exact.setparams()
            )
        );
        // any other output format keeps swscale with the matrices named
        let mut wide = exact.clone();
        wide.pix_fmt = "yuv444p".into();
        assert!(wide.jpeg_convert_filter().starts_with("scale=in_color_matrix=bt601:in_range=pc:"), "{}", wide.jpeg_convert_filter());
        // a project's faster x264 preset stays
        let mut quick = exact.clone();
        quick.preset = "superfast".into();
        quick.make_fast();
        assert_eq!(quick.preset, "superfast");
        // a hardware encoder and --fast are both in the key
        let mut both = fast.clone();
        both.hw = Some(HwEncoder { codec: "h264_nvenc", ffmpeg: "/usr/bin/ffmpeg".into() });
        assert_eq!(both.key(), format!("{}|enc=h264_nvenc", fast.key()));
        // NVENC under --fast aims at x264 veryfast's size; without it the crf is the cq, as before
        let a = both.encode_args("null");
        assert!(a.windows(2).any(|w| w == ["-cq", "26"]) && a.iter().any(|x| x == "-spatial-aq"), "{a:?}");
        let mut plain = exact;
        plain.hw = both.hw;
        let a = plain.encode_args("null");
        assert!(a.windows(2).any(|w| w == ["-cq", "18"]) && !a.iter().any(|x| x == "-spatial-aq"), "{a:?}");
    }

    /// VAAPI encodes from GPU surfaces: its device goes before the input and the frames are uploaded last.
    #[test]
    fn vaapi_opens_its_device_and_uploads_the_frames() {
        let mut p = OutputPreset::from_project(&Default::default(), "default", 30).unwrap();
        p.hw = Some(HwEncoder { codec: "h264_vaapi", ffmpeg: "/usr/bin/ffmpeg".into() });
        let a = p.encode_args("setparams=range=tv");
        assert_eq!(a[..2], ["-vf".to_string(), "setparams=range=tv,format=nv12,hwupload".to_string()]);
        let i = a.iter().position(|x| x == "-c:v").unwrap();
        assert_eq!(a[i + 1], "h264_vaapi");
        assert!(a.windows(2).any(|w| w == ["-qp", "18"]), "{a:?}");
        let cmd = p.encoder_ffmpeg();
        let args: Vec<_> = cmd.get_args().map(|s| s.to_string_lossy().into_owned()).collect();
        assert_eq!(args[0], "-vaapi_device");
        assert!(hw_global_args("h264_nvenc").is_empty() && hw_upload_filter("h264_nvenc").is_empty());
    }

    /// A normalised mix encoded to AAC must still meet the true-peak limit: the limiter aims lower by the codec
    /// headroom. The signal is a quiet tone under loud 3 kHz clicks, so the limiter holds the peaks right at the limit
    /// and AAC rebuilds them higher (without the headroom: -1.0 dBTP in the WAV, -0.7 after AAC).
    #[test]
    fn normalised_mix_meets_the_true_peak_limit_after_aac() {
        if crate::childenv::command("ffmpeg").arg("-version").output().is_err() {
            eprintln!("skipped: no ffmpeg");
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let wav = d.path().join("mix.wav");
        let ok = crate::childenv::command("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i"])
            .arg(concat!(
                "aevalsrc='0.1*sin(2*PI*220*t)+0.9*exp(-200*mod(t\\,0.25))*sin(2*PI*3000*t)",
                "|0.1*sin(2*PI*330*t)+0.9*exp(-200*mod(t\\,0.25))*sin(2*PI*3000*t)':s=48000:d=8"
            ))
            .args(["-c:a", "pcm_s16le"])
            .arg(&wav)
            .status()
            .unwrap();
        assert!(ok.success());
        let spec = Loudness { mode: "normalize".into(), target_lufs: -14.0, true_peak_dbtp: -1.0, lra_max: 11.0 };
        let token = CancelToken::new();
        let (norm, rep) = apply_loudness(&wav, &spec, true, d.path(), &token).unwrap();
        assert_eq!(rep["codec_headroom_db"], LOSSY_TP_HEADROOM_DB);
        let aac = d.path().join("mix.m4a");
        let ok = crate::childenv::command("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(norm.unwrap())
            .args(["-c:a", "aac", "-b:a", "192k"])
            .arg(&aac)
            .status()
            .unwrap();
        assert!(ok.success());
        let m = measure_loudness(&aac, &token).unwrap();
        let tp = m["true_peak_dbtp"].as_f64().unwrap();
        assert!(tp <= -1.0, "true peak after AAC {tp} dBTP over the -1 limit: {rep}");
        assert!((m["integrated_lufs"].as_f64().unwrap() + 14.0).abs() < 1.5, "{m}");
        // a clipped mix louder than 0 LUFS still normalises (loudnorm takes measured_I only up to 0)
        let hot = d.path().join("hot.wav");
        let ok = crate::childenv::command("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", "aevalsrc='0.99*sgn(sin(2*PI*220*t))':s=48000:d=4:c=stereo", "-c:a", "pcm_s16le"])
            .arg(&hot)
            .status()
            .unwrap();
        assert!(ok.success());
        assert!(measure_loudness(&hot, &token).unwrap()["integrated_lufs"].as_f64().unwrap() > 0.0);
        apply_loudness(&hot, &spec, true, d.path(), &token).unwrap();
    }

    /// A held frame handed to the encoder again must give the same bytes as writing the same frame again.
    /// Needs ffmpeg (as the rest of the render tests do); skipped where it is not installed.
    #[test]
    fn repeat_is_byte_identical_to_writing_the_frame_again() {
        if crate::childenv::command("ffmpeg").arg("-version").output().is_err() {
            eprintln!("skipped: no ffmpeg");
            return;
        }
        let (w, h) = (64u32, 48u32);
        let frame = |seed: u32| -> Vec<u8> {
            (0..w * h)
                .flat_map(|i| [(i.wrapping_mul(7).wrapping_add(seed * 31) % 251) as u8, (i % 199) as u8, (seed * 40 % 256) as u8, 255])
                .collect()
        };
        let imgs = [frame(1), frame(2)];
        let seq = [0usize, 0, 0, 1, 1, 0];
        let preset = OutputPreset::from_project(&std::collections::BTreeMap::new(), "default", 30).unwrap();
        assert!(preset.splits(), "the default preset must use the split encoder");
        let dir = std::env::temp_dir().join(format!("mosio-repeat-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let run = |name: &str, repeat: bool| -> Vec<u8> {
            let mut e = SegmentEncoder::start(&dir.join(name), w, h, 30, &preset, CancelToken::default()).unwrap();
            assert!(e.can_repeat());
            for (i, &k) in seq.iter().enumerate() {
                if repeat && i > 0 && seq[i - 1] == k {
                    e.repeat().unwrap();
                } else {
                    e.write(&imgs[k]).unwrap();
                }
            }
            assert_eq!(e.frames, seq.len() as u64);
            std::fs::read(e.finish().unwrap()).unwrap()
        };
        let written = run("written.mp4", false);
        let repeated = run("repeated.mp4", true);
        assert_eq!(written, repeated, "repeat() must not change the encoded bytes");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_video_has_even_sides_unless_its_pixel_format_keeps_every_chroma_sample() {
        let of = |fmt: &str, w, h| {
            let out = std::collections::BTreeMap::from([("p".to_string(), serde_json::json!({ "pix_fmt": fmt }))]);
            OutputPreset::from_project(&out, "p", 30).unwrap().video_size(w, h)
        };
        // the half of 1080x1350: the odd side is one longer, never one shorter
        assert_eq!(of("yuv420p", 540, 675), (540, 676));
        assert_eq!(of("yuv420p", 675, 540), (676, 540));
        assert_eq!(of("yuv420p", 161, 91), (162, 92));
        assert_eq!(of("yuv420p", 1, 1), (2, 2));
        assert_eq!(of("yuv420p", 540, 960), (540, 960), "an even size stays as it is");
        for fmt in PIX_FMTS {
            let odd = of(fmt, 541, 675);
            assert_eq!(odd, if fmt.contains("444") { (541, 675) } else { (542, 676) }, "{fmt}");
        }
    }

    #[test]
    fn a_frame_with_an_odd_side_repeats_its_last_column_and_row() {
        // 3x2, every pixel its own value
        let px = |n: u8| [n, n + 100, n + 200, 255];
        let frame: Vec<u8> = (0..6).flat_map(px).collect();
        let rows = |v: &[u8], w: usize| v.chunks(w * 4).map(|r| r.chunks(4).map(|p| p[0]).collect::<Vec<_>>()).collect::<Vec<_>>();
        let wide = pad_rgba(&frame, (3, 2), (4, 2));
        assert_eq!(rows(&wide, 4), [[0, 1, 2, 2], [3, 4, 5, 5]]);
        let high = pad_rgba(&frame, (3, 2), (3, 3));
        assert_eq!(high[..frame.len()], frame[..], "the frame itself is untouched");
        assert_eq!(rows(&high, 3), [[0, 1, 2], [3, 4, 5], [3, 4, 5]]);
        let both = pad_rgba(&frame, (3, 2), (4, 4));
        assert_eq!(rows(&both, 4), [[0, 1, 2, 2], [3, 4, 5, 5], [3, 4, 5, 5], [3, 4, 5, 5]]);
        assert_eq!(both[12..16], px(2), "all four channels of the repeated pixel");
    }

    /// Frames of an odd size (the half of 1080x1350 in small) encode to a video with even sides, by both encoders: the
    /// split one the default preset uses and the single FFmpeg of the others. Needs ffmpeg; skipped where it is not
    /// installed.
    #[test]
    fn frames_of_an_odd_size_encode_to_a_video_with_even_sides() {
        if crate::childenv::command("ffmpeg").arg("-version").output().is_err() {
            eprintln!("skipped: no ffmpeg");
            return;
        }
        let dir = std::env::temp_dir().join(format!("mosio-odd-size-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (w, h) = (53u32, 67u32);
        let frame: Vec<u8> = (0..w * h).flat_map(|i| [(i % 251) as u8, (i % 199) as u8, 90, 255]).collect();
        for (name, o, size) in [
            ("split.mp4", serde_json::json!({}), (54, 68)),
            ("single.mp4", serde_json::json!({ "pix_fmt": "yuv422p" }), (54, 68)),
            ("full.mp4", serde_json::json!({ "pix_fmt": "yuv444p" }), (53, 67)),
        ] {
            let preset = OutputPreset::from_project(&std::collections::BTreeMap::from([("p".to_string(), o)]), "p", 30).unwrap();
            assert_eq!(preset.splits(), name == "split.mp4");
            let mut e = SegmentEncoder::start(&dir.join(name), w, h, 30, &preset, CancelToken::default()).unwrap();
            e.write(&frame).unwrap();
            if e.can_repeat() {
                e.repeat().unwrap();
            }
            e.write(&frame).unwrap();
            assert!(e.write(&frame[4..]).is_err(), "a frame of another size is not taken");
            let (info, _) = crate::media::probe(&e.finish().unwrap()).unwrap();
            let v = info.video.as_ref().unwrap();
            assert_eq!((v.width, v.height), size, "{name}");
            assert!(SegmentEncoder::start_jpeg(&dir.join("j.mp4"), w, h, 30, &preset, CancelToken::default()).is_err(), "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_hardware_encoder_is_in_the_key_and_only_fits_h264_420() {
        let out = std::collections::BTreeMap::from([("alpha".to_string(), serde_json::json!({ "codec": "prores_ks" }))]);
        let mut p = OutputPreset::from_project(&out, "default", 30).unwrap();
        let soft = p.key();
        p.hw = Some(HwEncoder { codec: "h264_nvenc", ffmpeg: "/usr/bin/ffmpeg".into() });
        assert_eq!(p.key(), format!("{soft}|enc=h264_nvenc"));
        assert!(p.encode_args("null").windows(2).any(|w| w[0] == "-c:v" && w[1] == "h264_nvenc"));
        assert_eq!(pick_encoder("libx264", &p).unwrap(), (None, None));
        assert!(pick_encoder("cuda", &p).is_err());
        let alpha = OutputPreset::from_project(&out, "alpha", 30).unwrap();
        let (hw, why) = pick_encoder("nvenc", &alpha).unwrap();
        assert!(hw.is_none() && why.unwrap().contains("H.264 yuv420p only"));
    }
}
