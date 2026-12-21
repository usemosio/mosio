//! `TASK=media`: an upload's edit copy (`MODE=prepare`) or the measurements of one that is already a copy
//! (`MODE=analyze`). The behaviour, the limits and the failure codes are the Node `mosio-media`'s; `result.json` has the
//! same fields, which `mosio-worker`'s `media::outcome` holds to what the API accepts.
//!
//! Video: H.264 + AAC, fixed fps, the long side at most `VIDEO_MAX_SIDE`, phone rotation applied, HDR mapped to SDR
//! BT.709, a keyframe every second, no metadata. Sound: AAC stereo 48 kHz. Photo: JPEG, or PNG when it has transparency.
//! `MODE=transcribe` is not run here (the worker transcribes with Deepgram; whisper needs its model in the image):
//! it fails with `invalid_task`, which the worker reports as `media_task_outdated`.

use super::analysis::{self, append, ffmpeg};
use serde_json::{Value, json};
use std::path::Path;
use std::time::Instant;

const UNREADABLE: &str = "File tidak bisa dibaca. Coba ekspor ulang dari HP atau aplikasi editor, lalu unggah lagi.";
const CLEAN: [&str; 8] = ["-map_metadata", "-1", "-map_chapters", "-1", "-dn", "-sn", "-movflags", "+faststart"];

/// A failure `result.json` reports: a stable code and a message for the user.
#[derive(Debug, thiserror::Error)]
#[error("{code}: {message}")]
pub struct Fail {
    pub code: &'static str,
    pub message: String,
}

fn fail<T>(code: &'static str, message: impl Into<String>) -> Result<T, Fail> {
    Err(Fail { code, message: message.into() })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Video,
    Audio,
    Image,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Prepare,
    Analyze,
}

struct Settings {
    kind: Kind,
    mode: Mode,
    max_seconds: i64,
    video_max_side: i64,
    image_max_side: i64,
    fps: i64,
    waveform_points: i64,
    bin_seconds: f64,
    font: String,
}

fn settings(get: &dyn Fn(&str) -> Option<String>) -> Result<Settings, Fail> {
    let int = |name: &'static str, min: i64, max: i64| -> Result<i64, Fail> {
        get(name)
            .and_then(|v| v.trim().parse::<i64>().ok())
            .filter(|v| (min..=max).contains(v))
            .ok_or_else(|| Fail { code: "invalid_task", message: format!("{name} tidak valid") })
    };
    let kind = match get("KIND").as_deref() {
        Some("video") => Kind::Video,
        Some("audio") => Kind::Audio,
        Some("image") => Kind::Image,
        _ => return fail("invalid_task", "KIND tidak valid"),
    };
    let mode = match get("MODE").as_deref().unwrap_or("prepare") {
        "prepare" => Mode::Prepare,
        "analyze" if kind != Kind::Image => Mode::Analyze,
        _ => return fail("invalid_task", "MODE tidak valid"),
    };
    let bin_seconds = get("BIN_SECONDS").and_then(|v| v.trim().parse::<f64>().ok()).filter(|b| (0.01..=1.0).contains(b));
    Ok(Settings {
        kind,
        mode,
        max_seconds: int("MAX_SECONDS", 1, 3600)?,
        video_max_side: int("VIDEO_MAX_SIDE", 256, 3840)?,
        image_max_side: int("IMAGE_MAX_SIDE", 256, 8192)?,
        fps: int("FPS", 1, 60)?,
        waveform_points: int("WAVEFORM_POINTS", 100, 10000)?,
        bin_seconds: bin_seconds.ok_or_else(|| Fail { code: "invalid_task", message: "BIN_SECONDS tidak valid".into() })?,
        font: get("MEDIA_FONT").unwrap_or_else(|| "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf".into()),
    })
}

fn probe(path: &Path) -> Option<Value> {
    let out = crate::childenv::command("ffprobe")
        .args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams", "--"])
        .arg(path)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    serde_json::from_slice(&out.stdout).ok()
}

fn streams(v: &Value) -> &[Value] {
    v["streams"].as_array().map_or(&[], Vec::as_slice)
}

