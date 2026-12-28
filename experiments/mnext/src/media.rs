//! Images and video for the page: an image is decoded once, a video is read frame by frame from an FFmpeg that
//! decodes it in order. What a `<video>` shows is a function of the frame being rendered, as everything else is.
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;

/// Decoded pixels: unpremultiplied RGBA8.
pub struct Pic { pub w: u32, pub h: u32, pub rgba: Arc<Vec<u8>>, sk: Option<skia_safe::Image> }
impl Pic {
    fn new(w: u32, h: u32, rgba: Vec<u8>) -> Self { Pic { w, h, rgba: Arc::new(rgba), sk: None } }
    /// The same pixels for Skia to draw (a canvas' drawImage).
    pub fn image(&mut self) -> Option<skia_safe::Image> {
        if self.sk.is_none() {
            let info = skia_safe::ImageInfo::new((self.w as i32, self.h as i32), skia_safe::ColorType::RGBA8888, skia_safe::AlphaType::Unpremul, None);
            self.sk = skia_safe::images::raster_from_data(&info, skia_safe::Data::new_copy(&self.rgba), self.w as usize * 4);
        }
        self.sk.clone()
    }
}

fn decode(path: &Path) -> Option<Pic> {
    use image::ImageDecoder;
    // (a `data:` picture is not noted: a library asks what can be read by loading a tiny AVIF)
    if !path.file_name().is_some_and(|n| n.to_string_lossy().starts_with("mnext-data-")) { blitz_dom::util::note_image(&std::fs::read(path).ok()?); }
    let reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let webp = reader.format() == Some(image::ImageFormat::WebP);
    let mut dec = reader.into_decoder().ok()?;
    // a photo is shown the way its EXIF orientation says, as a browser shows it (not a WebP file's)
    let turn = if webp { image::metadata::Orientation::NoTransforms } else { dec.orientation().unwrap_or(image::metadata::Orientation::NoTransforms) };
    let mut img = image::DynamicImage::from_decoder(dec).ok()?;
    img.apply_orientation(turn);
    let img = img.into_rgba8();
    Some(Pic::new(img.width(), img.height(), img.into_raw()))
}

fn tool(name: &str) -> String {
    let ffmpeg = std::env::var("FFMPEG").unwrap_or("ffmpeg".into());
    if name == "ffmpeg" { return ffmpeg; }
    std::env::var("FFPROBE").unwrap_or_else(|_| match ffmpeg.strip_suffix("ffmpeg") { Some(dir) => format!("{dir}ffprobe"), None => "ffprobe".into() })
}

