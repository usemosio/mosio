//! Preview-only proxies for the declared video and audio files a scene references (port of
//! packages/runtime/src/node/inline-media-proxy.ts). The preview origin serves the proxy at the SAME URL as the
//! original. Renders, exports, stills and the board never read through the preview origin.
//!
//! Cache: `<project>/.mosio/cache/preview-proxy/<key>.<ext>`, key = sha256(source sha256 + proxy parameters), the
//! same keys and file names the Node host writes, so both hosts share one cache. The directory is size-capped (least
//! recently used goes first) and at most two ffmpeg jobs run at once, across projects. A proxy that is not ready is
//! never waited for: `lookup` answers None (serve the original) and starts the job on a thread.

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

/// Bumped whenever the encoder settings below change: old cache entries then stop matching.
pub const PROXY_PARAMS_VERSION: u32 = 1;
pub const PROXY_MAX_HEIGHT: i64 = 720;
pub const PROXY_AUDIO_BITRATE: &str = "128k";
/// a video at or under this size, or this overall bitrate, is already light enough to serve as it is
pub const SMALL_VIDEO_BYTES: f64 = 4.0 * 1024.0 * 1024.0;
pub const SMALL_VIDEO_BITRATE: f64 = 2_500_000.0;
/// audio at or under this size, or this bitrate (compressed codecs only), is served as it is
pub const SMALL_AUDIO_BYTES: f64 = 256.0 * 1024.0;
pub const SMALL_AUDIO_BITRATE: f64 = 160_000.0;
pub const DEFAULT_CACHE_MAX_BYTES: u64 = 512 * 1024 * 1024;
pub const MAX_PROXY_JOBS: usize = 2;
pub const CACHE_SUBDIR: [&str; 3] = [".mosio", "cache", "preview-proxy"];

const VIDEO_EXT: [&str; 5] = ["webm", "mp4", "m4v", "mov", "mkv"];
const AUDIO_EXT: [&str; 8] = ["wav", "mp3", "ogg", "oga", "opus", "flac", "m4a", "aac"];

/// a proxy is considered only for these files (cheap check before any probe)
pub fn is_proxy_candidate(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    let Some((stem, ext)) = name.rsplit_once('.') else { return false };
    if stem.is_empty() {
        // path.extname(".mp4") is ""
        return false;
    }
    let e = ext.to_ascii_lowercase();
    VIDEO_EXT.contains(&e.as_str()) || AUDIO_EXT.contains(&e.as_str())
}