fn picture(v: &Value) -> Option<&Value> {
    streams(v).iter().find(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"].as_i64() != Some(1))
}

fn first(v: &Value, kind: &str) -> Option<Value> {
    streams(v).iter().find(|s| s["codec_type"] == kind).cloned()
}

fn num(v: &Value) -> f64 {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).unwrap_or(0.0)
}

fn frame_rate(s: &Value) -> f64 {
    let text = s["avg_frame_rate"].as_str().unwrap_or("0/1");
    let (n, d) = text.split_once('/').unwrap_or((text, "1"));
    let (n, d) = (n.parse::<f64>().unwrap_or(0.0), d.parse::<f64>().unwrap_or(0.0));
    if d == 0.0 { 0.0 } else { n / d }
}

fn fit(max: i64, even: bool) -> String {
    let base = format!("scale=w='min({max},iw)':h='min({max},ih)':force_original_aspect_ratio=decrease");
    if even { format!("{base}:force_divisible_by=2") } else { base }
}

/// Runs the task from its environment (`get`): `source` is the upload (or the copy, for `analyze`), results go in `out`.
/// Writes `result.json` and returns the exit code (0, or 1 after a failure that `result.json` explains).
pub fn run_from_env(get: &dyn Fn(&str) -> Option<String>, source: &Path, out: &Path) -> i32 {
    let started = Instant::now();
    let result = match run(get, source, out) {
        Ok(mut r) => {
            r["wallSeconds"] = json!((started.elapsed().as_secs_f64() * 1000.0).round() / 1000.0);
            r
        }
        Err(f) => json!({ "ok": false, "code": f.code, "message": f.message }),
    };
    let ok = result["ok"] == true;
    if let Err(e) = std::fs::write(out.join("result.json"), result.to_string()) {
        eprintln!("mosio-task: result.json: {e}");
        return 1;
    }
    i32::from(!ok)
}

