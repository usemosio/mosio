//! Sound is not the page's: Mosio mixes the files its project lists and puts them under the pictures. The same mix
//! here, for each clip `file[,start frame[,gain dB]][,key=value...]`: 48 kHz stereo, each file delayed to its frame,
//! summed without normalising, cut or padded to the length of the pictures; the pictures are copied, not encoded again.
//! The keys are those of a clip on Mosio's timeline: `in` (seconds into the file), `rate` (1/4 to 8, the pitch kept),
//! `len` (frames it sounds for), `fadein` and `fadeout` (frames), `curve=power` (equal power; linear otherwise).

use serde_json::{Value, json};
use crate::stop::command;

struct Track { file: String, start: u64, gain: f64, src_in: f64, rate: f64, len: Option<u64>, fade_in: u64, fade_out: u64, power: bool }

fn parse(a: &str) -> Result<Track, String> {
    let mut t = Track { file: String::new(), start: 0, gain: 0.0, src_in: 0.0, rate: 1.0, len: None, fade_in: 0, fade_out: 0, power: false };
    let mut parts: Vec<&str> = a.split(',').collect();
    while parts.len() > 1 {
        let Some((k, v)) = parts[parts.len() - 1].split_once('=') else { break };
        let num = v.parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0);
        match (k, num) {
            ("in", Some(n)) => t.src_in = n,
            ("rate", Some(n)) if (0.25..=8.0).contains(&n) => t.rate = n,
            ("len", Some(n)) if n >= 1.0 => t.len = Some(n as u64),
            ("fadein", Some(n)) => t.fade_in = n as u64,
            ("fadeout", Some(n)) => t.fade_out = n as u64,
            ("curve", _) if v == "power" || v == "linear" => t.power = v == "power",
            ("in" | "rate" | "len" | "fadein" | "fadeout" | "curve", _) => return Err(format!("--audio {a}: {k}={v} is not a value {k} takes")),
            _ => break,
        }
        parts.pop();
    }
    let rest = parts.join(",");
    let mut p = rest.rsplitn(3, ',').collect::<Vec<_>>();
    p.reverse();
    (t.file, t.start, t.gain) = match p.as_slice() {
        [f, s, g] if s.parse::<u64>().is_ok() && g.parse::<f64>().is_ok() => (f.to_string(), s.parse().unwrap(), g.parse().unwrap()),
        [.., s] if p.len() >= 2 && s.parse::<u64>().is_ok() => (p[..p.len() - 1].join(","), s.parse().unwrap(), 0.0),
        _ => (rest.clone(), 0, 0.0),
    };
    Ok(t)
}