#[derive(Debug, Clone, PartialEq)]
pub struct VideoInfo {
    pub codec: String,
    pub width: i64,
    pub height: i64,
    pub alpha: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AudioInfo {
    pub codec: String,
    pub bitrate: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MediaInfo {
    pub size: f64,
    pub duration_s: f64,
    /// overall bits per second (container value, else size / duration)
    pub bitrate: f64,
    pub video: Option<VideoInfo>,
    pub audio: Option<AudioInfo>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ProxyPlan {
    VideoH264 { height: i64 },
    VideoAlpha { height: i64, input_decoder: Option<&'static str> },
    AudioAac,
}

impl ProxyPlan {
    pub fn ext(&self) -> &'static str {
        match self {
            ProxyPlan::VideoH264 { .. } => "mp4",
            ProxyPlan::VideoAlpha { .. } => "webm",
            ProxyPlan::AudioAac => "m4a",
        }
    }
    pub fn mime(&self) -> &'static str {
        match self {
            ProxyPlan::VideoH264 { .. } => "video/mp4",
            ProxyPlan::VideoAlpha { .. } => "video/webm",
            ProxyPlan::AudioAac => "audio/mp4",
        }
    }
}

const FRIENDLY_VIDEO: [&str; 2] = ["h264", "vp9"];
const FRIENDLY_ALPHA_VIDEO: [&str; 2] = ["vp8", "vp9"];
const FRIENDLY_AUDIO: [&str; 4] = ["aac", "opus", "vorbis", "mp3"];

/// Even height of the proxy: the source's height capped at 720.
fn proxy_height(h: i64) -> i64 {
    (h.min(PROXY_MAX_HEIGHT) & !1).max(2)
}

/// Which proxy a file needs, or None when it is served as it is. Pure: decided from the probe alone.
pub fn plan_proxy(info: &MediaInfo) -> Option<ProxyPlan> {
    if let Some(v) = &info.video {
        let light = info.size <= SMALL_VIDEO_BYTES || info.bitrate <= SMALL_VIDEO_BITRATE;
        let audio_ok = info.audio.as_ref().is_none_or(|a| FRIENDLY_AUDIO.contains(&a.codec.as_str()));
        let friendly: &[&str] = if v.alpha { &FRIENDLY_ALPHA_VIDEO } else { &FRIENDLY_VIDEO };
        let codec_ok = friendly.contains(&v.codec.as_str());
        if codec_ok && v.height <= PROXY_MAX_HEIGHT && light && audio_ok {
            return None;
        }
        if v.alpha {
            let input_decoder = match v.codec.as_str() {
                "vp9" => Some("libvpx-vp9"),
                "vp8" => Some("libvpx"),
                _ => None,
            };
            return Some(ProxyPlan::VideoAlpha { height: proxy_height(v.height), input_decoder });
        }
        return Some(ProxyPlan::VideoH264 { height: proxy_height(v.height) });
    }
    let a = info.audio.as_ref()?;
    if info.size <= SMALL_AUDIO_BYTES {
        return None;
    }
    if FRIENDLY_AUDIO.contains(&a.codec.as_str()) && a.bitrate > 0.0 && a.bitrate <= SMALL_AUDIO_BITRATE {
        return None;
    }
    Some(ProxyPlan::AudioAac)
}

/// Parameters that define a proxy's bytes; part of the cache key. Same text as `JSON.stringify` in the Node host.
pub fn proxy_params(plan: &ProxyPlan, info: &MediaInfo) -> String {
    let plan_json = match plan {
        ProxyPlan::VideoH264 { height } => format!(r#"{{"kind":"video-h264","height":{height},"ext":"mp4","mime":"video/mp4"}}"#),
        ProxyPlan::VideoAlpha { height, input_decoder } => {
            let dec = input_decoder.map_or("null".to_string(), |d| format!("\"{d}\""));
            format!(r#"{{"kind":"video-alpha","height":{height},"ext":"webm","mime":"video/webm","inputDecoder":{dec}}}"#)
        }
        ProxyPlan::AudioAac => r#"{"kind":"audio-aac","ext":"m4a","mime":"audio/mp4"}"#.to_string(),
    };
    let alpha = info.video.as_ref().is_some_and(|v| v.alpha);
    format!(r#"{{"v":{PROXY_PARAMS_VERSION},"plan":{plan_json},"srcAlpha":{alpha},"ab":"{PROXY_AUDIO_BITRATE}"}}"#)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Content key of a proxy: sha256 of the source's sha256 and the proxy parameters (32 hex chars).
pub fn proxy_key(src_sha256: &str, params: &str) -> String {
    let mut h = Sha256::new();
    h.update(src_sha256.as_bytes());
    h.update(b"\0");
    h.update(params.as_bytes());
    hex(&h.finalize())[..32].to_string()
}

/// ffmpeg argv for a plan. `src` and `out` are absolute; the input may only be read as a local file, by the media
/// demuxers a render allows ([`crate::ffjob::FORMATS`]).
pub fn ffmpeg_args(plan: &ProxyPlan, src: &str, out: &str) -> Vec<String> {
    let s = |v: &[&str]| -> Vec<String> { v.iter().map(std::string::ToString::to_string).collect() };
    let head = s(&[
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-y",
        "-protocol_whitelist",
        "file",
        "-format_whitelist",
        crate::ffjob::FORMATS,
    ]);
    let tail = s(&["-map_metadata", "-1", out]);
    let input = s(&["-i", &format!("file:{src}")]);
    let mut a = head;
    match plan {
        ProxyPlan::AudioAac => {
            a.extend(input);
            a.extend(s(&["-vn", "-map", "0:a:0", "-c:a", "aac", "-b:a", PROXY_AUDIO_BITRATE, "-movflags", "+faststart"]));
        }
        ProxyPlan::VideoAlpha { height, input_decoder } => {
            let scale = format!("scale=-2:{height}:flags=accurate_rnd+full_chroma_int");
            if let Some(d) = input_decoder {
                a.extend(s(&["-c:v", d]));
            }
            a.extend(input);
            a.extend(s(&["-map", "0:v:0", "-map", "0:a:0?", "-vf", &format!("{scale},format=yuva420p"), "-fps_mode", "passthrough"]));
            a.extend(s(&[
                "-c:v",
                "libvpx-vp9",
                "-pix_fmt",
                "yuva420p",
                "-b:v",
                "0",
                "-crf",
                "36",
                "-deadline",
                "realtime",
                "-cpu-used",
                "6",
                "-row-mt",
                "1",
                "-auto-alt-ref",
                "0",
                "-g",
                "48",
                "-metadata:s:v:0",
                "alpha_mode=1",
                "-c:a",
                "libopus",
                "-b:a",
                PROXY_AUDIO_BITRATE,
            ]));
        }
        ProxyPlan::VideoH264 { height } => {
            let scale = format!("scale=-2:{height}:flags=accurate_rnd+full_chroma_int");
            a.extend(input);
            a.extend(s(&[
                "-map",
                "0:v:0",
                "-map",
                "0:a:0?",
                "-vf",
                &format!("{scale}:out_color_matrix=bt709:out_range=tv,format=yuv420p"),
                "-fps_mode",
                "passthrough",
            ]));
            a.extend(s(&[
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                "26",
                "-maxrate",
                "3M",
                "-bufsize",
                "6M",
                "-g",
                "48",
                "-bf",
                "0",
                "-color_primaries",
                "bt709",
                "-color_trc",
                "bt709",
                "-colorspace",
                "bt709",
                "-color_range",
                "tv",
                "-video_track_timescale",
                "1000",
                "-c:a",
                "aac",
                "-b:a",
                PROXY_AUDIO_BITRATE,
                "-movflags",
                "+faststart",
            ]));
        }
    }
    a.extend(tail);
    a
}

/// Counting semaphore: at most `max` jobs run, the rest wait.
pub struct JobQueue {
    max: usize,
    state: Mutex<(usize, usize)>, // (running, peak)
    cv: Condvar,
}

impl JobQueue {
    pub fn new(max: usize) -> JobQueue {
        JobQueue { max, state: Mutex::new((0, 0)), cv: Condvar::new() }
    }
    pub fn run<T>(&self, job: impl FnOnce() -> T) -> T {
        {
            let mut g = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            while g.0 >= self.max {
                g = self.cv.wait(g).unwrap_or_else(std::sync::PoisonError::into_inner);
            }
            g.0 += 1;
            g.1 = g.1.max(g.0);
        }
        struct Release<'a>(&'a JobQueue);
        impl Drop for Release<'_> {
            fn drop(&mut self) {
                let mut g = self.0.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                g.0 -= 1;
                self.0.cv.notify_one();
            }
        }
        let _r = Release(self);
        job()
    }
    /// the most jobs that ever ran at once
    #[cfg(test)]
    pub fn peak(&self) -> usize {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).1
    }
}

/// shared by every preview origin of the process: the cap is on the machine, not on a project
pub fn shared_proxy_queue() -> Arc<JobQueue> {
    static Q: OnceLock<Arc<JobQueue>> = OnceLock::new();
    Q.get_or_init(|| Arc::new(JobQueue::new(MAX_PROXY_JOBS))).clone()
}

pub type Probe = Arc<dyn Fn(&Path) -> std::io::Result<MediaInfo> + Send + Sync>;
pub type Runner = Arc<dyn Fn(&[String]) -> std::io::Result<()> + Send + Sync>;

fn num_of(v: Option<&Value>) -> f64 {
    match v {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() { 0.0 } else { t.parse::<f64>().unwrap_or(f64::NAN) }
        }
        _ => f64::NAN,
    }
}

/// Parse `ffprobe -print_format json -show_streams -show_format` output.
pub fn parse_probe(json: &str, size: f64) -> Result<MediaInfo, serde_json::Error> {
    let d: Value = serde_json::from_str(json)?;
    let empty = Vec::new();
    let streams = d.get("streams").and_then(Value::as_array).unwrap_or(&empty);
    let ctype = |s: &Value| s.get("codec_type").and_then(Value::as_str).map(str::to_string);
    let attached = |s: &Value| {
        s.pointer("/disposition/attached_pic").is_some_and(|v| v.as_f64().is_some_and(|n| n != 0.0) || v.as_bool() == Some(true))
    };
    let v = streams.iter().find(|s| ctype(s).as_deref() == Some("video") && !attached(s));
    let a = streams.iter().find(|s| ctype(s).as_deref() == Some("audio"));
    let nz = |x: f64| if x.is_nan() { 0.0 } else { x };
    let duration_s = nz(num_of(d.pointer("/format/duration")));
    let fmt_rate = num_of(d.pointer("/format/bit_rate"));
    let bitrate = if fmt_rate > 0.0 {
        fmt_rate
    } else if duration_s > 0.0 {
        size * 8.0 / duration_s
    } else {
        f64::INFINITY
    };
    let alpha_re = |p: &str| ["yuva", "rgba", "bgra", "argb", "abgr", "gbrap", "ya"].iter().any(|x| p.starts_with(x));
    Ok(MediaInfo {
        size,
        duration_s,
        bitrate,
        video: v.map(|v| VideoInfo {
            codec: v.get("codec_name").and_then(Value::as_str).unwrap_or("").to_string(),
            width: v.get("width").and_then(Value::as_i64).unwrap_or(0),
            height: v.get("height").and_then(Value::as_i64).unwrap_or(0),
            alpha: alpha_re(v.get("pix_fmt").and_then(Value::as_str).unwrap_or(""))
                || v.pointer("/tags/alpha_mode").and_then(Value::as_str) == Some("1")
                || v.pointer("/tags/ALPHA_MODE").and_then(Value::as_str) == Some("1"),
        }),
        audio: a.map(|a| AudioInfo {
            codec: a.get("codec_name").and_then(Value::as_str).unwrap_or("").to_string(),
            bitrate: nz(num_of(a.get("bit_rate"))),
        }),
    })
}

fn tool_command(bin: &str) -> Command {
    #[cfg_attr(not(windows), expect(unused_mut))]
    let mut c = crate::childenv::command(bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c
}

/// run a program to the end within `timeout`; stdout is captured (up to `max_out` bytes) when `capture`
fn run_tool(mut cmd: Command, timeout: Duration, capture: bool, max_out: usize) -> std::io::Result<String> {
    cmd.stdin(Stdio::null()).stderr(Stdio::null()).stdout(if capture { Stdio::piped() } else { Stdio::null() });
    let mut child = cmd.spawn()?;
    let reader = child.stdout.take().map(|mut o| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = (&mut o).take(max_out as u64 + 1).read_to_end(&mut buf);
            // keep draining so the child never blocks on a full pipe
            let _ = std::io::copy(&mut o, &mut std::io::sink());
            buf
        })
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break s;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "tool timed out"));
        }
        std::thread::sleep(Duration::from_millis(15));
    };
    let out = reader.map_or_default(|h| h.join().unwrap_or_default());
    if !status.success() {
        return Err(std::io::Error::other(format!("tool exited with {status}")));
    }
    if out.len() > max_out {
        return Err(std::io::Error::other("tool output too large"));
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

#[derive(Debug, Clone)]
pub struct ProxyHit {
    /// the proxy file on disk
    pub file: PathBuf,
    pub mime: String,
    /// strong validator of the proxy: its content key (the source and the parameters)
    pub etag: String,
    /// Last-Modified source: the original's mtime in whole seconds, so it only changes when the source does
    pub mtime_s: i64,
}

#[derive(Default, Clone)]
pub struct ProxyOptions {
    pub cache_dir: Option<PathBuf>,
    pub max_cache_bytes: Option<u64>,
    pub ffmpeg_bin: Option<String>,
    pub ffprobe_bin: Option<String>,
    pub queue: Option<Arc<JobQueue>>,
    /// test seams
    pub probe: Option<Probe>,
    pub run: Option<Runner>,
}

type JobResult = Option<ProxyHit>;
/// one job per content key, shared by every request (and every path) that needs that proxy
type JobCell = Arc<(Mutex<Option<JobResult>>, Condvar)>;

struct State {
    /// decision per source version: a hit, or None = serve the original (as-is, failed, or not smaller)
    decided: HashMap<String, Option<ProxyHit>>,
    pending: HashSet<String>,
    inflight: HashMap<String, JobCell>,
    touched: HashMap<PathBuf, Instant>,
    warmed: HashSet<String>,
}

struct Shared {
    dir: PathBuf,
    cache_dir: PathBuf,
    max_cache: u64,
    queue: Arc<JobQueue>,
    probe: Probe,
    run: Runner,
    st: Mutex<State>,
}

#[derive(Clone)]
pub struct InlineMediaProxy {
    s: Arc<Shared>,
}

struct Version {
    key: String,
    size: u64,
    mtime_s: i64,
}

fn file_version(abs: &Path, rel: &str) -> Option<(Version, bool)> {
    let md = std::fs::metadata(abs).ok()?;
    let ns =
        |t: std::io::Result<SystemTime>| t.ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    let m = ns(md.modified());
    #[cfg(unix)]
    let c = {
        use std::os::unix::fs::MetadataExt;
        i128::from(md.ctime()) * 1_000_000_000 + i128::from(md.ctime_nsec())
    };
    #[cfg(not(unix))]
    let c = m as i128;
    Some((
        Version { key: format!("{rel}\0{}\0{m}\0{c}", md.len()), size: md.len(), mtime_s: i64::try_from(m / 1_000_000_000).unwrap_or(0) },
        md.is_file(),
    ))
}

fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

impl InlineMediaProxy {
    #[expect(
        clippy::cast_precision_loss,
        reason = "JS number semantics of the Node host: floats saturate and are range-checked; timings and ids fit"
    )]
    pub fn new(dir: &Path, o: ProxyOptions) -> InlineMediaProxy {
        let cache_dir = o.cache_dir.clone().unwrap_or_else(|| CACHE_SUBDIR.iter().fold(dir.to_path_buf(), |p, c| p.join(c)));
        let ffprobe = o.ffprobe_bin.clone().unwrap_or_else(|| "ffprobe".into());
        let ffmpeg = o.ffmpeg_bin.clone().unwrap_or_else(|| "ffmpeg".into());
        let probe: Probe = o.probe.clone().unwrap_or_else(|| {
            Arc::new(move |abs: &Path| {
                let size = std::fs::metadata(abs)?.len() as f64;
                let mut c = tool_command(&ffprobe);
                c.args(["-v", "error", "-print_format", "json", "-show_streams", "-show_format", "-protocol_whitelist", "file"])
                    .args(["-format_whitelist", crate::ffjob::FORMATS])
                    .arg(format!("file:{}", abs.display()));
                let out = run_tool(c, Duration::from_secs(30), true, 8 << 20)?;
                parse_probe(&out, size).map_err(std::io::Error::other)
            })
        });
        let run: Runner = o.run.clone().unwrap_or_else(|| {
            Arc::new(move |args: &[String]| {
                let mut c = tool_command(&ffmpeg);
                c.args(args);
                run_tool(c, Duration::from_mins(15), false, 1 << 20).map(|_| ())
            })
        });
        InlineMediaProxy {
            s: Arc::new(Shared {
                dir: dir.to_path_buf(),
                cache_dir,
                max_cache: o.max_cache_bytes.unwrap_or(DEFAULT_CACHE_MAX_BYTES),
                queue: o.queue.clone().unwrap_or_else(shared_proxy_queue),
                probe,
                run,
                st: Mutex::new(State {
                    decided: HashMap::new(),
                    pending: HashSet::new(),
                    inflight: HashMap::new(),
                    touched: HashMap::new(),
                    warmed: HashSet::new(),
                }),
            }),
        }
    }

    /// Synchronous and never waits: the proxy of `rel` when it is ready, else None (the caller serves the original)
    /// and, if this version of the file was not looked at yet, the job is started in the background. The next load of
    /// the same URL is served the proxy.
    pub fn lookup(&self, rel: &str) -> Option<ProxyHit> {
        if !is_proxy_candidate(rel) {
            return None;
        }
        let (v, is_file) = file_version(&self.source(rel)?, rel)?;
        if !is_file {
            return None;
        }
        {
            let mut st = self.s.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(hit) = st.decided.get(&v.key).cloned() {
                match hit {
                    Some(h) if !h.file.exists() => {
                        // evicted or deleted from under us: make it again
                        st.decided.remove(&v.key);
                    }
                    Some(h) => {
                        self.touch(&mut st, &h, false);
                        return Some(h);
                    }
                    None => return None,
                }
            }
        }
        self.prepare_async(rel);
        None
    }

    /// Start the proxies of every declared media file the HTML mentions, so they are ready before the page asks.
    pub fn warm(&self, html: &str, assets: &[String]) {
        for rel in assets {
            if !is_proxy_candidate(rel) {
                continue;
            }
            if self.s.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner).warmed.contains(rel) {
                continue;
            }
            let base = rel.rsplit('/').next().unwrap_or(rel);
            if html.contains(rel.as_str()) || html.contains(base) || html.contains(&encode_uri(base)) {
                self.s.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner).warmed.insert(rel.clone());
                self.lookup(rel);
            }
        }
    }

    /// Start the whole pipeline for one file on a thread (concurrent calls for one version share it).
    pub fn prepare_async(&self, rel: &str) {
        let Some((v, _)) = self.source(rel).and_then(|abs| file_version(&abs, rel)) else { return };
        {
            let mut st = self.s.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !st.pending.insert(v.key.clone()) {
                return;
            }
        }
        let me = self.clone();
        let rel = rel.to_string();
        let spawned = std::thread::Builder::new().name("preview-proxy".into()).spawn(move || {
            me.make(&rel, &v);
            me.s.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending.remove(&v.key);
        });
        if spawned.is_err() {
            // no thread: forget the claim so a later lookup can try again
        }
    }

    /// The file a proxy may be made from: a plain path inside the project with no symlink on the way (a link can point
    /// at any file of the machine, and FFmpeg would read it and serve it to the page), and not a text playlist (FFmpeg
    /// would open the files or URLs it names). Anything else is served as the original is, through its own checks.
    fn source(&self, rel: &str) -> Option<PathBuf> {
        if !crate::safefs::plain_relative(Path::new(rel)) || crate::project::linked_part(&self.s.dir, rel).is_some() {
            return None;
        }
        let abs = self.s.dir.join(rel);
        (!crate::ffjob::is_playlist(&abs)).then_some(abs)
    }

    fn make(&self, rel: &str, v: &Version) -> Option<ProxyHit> {
        let abs = self.source(rel)?;
        let r = (|| -> std::io::Result<Option<ProxyHit>> {
            let (sha, info) = std::thread::scope(|sc| {
                let h = sc.spawn(|| sha256_file(&abs));
                let info = (self.s.probe)(&abs);
                (h.join().unwrap_or_else(|_| Err(std::io::Error::other("hash"))), info)
            });
            let (sha, info) = (sha?, info?);
            let Some(plan) = plan_proxy(&info) else { return Ok(None) };
            let ckey = proxy_key(&sha, &proxy_params(&plan, &info));
            let out = self.s.cache_dir.join(format!("{ckey}.{}", plan.ext()));
            let marker = self.s.cache_dir.join(format!("{ckey}.orig"));
            let hit = ProxyHit { file: out.clone(), mime: plan.mime().to_string(), etag: format!("\"px-{ckey}\""), mtime_s: v.mtime_s };
            if marker.exists() {
                return Ok(None);
            }
            if out.exists() {
                let mut st = self.s.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                self.touch(&mut st, &hit, true);
                return Ok(Some(hit));
            }
            // one job per content key
            let (cell, leader) = {
                let mut st = self.s.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(c) = st.inflight.get(&ckey) {
                    (c.clone(), false)
                } else {
                    let c: JobCell = Arc::new((Mutex::new(None), Condvar::new()));
                    st.inflight.insert(ckey.clone(), c.clone());
                    (c, true)
                }
            };
            if leader {
                let res = self.s.queue.run(|| self.transcode(&plan, &abs, &out, &marker, v.size, &hit));
                let res = res.unwrap_or(None);
                self.s.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner).inflight.remove(&ckey);
                *cell.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(res.clone());
                cell.1.notify_all();
                Ok(res)
            } else {
                let mut g = cell.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                while g.is_none() {
                    g = cell.1.wait(g).unwrap_or_else(std::sync::PoisonError::into_inner);
                }
                Ok(g.clone().flatten())
            }
        })();
        // no ffmpeg, a file it cannot read, a timeout: the original keeps being served; a changed file is looked at again
        let hit = r.unwrap_or(None);
        self.s.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decided.insert(v.key.clone(), hit.clone());
        hit
    }

    fn transcode(
        &self,
        plan: &ProxyPlan,
        abs: &Path,
        out: &Path,
        marker: &Path,
        src_size: u64,
        hit: &ProxyHit,
    ) -> std::io::Result<Option<ProxyHit>> {
        std::fs::create_dir_all(&self.s.cache_dir)?;
        let part = PathBuf::from(format!("{}.part-{}-{:08x}.{}", out.display(), std::process::id(), rand32(), plan.ext()));
        let step = (|| -> std::io::Result<bool> {
            (self.s.run)(&ffmpeg_args(plan, &abs.to_string_lossy(), &part.to_string_lossy()))?;
            let ps = std::fs::metadata(&part)?.len();
            if ps == 0 {
                return Err(std::io::Error::other("empty proxy"));
            }
            if ps >= src_size {
                // not smaller than the source: remember that, serve the original
                let _ = std::fs::remove_file(&part);
                std::fs::write(marker, "")?;
                return Ok(false);
            }
            std::fs::rename(&part, out)?;
            Ok(true)
        })();
        match step {
            Ok(true) => {
                let _ = self.evict(out);
                Ok(Some(hit.clone()))
            }
            Ok(false) => Ok(None),
            Err(e) => {
                let _ = std::fs::remove_file(&part);
                Err(e)
            }
        }
    }

    fn touch(&self, st: &mut State, hit: &ProxyHit, force: bool) {
        let now = Instant::now();
        if !force && st.touched.get(&hit.file).is_some_and(|t| now.duration_since(*t) < Duration::from_secs(60)) {
            return;
        }
        st.touched.insert(hit.file.clone(), now);
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&hit.file) {
            let _ = f.set_modified(SystemTime::now());
        }
    }

    /// Least recently used first (mtime is touched on use) until the directory fits the cap; `keep` is never removed.
    pub fn evict(&self, keep: &Path) -> std::io::Result<()> {
        let mut rows: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
        for e in std::fs::read_dir(&self.s.cache_dir)? {
            let Ok(e) = e else { continue };
            if let Ok(md) = std::fs::metadata(e.path())
                && md.is_file()
            {
                rows.push((e.path(), md.len(), md.modified().unwrap_or(SystemTime::UNIX_EPOCH)));
            }
        }
        let mut total: u64 = rows.iter().map(|r| r.1).sum();
        rows.sort_by_key(|r| r.2);
        for (f, size, _) in rows {
            if total <= self.s.max_cache {
                break;
            }
            if f == keep {
                continue;
            }
            let _ = std::fs::remove_file(&f);
            self.s.st.lock().unwrap_or_else(std::sync::PoisonError::into_inner).touched.remove(&f);
            total = total.saturating_sub(size);
        }
        Ok(())
    }
}

fn rand32() -> u32 {
    let mut b = [0u8; 4];
    let _ = getrandom::fill(&mut b);
    u32::from_le_bytes(b)
}

/// `encodeURI`: everything except `A-Za-z0-9 ;,/?:@&=+$-_.!~*'()#` is percent-encoded (UTF-8)
fn encode_uri(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b";,/?:@&=+$-_.!~*'()#".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
#[path = "proxy_tests.rs"]
mod tests;
