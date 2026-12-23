//! `mosio render --start S --end E`: one time range of the video. Only the units that overlap the range are rendered
//! (cache hits are reused, new ones are stored, so a later range or whole render reuses them). The units are joined,
//! and cut to the range's exact frames when it does not fall on unit boundaries; the audio is the whole timeline's mix
//! (loudness measured over the whole video, so every range has the same gain) cut to the range's exact samples. The
//! output starts at 0, so ranges rendered one after another join into the whole video.

use super::*;

/// The units of `plan` that overlap frames `[a, b)`, and the timeline frames `[first, end)` those units cover.
pub(super) fn range_units(plan: &Plan, (a, b): (u32, u32)) -> Result<(std::ops::Range<usize>, u32, u32)> {
    let (mut off, mut first, mut last) = (0u32, None, None);
    let mut span = (0, 0);
    for (i, s) in plan.segments.iter().enumerate() {
        let (lo, hi) = (off, off + s.frames);
        if hi > a && lo < b {
            if first.is_none() {
                first = Some(i);
                span.0 = lo;
            }
            last = Some(i);
            span.1 = hi;
        }
        off = hi;
    }
    match (first, last) {
        (Some(f), Some(l)) => Ok((f..l + 1, span.0, span.1)),
        _ => bail!("E_RANGE: frames {a}..{b} are outside the video's {off} frames"),
    }
}

/// The timeline's audio cut to frames `[a, b)`: the mixed (and, as the preset asks, loudness-normalised) WAV of the
/// whole video, trimmed to the range's samples, with its PCM hash, the loudness report of the whole mix and the
/// timeline's audio report. `None` without audio.
pub(super) fn range_audio(
    p: &Project,
    dir: &Path,
    plan: &Plan,
    opts: &Opts,
    work: &Path,
    (a, b): (u32, u32),
) -> Result<crate::hybrid::TimelineAudio> {
    let cancel = &opts.cancel;
    let (mix, loudness, report) = if opts.timeline_audio {
        crate::hybrid::timeline_audio(p, dir, &plan.preset, work, cancel)?
    } else {
        let (m, l) = audio::mix_project_audio(p, dir, plan.total_frames, &plan.preset, work, cancel)?;
        (m, l, Value::Null)
    };
    let Some((wav, _)) = mix else { return Ok((None, loudness, report)) };
    let fps = p.fps_int() as u64;
    let (from, to) = (a as u64 * 48000 / fps, b as u64 * 48000 / fps);
    let out = work.join("audio-range.wav");
    let o = crate::lifecycle::output(
        crate::childenv::command("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i"])
            .arg(&wav)
            .args(["-af", &format!("atrim=start_sample={from}:end_sample={to},asetpts=PTS-STARTPTS")])
            .args(["-c:a", "pcm_s16le", "-fflags", "+bitexact", "-flags:a", "+bitexact", "-map_metadata", "-1"])
            .arg(&out),
        "ffmpeg audio range",
        cancel,
    )?;
    anyhow::ensure!(o.status.success(), "E_AUDIO: {}", String::from_utf8_lossy(&o.stderr).trim());
    let pcm = encode::pcm_hash(&out, cancel)?;
    Ok((Some((out, pcm)), loudness, report))
}

/// Cut the joined units `segs` (which start at timeline frame `first`) to frames `[a, b)`: a re-encode with the
/// output preset when the range does not start and end on unit boundaries, else the units as they are (stream copy
/// later, the same bytes a whole render holds). The cut states the frame rate: the pinned FFmpeg reads a joined file
/// as 25 fps and would drop frames to fit.
pub(super) fn cut_video(
    segs: Vec<PathBuf>,
    preset: &OutputPreset,
    fps: u32,
    (first, end): (u32, u32),
    (a, b): (u32, u32),
    work: &Path,
    cancel: &crate::lifecycle::CancelToken,
) -> Result<Vec<PathBuf>> {
    if a == first && b == end {
        return Ok(segs);
    }
    let joined = work.join(format!("range-joined.{}", preset.container()));
    encode::concat_mux(&segs, None, preset, &joined, work, cancel)?;
    let cut = work.join(format!("range-cut.{}", preset.container()));
    let vf = format!("trim=start_frame={}:end_frame={},setpts=PTS-STARTPTS,fps={fps}", a - first, b - first);
    let o = crate::lifecycle::output(&mut preset.burn_cmd(&joined, &vf, &cut), "ffmpeg range cut", cancel)?;
    anyhow::ensure!(o.status.success(), "E_RANGE: cutting the range failed: {}", String::from_utf8_lossy(&o.stderr).trim());
    Ok(vec![cut])
}