type Report = Vec<(&'static str, Value)>;

/// Mixes `clips` and puts the mix under the pictures of `o`. The fields for the report, or why there is no sound.
pub fn add(o: &str, clips: &[String], frames: u64, fps: u32, measure_only: bool) -> Result<Report, String> {
    let tmp = format!("{o}.sound.mp4");
    let r = encoded(&tmp, &["-i", o], &["-map", "0:v", "-map", "1:a", "-c:v", "copy", "-movflags", "+faststart"], clips, frames, fps, measure_only)
        .and_then(|r| std::fs::rename(&tmp, o).map(|()| r).map_err(|e| format!("the sound could not be put under the pictures: {e}")));
    let _ = std::fs::remove_file(&tmp);
    r
}

/// The same sound as a file of its own (`to`, an .m4a), to be put under pictures without encoding it again.
pub fn track(to: &str, clips: &[String], frames: u64, fps: u32, measure_only: bool) -> Result<Report, String> {
    encoded(to, &[], &["-map", "0:a"], clips, frames, fps, measure_only)
}

/// Writes `to`: the mix of `clips`, encoded, after the input `before` and with the options `how`.
fn encoded(to: &str, before: &[&str], how: &[&str], clips: &[String], frames: u64, fps: u32, measure_only: bool) -> Result<Report, String> {
    let t0 = std::time::Instant::now();
    let tracks = clips.iter().map(|c| parse(c)).collect::<Result<Vec<_>, _>>()?;
    let (wav, norm) = (format!("{to}.mix.wav"), format!("{to}.norm.wav"));
    let r = mix(&tracks, frames, fps, measure_only, (&wav, &norm)).and_then(|(mixed, mut report)| {
        let r = command(std::env::var("FFMPEG").unwrap_or("ffmpeg".into())).args(["-v", "error", "-nostdin", "-y"]).args(before).args(["-i", mixed]).args(how)
            .args(["-c:a", "aac", "-b:a", "192k", to]).output().map_err(|e| e.to_string())?;
        if !r.status.success() { return Err(format!("the sound could not be encoded: {}", String::from_utf8_lossy(&r.stderr).trim())); }
        report.push(("audio_tracks", json!(tracks.len())));
        report.push(("audio_ms", json!(t0.elapsed().as_secs_f64() * 1e3)));
        Ok(report)
    });
    for f in [&wav, &norm] { let _ = std::fs::remove_file(f); }
    r
}

/// The mix of `tracks`, in one of the two files.
fn mix<'a>(tracks: &[Track], frames: u64, fps: u32, measure_only: bool, (wav, norm): (&'a str, &'a str)) -> Result<(&'a str, Report), String> {
    let mut report = vec![];
    let ffmpeg = std::env::var("FFMPEG").unwrap_or("ffmpeg".into());
    let mut cmd = command(&ffmpeg);
    cmd.args(["-v", "error", "-nostdin", "-y"]);
    let mut fc = String::new();
    let samples = |frames: u64| frames * 48000 / fps as u64;
    for (i, t) in tracks.iter().enumerate() {
        cmd.args(["-i", &t.file]);
        let mut f = format!("[{i}:a]");
        if t.src_in > 0.0 { f.push_str(&format!("atrim=start={:.6},asetpts=PTS-STARTPTS,", t.src_in)); }
        f.push_str("aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo,");
        // atempo takes 0.5 and up; slower is two in a row
        let mut rate = t.rate;
        while rate < 0.5 { f.push_str("atempo=0.5,"); rate *= 2.0; }
        if (rate - 1.0).abs() > 1e-9 { f.push_str(&format!("atempo={rate:.9},")); }
        // a fade out needs the end of the clip: its `len`, or else what is left of the file at this rate
        let len = match (t.len, t.fade_out > 0) {
            (Some(n), _) => Some(samples(n)),
            (None, false) => None,
            (None, true) => {
                let probe = std::env::var("FFPROBE").unwrap_or("ffprobe".into());
                let out = command(&probe).args(["-v", "error", "-select_streams", "a:0", "-show_entries", "format=duration", "-of", "csv=p=0", &t.file]).output().ok();
                let secs = out.and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<f64>().ok())
                    .ok_or_else(|| format!("the length of {} could not be read for its fade out; give the clip a len", t.file))?;
                Some((((secs - t.src_in).max(0.0) / t.rate) * 48000.0) as u64)
            }
        };
        if let Some(n) = len { f.push_str(&format!("atrim=end_sample={n},")); }
        let curve = if t.power { "qsin" } else { "tri" };
        if t.fade_in > 0 { f.push_str(&format!("afade=t=in:ss=0:ns={}:curve={curve},", samples(t.fade_in))); }
        if let (true, Some(n)) = (t.fade_out > 0, len) { let ns = samples(t.fade_out).min(n); f.push_str(&format!("afade=t=out:ss={}:ns={ns}:curve={curve},", n - ns)); }
        f.push_str(&format!("volume={}dB,adelay=delays={}S:all=1[a{i}];", t.gain, samples(t.start)));
        fc.push_str(&f);
    }
    for i in 0..tracks.len() { fc.push_str(&format!("[a{i}]")); }
    fc.push_str(&format!("amix=inputs={}:normalize=0:duration=longest,apad,atrim=end_sample={},aformat=sample_fmts=s16[out]", tracks.len(), samples(frames)));
    let r = cmd.args(["-filter_complex", &fc, "-map", "[out]", "-c:a", "pcm_s16le", wav]).output().map_err(|e| format!("ffmpeg did not start: {e}"))?;
    if !r.status.success() { return Err(format!("the mix failed: {}", String::from_utf8_lossy(&r.stderr).trim())); }
    // Loudness as Mosio's default: to -14 LUFS with a true peak of -1.5 dBTP (-1, less 0.5 for the lossy codec), in two passes
    // and linear (one gain for the whole mix, nothing compressed). `--loudness measure` leaves the mix as it is.
    let mut mixed = wav;
    if !measure_only {
        let target = "I=-14:TP=-1.5:LRA=11";
        let p1 = command(&ffmpeg).args(["-hide_banner", "-nostats", "-nostdin", "-i", wav, "-af", &format!("loudnorm={target}:print_format=json"), "-f", "null", "-"]).output().map_err(|e| e.to_string())?;
        let err = String::from_utf8_lossy(&p1.stderr).to_string();
        let m: Value = err.rfind('{').and_then(|a| err[a..].find('}').map(|b| &err[a..=a + b])).and_then(|t| serde_json::from_str(t).ok())
            .ok_or("the loudness of the mix could not be measured")?;
        let g = |k: &str| m[k].as_str().unwrap_or("0").to_string();
        let i_in = g("input_i").parse::<f64>().unwrap_or(-99.0);
        report.push(("audio_lufs", json!(i_in)));
        if i_in > -70.0 {
            let f = format!("loudnorm={target}:measured_I={}:measured_TP={}:measured_LRA={}:measured_thresh={}:offset={}:linear=true:print_format=json,aresample=48000", i_in.clamp(-99.0, 0.0), g("input_tp"), g("input_lra"), g("input_thresh"), g("target_offset"));
            let p2 = command(&ffmpeg).args(["-v", "error", "-nostdin", "-y", "-i", wav, "-af", &f, "-c:a", "pcm_s16le", "-ar", "48000", "-ac", "2", norm]).output().map_err(|e| e.to_string())?;
            if !p2.status.success() { return Err(format!("loudness: {}", String::from_utf8_lossy(&p2.stderr).trim())); }
            mixed = norm;
        }
    }
    Ok((mixed, report))
}