fn run(get: &dyn Fn(&str) -> Option<String>, source: &Path, out: &Path) -> Result<Value, Fail> {
    let s = settings(get)?;
    let log = out.join("media.log");
    if get("MODE").as_deref() == Some("transcribe") {
        return fail("invalid_task", "MODE transcribe tidak dijalankan image ini");
    }
    let Some(src) = probe(source) else { return fail("media_unreadable", UNREADABLE) };
    let pic = picture(&src);
    let sound = first(&src, "audio");
    let duration =
        [&src["format"]["duration"], pic.map_or(&Value::Null, |p| &p["duration"]), sound.as_ref().map_or(&Value::Null, |a| &a["duration"])]
            .iter()
            .map(|v| num(v))
            .find(|d| *d > 0.0)
            .unwrap_or(0.0);
    if s.kind != Kind::Image && duration > s.max_seconds as f64 + 0.5 {
        let limit = if s.max_seconds >= 120 {
            format!("{} menit", (s.max_seconds as f64 / 60.0).round())
        } else {
            format!("{} detik", s.max_seconds)
        };
        return fail(
            "media_too_long",
            format!("Durasinya {} detik, lebih dari batas {limit}. Potong dulu, lalu unggah lagi.", duration.round()),
        );
    }
    if s.kind == Kind::Video
        && let Some(p) = pic
    {
        let work = num(&p["width"]) * num(&p["height"]) * frame_rate(p).max(1.0) * duration;
        if work > 2.0 * 1920.0 * 1080.0 * 30.0 * s.max_seconds as f64 {
            return fail(
                "media_too_heavy",
                format!(
                    "Video {}×{} sepanjang {} detik terlalu berat disiapkan. Ekspor dulu ke 1080p, atau potong jadi lebih pendek.",
                    num(&p["width"]),
                    num(&p["height"]),
                    duration.round()
                ),
            );
        }
    }

    let src_s = source.to_string_lossy().into_owned();
    let mut poster = None;
    let ext = if s.mode == Mode::Analyze {
        // the edit copy made earlier: nothing to encode, only to look at (or listen to)
        if if s.kind == Kind::Video { pic.is_none() } else { sound.is_none() } {
            return fail("media_unreadable", UNREADABLE);
        }
        if s.kind == Kind::Video { "mp4" } else { "m4a" }
    } else {
        match s.kind {
            Kind::Video => {
                let Some(p) = pic else { return fail("media_unreadable", "Tidak ada gambar video di file ini.") };
                encode_video(&s, p, &src_s, out, &log)?;
                let at = (duration / 2.0).clamp(0.0, 1.0);
                let edit = out.join("edit.mp4");
                let still = ffmpeg(
                    &[
                        "-hide_banner",
                        "-v",
                        "error",
                        "-y",
                        "-ss",
                        &at.to_string(),
                        "-i",
                        &edit.to_string_lossy(),
                        "-frames:v",
                        "1",
                        "-vf",
                        "scale=w='min(480,iw)':h=-2",
                        "-q:v",
                        "4",
                        &out.join("poster.jpg").to_string_lossy(),
                    ],
                    &log,
                );
                if still.ok {
                    poster = Some(out.join("poster.jpg"));
                }
                "mp4"
            }
            Kind::Audio => {
                if sound.is_none() {
                    return fail("media_unreadable", "Tidak ada suara di file ini.");
                }
                let dest = out.join("edit.m4a");
                let mut args = vec!["-hide_banner", "-v", "error", "-y", "-i", &src_s, "-map", "0:a:0", "-vn", "-t"];
                let t = s.max_seconds.to_string();
                args.push(&t);
                args.extend(["-c:a", "aac", "-b:a", "192k", "-ac", "2", "-ar", "48000"]);
                args.extend(CLEAN);
                let d = dest.to_string_lossy();
                args.push(&d);
                if !ffmpeg(&args, &log).ok {
                    return fail("media_unreadable", UNREADABLE);
                }
                "m4a"
            }
            Kind::Image => {
                let Some(p) = pic else { return fail("media_unreadable", "File ini bukan gambar.") };
                // transparency stays (PNG); everything else becomes JPEG
                let pix = p["pix_fmt"].as_str().unwrap_or("");
                let ext = if (pix.contains('a') || pix.contains("pal8")) && p["codec_name"] != "mjpeg" { "png" } else { "jpg" };
                let dest = out.join(format!("edit.{ext}"));
                let vf = fit(s.image_max_side, false);
                let mut args = vec!["-hide_banner", "-v", "error", "-y", "-i", &src_s, "-frames:v", "1", "-vf", &vf];
                args.extend(if ext == "jpg" { ["-q:v", "3"] } else { ["-compression_level", "6"] });
                args.extend(&CLEAN[..6]);
                let d = dest.to_string_lossy();
                args.push(&d);
                if !ffmpeg(&args, &log).ok {
                    return fail("media_unreadable", UNREADABLE);
                }
                ext
            }
        }
    };

    let edit_path = if s.mode == Mode::Prepare { out.join(format!("edit.{ext}")) } else { source.to_path_buf() };
    let Some(edit) = probe(&edit_path) else { return fail("media_unreadable", UNREADABLE) };
    let edit_picture = first(&edit, "video");
    let edit_sound = first(&edit, "audio");
    let edit_duration = if s.kind == Kind::Image { None } else { Some(num(&edit["format"]["duration"])).filter(|d| *d > 0.0) };
    let has_audio = edit_sound.is_some();
    let channels = edit_sound.as_ref().map_or(2, |a| num(&a["channels"]) as usize);
    let levels = if has_audio {
        analysis::levels(&edit_path, channels, s.bin_seconds, &log)
    } else {
        analysis::Levels { peaks: vec![], rms: vec![] }
    };

    let (analysis, frames_bytes) = if s.kind == Kind::Image {
        (Value::Null, Value::Null)
    } else {
        analyze(&s, &edit_path, edit_duration, edit_picture.as_ref(), has_audio, &levels, out, &log)
    };
    let prepare = s.mode == Mode::Prepare;
    let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    Ok(json!({
        "ok": true,
        "ext": ext,
        "bytes": size(&edit_path),
        "durationSeconds": edit_duration,
        "width": edit_picture.as_ref().map(|p| num(&p["width"]) as u64),
        "height": edit_picture.as_ref().map(|p| num(&p["height"]) as u64),
        "hasAudio": has_audio,
        "waveform": if has_audio && prepare { analysis::waveform(&edit_path, s.waveform_points as usize, &log) } else { vec![] },
        "bins": if prepare { levels.peaks } else { vec![] },
        "posterBytes": poster.as_deref().map(size),
        "analysis": analysis,
        "framesBytes": frames_bytes,
        "transcript": Value::Null,
    }))
}