/// One video being played: the FFmpeg that decodes it and the frame it is at.
pub struct Video {
    path: PathBuf, pub w: u32, pub h: u32, pub fps: f64, pub duration: f64, pub sound: bool, filter: String,
    child: Option<Child>, /* the index of the frame the decoder gives next */ next: i64, /* the frame in `pic` */ pub cur: i64, pub pic: Pic,
    /* the node showing it and the frame it shows */ pub shown: (i64, i64), /* the decoder to ask FFmpeg for */ decoder: Option<&'static str>,
}
impl Video {
    fn open(path: &Path) -> Result<Self, String> {
        let out = Command::new(tool("ffprobe")).args(["-v", "error", "-show_entries", "stream=codec_type,codec_name,width,height,avg_frame_rate,r_frame_rate,duration,color_space,color_range:stream_tags=alpha_mode:stream_side_data=rotation:format=duration", "-of", "json"]).arg(path).output().map_err(|e| format!("ffprobe: {e}"))?;
        let j: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|_| "ffprobe gave no answer".to_string())?;
        let all = j["streams"].as_array().cloned().unwrap_or_default();
        let sound = all.iter().any(|s| s["codec_type"] == "audio");
        let s = all.iter().find(|s| s["codec_type"] == "video").ok_or("no video stream")?;
        let (mut w, mut h) = (s["width"].as_u64().ok_or("no video stream")? as u32, s["height"].as_u64().ok_or("no video stream")? as u32);
        let rate = |k: &str| s[k].as_str().and_then(|r| { let (a, b) = r.split_once('/')?; let (a, b): (f64, f64) = (a.parse().ok()?, b.parse().ok()?); (b > 0.0 && a > 0.0).then_some(a / b) });
        let fps = rate("avg_frame_rate").or(rate("r_frame_rate")).ok_or("no frame rate")?;
        let secs = |v: &serde_json::Value| v.as_str().and_then(|d| d.parse::<f64>().ok());
        let duration = secs(&s["duration"]).or(secs(&j["format"]["duration"])).unwrap_or(0.0);
        // FFmpeg turns a rotated video upright while decoding
        let rot = s["side_data_list"].as_array().and_then(|l| l.iter().find_map(|d| d["rotation"].as_f64())).unwrap_or(0.0);
        if (rot.abs() as i64) % 180 == 90 { std::mem::swap(&mut w, &mut h); }
        // Chromium reads an untagged video as BT.709 when it is HD and BT.601 otherwise, but VP8 and VP9 (whose
        // bitstream says "unknown") as BT.601 at any size; swscale would always take 601
        let codec = s["codec_name"].as_str().unwrap_or("");
        let vpx = matches!(codec, "vp8" | "vp9");
        let matrix = match s["color_space"].as_str() { Some("bt709") => "bt709", Some("smpte170m") | Some("bt470bg") => "bt601", Some("bt2020nc") => "bt2020", _ => if !vpx && (w >= 1280 || h > 576) { "bt709" } else { "bt601" } };
        // the alpha of a transparent WebM is a second stream, which only libvpx's decoder reads
        let tags = &s["tags"];
        let alpha = vpx && (tags["alpha_mode"].as_str() == Some("1") || tags["ALPHA_MODE"].as_str() == Some("1"));
        let decoder = alpha.then(|| if codec == "vp9" { "libvpx-vp9" } else { "libvpx" });
        let range = if s["color_range"].as_str() == Some("pc") { "pc" } else { "tv" };
        let filter = format!("scale=in_color_matrix={matrix}:in_range={range}:flags=bilinear+accurate_rnd+full_chroma_int,format=rgba");
        Ok(Video { path: path.into(), w, h, fps, duration, sound, filter, child: None, next: 0, cur: -1, pic: Pic::new(w, h, vec![0; (w * h * 4) as usize]), shown: (-1, -1), decoder })
    }
    /// Brings `pic` to the frame shown at `t` seconds of the video. True when it changed.
    fn seek(&mut self, t: f64) -> bool {
        // Chromium's clock is in microseconds: the time sought is cut to one, a frame's own time is rounded to one,
        // and the frame shown is the last at or before the time sought
        let (at, us) = ((t * 1e6).floor(), |k: i64| (k as f64 * 1e6 / self.fps).round());
        let mut k = (t * self.fps).floor() as i64 + 1;
        while k > 0 && us(k) > at { k -= 1; }
        let k = k.max(0);
        if k == self.cur { return false; }
        // in order where the wanted frame is the next one or a little further; a jump back or far ahead starts the decoder there
        if self.child.is_none() || k < self.next || k > self.next + 90 {
            if let Some(mut c) = self.child.take() { let _ = c.kill(); let _ = c.wait(); }
            let mut cmd = Command::new(tool("ffmpeg"));
            cmd.args(["-v", "error", "-nostdin"]);
            // half a frame early: the first frame decoded is then frame k itself
            if k > 0 { cmd.args(["-ss", &format!("{:.6}", (k as f64 - 0.5) / self.fps)]); }
            if let Some(d) = self.decoder { cmd.args(["-c:v", d]); }
            cmd.arg("-i").arg(&self.path).args(["-map", "0:v:0", "-an", "-sn", "-vf", &self.filter, "-fps_mode", "passthrough", "-f", "rawvideo", "-"]);
            self.child = cmd.stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok();
            self.next = k;
        }
        let Some(out) = self.child.as_mut().and_then(|c| c.stdout.as_mut()) else { return false };
        let mut buf = vec![0u8; (self.w * self.h * 4) as usize];
        let mut got = false;
        while self.next <= k {
            // past the last frame the video stays on it
            if out.read_exact(&mut buf).is_err() { break; }
            self.next += 1;
            got = true;
        }
        if got { self.cur = self.next - 1; self.pic = Pic::new(self.w, self.h, buf); }
        got
    }
}
impl Drop for Video { fn drop(&mut self) { if let Some(mut c) = self.child.take() { let _ = c.kill(); let _ = c.wait(); } } }

#[derive(Default)]
pub struct Media { pub pics: Vec<Pic>, by_path: HashMap<PathBuf, Option<usize>>, pub videos: HashMap<u32, Video>, probed: HashMap<PathBuf, Option<(u32, u32, f64, bool)>> }
impl Media {
    /// The image at `path`, decoded on first use.
    pub fn pic(&mut self, path: &Path) -> Option<usize> {
        if let Some(i) = self.by_path.get(path) { return *i; }
        let i = decode(path).map(|p| { self.pics.push(p); self.pics.len() - 1 });
        self.by_path.insert(path.into(), i);
        i
    }
    /// Width, height and duration of the video at `path`.
    pub fn probe(&mut self, path: &Path) -> Option<(u32, u32, f64, bool)> {
        if let Some(p) = self.probed.get(path) { return *p; }
        let p = Video::open(path).ok().map(|v| (v.w, v.h, v.duration, v.sound));
        self.probed.insert(path.into(), p);
        p
    }
    /// The video `id` playing `path`, at `t` seconds. None when it cannot be read.
    pub fn video(&mut self, id: u32, path: &Path, t: f64) -> Option<&mut Video> {
        if self.videos.get(&id).is_none_or(|v| v.path != path) {
            match Video::open(path) { Ok(v) => { self.videos.insert(id, v); } Err(_) => { self.videos.remove(&id); return None; } }
        }
        let v = self.videos.get_mut(&id)?;
        v.seek(t);
        Some(v)
    }
    /// What a canvas or a texture draws from: images are 1,000,000 + index, videos 2,000,000 + id.
    pub fn source(&mut self, id: u32) -> Option<&mut Pic> {
        if id >= 2_000_000 { self.videos.get_mut(&(id - 2_000_000)).map(|v| &mut v.pic) } else { self.pics.get_mut((id as usize).checked_sub(1_000_000)?) }
    }
}