fn encode_video(s: &Settings, pic: &Value, src: &str, out: &Path, log: &Path) -> Result<(), Fail> {
    // fewer frames and pixels first: the colour work then runs on the small picture
    let to_sdr: &[&str] = match pic["color_transfer"].as_str() {
        Some("smpte2084") => &[
            "zscale=t=linear:npl=100",
            "format=gbrpf32le",
            "zscale=p=bt709",
            "tonemap=tonemap=hable:desat=0",
            "zscale=t=bt709:m=bt709:r=tv",
        ],
        Some("arib-std-b67") => &["zscale=t=bt709:p=bt709:m=bt709:r=tv"],
        _ => &[],
    };
    let mut filters = vec![format!("fps={}", s.fps), fit(s.video_max_side, true)];
    filters.extend(to_sdr.iter().map(|f| (*f).to_string()));
    filters.extend(["setsar=1".into(), "format=yuv420p".into()]);
    let (vf, t, g) = (filters.join(","), s.max_seconds.to_string(), s.fps.to_string());
    let dest = out.join("edit.mp4");
    let d = dest.to_string_lossy();
    let mut args = vec![
        "-hide_banner",
        "-v",
        "error",
        "-y",
        "-i",
        src,
        "-map",
        "0:v:0",
        "-map",
        "0:a:0?",
        "-t",
        &t,
        "-vf",
        &vf,
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-crf",
        "20",
        "-profile:v",
        "high",
        "-g",
        &g,
        "-keyint_min",
        &g,
        "-colorspace",
        "bt709",
        "-color_primaries",
        "bt709",
        "-color_trc",
        "bt709",
        "-color_range",
        "tv",
        "-c:a",
        "aac",
        "-b:a",
        "160k",
        "-ac",
        "2",
        "-ar",
        "48000",
    ];
    args.extend(CLEAN);
    args.push(&d);
    if ffmpeg(&args, log).ok { Ok(()) } else { fail("media_unreadable", UNREADABLE) }
}

/// What the user's assistant reads to edit with this file (`inspect_media`); never fails the copy.
#[expect(clippy::too_many_arguments, reason = "one copy's measurements, each used once")]
fn analyze(
    s: &Settings,
    edit: &Path,
    duration: Option<f64>,
    picture: Option<&Value>,
    has_audio: bool,
    levels: &analysis::Levels,
    out: &Path,
    log: &Path,
) -> (Value, Value) {
    let (mut cuts, mut sheet) = (Vec::new(), None);
    if s.kind == Kind::Video
        && let Some(d) = duration
    {
        cuts = analysis::scenes(edit, d, out, log);
        let size = picture.map_or((0, 0), |p| (num(&p["width"]) as u32, num(&p["height"]) as u32));
        match analysis::contact_sheet(edit, d, &cuts, size, out, &s.font, log) {
            Ok(v) => sheet = v,
            Err(e) => append(log, &format!("analysis: {e}\n")),
        }
    }
    let (silences, audio) = if has_audio { analysis::silences(&levels.rms, s.bin_seconds) } else { (Vec::new(), Value::Null) };
    let lufs = if has_audio { analysis::loudness(edit, log) } else { None };
    let (frames, sheet_info, bytes) = match sheet {
        Some((v, b)) => (v["frames"].clone(), v["sheet"].clone(), json!(b)),
        None => (json!([]), Value::Null, Value::Null),
    };
    (
        json!({
            "scenes": cuts,
            "frames": frames,
            "sheet": sheet_info,
            "silences": silences,
            "audio": audio,
            "loudness_lufs": lufs.map(|l| (l * 10.0).round() / 10.0),
        }),
        bytes,
    )
}
