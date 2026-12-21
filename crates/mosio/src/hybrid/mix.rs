use super::*;

/// Native audio mix of the whole timeline (legacy `audio` entries, audio tracks, and video clips' own audio).
/// Source audio each (file, tempo) pair must provide: the latest used source second (bounded decode).
pub(super) fn audio_needs(p: &Project, tl: &Timeline) -> HashMap<(String, Rational), Rational> {
    let mut need: HashMap<(String, Rational), Rational> = HashMap::new();
    let mut put = |src: &str, tempo: Rational, until: Rational| {
        let e = need.entry((src.to_string(), tempo)).or_insert(Rational::ZERO);
        if until.cmp_ge(*e) {
            *e = until;
        }
    };
    for a in &p.audio {
        put(&a.src, Rational::int(1), Rational::new(tl.total.saturating_sub(a.start_frame as u64) as i128, p.fps_int() as i128));
    }
    for rc in &tl.clips {
        let wants = rc.track_kind == "audio" || rc.clip.audio.unwrap_or(true);
        let has = match &rc.source {
            Source::Video { info, .. } | Source::AudioOnly { info } => info.audio.is_some(),
            _ => false,
        };
        if wants && has && rc.speed.num != 0 {
            put(&rc.clip.src, rc.speed, rc.source_time_of(rc.clip.frames, p.fps_int()));
        }
    }
    need
}

/// The preflight record in render.json. Available memory that could not be measured (no `/proc/meminfo`: Windows,
/// macOS) is `null` with a note, never a made-up number, and the memory check is skipped.
pub(super) fn preflight_info(need: f64, sources: f64, mix: f64, avail: Option<f64>) -> Value {
    let mut info = json!({ "estimated_bytes": need as u64, "available_bytes": avail.map(|a| a as u64),
        "sources_bytes": sources as u64, "mix_bytes": mix as u64 });
    if avail.is_none() {
        info["available_note"] = json!("available memory is not measured on this platform; the memory check was skipped");
    }
    info
}

/// A project whose only native media is audio tracks (no video track, no captions, nothing past the scenes): its
/// pictures render like any scene project and only its audio is the timeline's.
pub fn audio_only(p: &Project) -> bool {
    !p.tracks.is_empty() && p.captions.is_empty() && scene_pictures(p)
}

/// A timeline whose pictures are the scenes alone (no video track, nothing past the scenes): audio tracks and
/// captions only.
pub fn scene_pictures(p: &Project) -> bool {
    p.is_hybrid() && p.tracks.iter().all(|t| t.kind == "audio") && p.tracks_end() <= p.scene_program_frames() && !p.scenes.is_empty()
}

/// The mixed WAV and its PCM hash, the loudness report and the audio report of [`timeline_audio`].
pub type TimelineAudio = (Option<(PathBuf, String)>, Value, Value);

/// The timeline's audio for an [`audio_only`] project rendered by the scene pipeline: the same mix, PCM hash and
/// loudness step as a hybrid render (`run::export`), as `(wav + pcm hash, loudness report, audio report)`.
pub fn timeline_audio(
    p: &Project,
    dir: &Path,
    preset: &OutputPreset,
    work: &Path,
    cancel: &crate::lifecycle::CancelToken,
) -> Result<TimelineAudio> {
    let tl = resolve(p, dir)?;
    let preflight = audio_preflight(p, &tl)?;
    let Some((m, info)) = mix_timeline(p, dir, &tl)? else { return Ok((None, Value::Null, Value::Null)) };
    crate::lifecycle::checkpoint(cancel, "audio")?;
    let pcm = audio::to_s16(&m);
    let wav = work.join("audio.wav");
    audio::write_wav(&pcm, &wav)?;
    let hash = blake3::hash(&pcm).to_hex().to_string();
    let (a, loudness) = match encode::apply_loudness(&wav, &preset.audio.loudness, preset.container() != "mov", work, cancel)? {
        (Some(norm), rep) => {
            let h = encode::pcm_hash(&norm, cancel)?;
            ((norm, h), rep)
        }
        (None, rep) => ((wav, hash), rep),
    };
    Ok((Some(a), loudness, json!({ "mix": info, "preflight": preflight, "path": "scene pipeline (a timeline without video)" })))
}

/// Memory the native mix will need (bytes), estimated before any video window renders: decoded sources
/// (stereo f32, after time stretch) + the f64 accumulator + the f32 mix + s16 PCM + WAV buffer.
pub fn audio_preflight(p: &Project, tl: &Timeline) -> Result<Value> {
    let total = audio::frame_to_sample(tl.total, p.fps_int()) as f64;
    // Each decoded source stays resident (f32 stereo). While one source decodes, its PCM briefly exists three times
    // (FFmpeg's stdout bytes, the f32 copy, and the shifted copy), so the peak is 3× the largest source plus 1× every
    // other one (a streaming mixer would remove this, tracked as P2).
    let mut sizes: Vec<f64> = audio_needs(p, tl)
        .into_iter()
        .map(|((_, tempo), until)| (until.f64() + 1.0) / tempo.f64() * audio::RATE as f64 * 2.0 * 4.0)
        .collect();
    sizes.sort_by(|a, b| b.total_cmp(a));
    let sources = sizes.iter().sum::<f64>() + 2.0 * sizes.first().copied().unwrap_or(0.0);
    let mix = total * 2.0 * (8.0 + 4.0 + 2.0 + 2.0);
    let need = sources + mix;
    let avail = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|m| m.lines().find(|l| l.starts_with("MemAvailable:")).and_then(|l| l.split_whitespace().nth(1)?.parse::<f64>().ok()))
        .map(|kb| kb * 1024.0);
    let info = preflight_info(need, sources, mix, avail);
    if let Some(avail) = avail.filter(|a| need > a * 0.6) {
        bail!(
            "E_AUDIO_MEMORY: the audio mix needs about {} MB, {} MB are available (shorten the timeline or the audio sources)",
            (need / 1e6) as u64,
            (avail / 1e6) as u64
        );
    }
    if total * 4.0 + 36.0 > u32::MAX as f64 {
        bail!("E_AUDIO_TOO_LONG: {} s of 48 kHz stereo s16 exceeds the WAV size limit", (total / audio::RATE as f64) as u64);
    }
    Ok(info)
}

/// Native audio mix of the whole timeline (legacy `audio` entries, audio tracks, and video clips' own audio).
pub fn mix_timeline(p: &Project, dir: &Path, tl: &Timeline) -> Result<Option<(Vec<f32>, Value)>> {
    let total = audio::frame_to_sample(tl.total, p.fps_int());
    let needs = audio_needs(p, tl);
    let mut decoded: HashMap<(String, Rational), Arc<Vec<f32>>> = HashMap::new();
    let mut get = |src: &str, tempo: Rational| -> Result<Arc<Vec<f32>>> {
        if let Some(v) = decoded.get(&(src.to_string(), tempo)) {
            return Ok(v.clone());
        }
        crate::lifecycle::checkpoint(crate::lifecycle::global(), "audio")?;
        let path = dir.join(src);
        let (info, _) = media::probe(&path)?;
        let a = info.audio.as_ref().ok_or_else(|| anyhow!("E_MEDIA_NO_AUDIO: {src}"))?;
        let until = needs.get(&(src.to_string(), tempo)).copied();
        let v = Arc::new(audio::decode(&path, Some(a.stream), a.channels, a.start_us, tempo, until)?);
        decoded.insert((src.to_string(), tempo), v.clone());
        Ok(v)
    };
    let mut clips = Vec::new();
    let mut tracks = Vec::new();
    for a in &p.audio {
        let s = get(&a.src, Rational::int(1))?;
        let start = audio::frame_to_sample(a.start_frame as u64, p.fps_int());
        clips.push(AClip {
            id: a.id.clone(),
            track: "audio".into(),
            len: (s.len() as u64 / 2).min(total.saturating_sub(start)),
            source: s,
            start,
            source_in: 0,
            gain: audio::db(a.gain_db),
            fade_in: 0,
            fade_out: 0,
            fade_in_curve: Curve::Linear,
            fade_out_curve: Curve::Linear,
            muted: false,
        });
    }
    for t in &p.tracks {
        tracks.push(TrackMix { id: t.id.clone(), gain_db: t.gain_db, mute: t.mute, solo: t.solo, duck: t.duck.clone() });
    }
    for rc in &tl.clips {
        let c = &rc.clip;
        let has_audio = match &rc.source {
            Source::Video { info, .. } | Source::AudioOnly { info } => info.audio.is_some(),
            _ => false,
        };
        let wants = if rc.track_kind == "audio" { true } else { c.audio.unwrap_or(true) };
        if !has_audio || !wants {
            if rc.track_kind == "audio" && !has_audio {
                bail!("E_MEDIA_NO_AUDIO: clip '{}' on audio track has no audio stream", c.id);
            }
            continue;
        }
        if rc.speed.num == 0 {
            continue; // freeze frame: silence
        }
        let s = get(&c.src, rc.speed)?;
        let start = audio::frame_to_sample(c.start as u64, p.fps_int());
        let end = audio::frame_to_sample(c.start as u64 + c.frames as u64, p.fps_int());
        // source_in is in source seconds; after time stretch by `speed` it sits at source_in / speed
        let sin = rc.source_in.div(rc.speed).mul(Rational::int(audio::RATE as i64)).round().max(0) as u64;
        let fade = |frames: u32| audio::frame_to_sample(frames as u64, p.fps_int());
        clips.push(AClip {
            id: c.id.clone(),
            track: rc.track_id.clone(),
            source: s,
            start,
            len: end - start,
            source_in: sin,
            gain: audio::db(c.gain_db),
            fade_in: fade(c.fade_in.max(c.transition.as_ref().filter(|t| t.kind == "crossfade").map_or(0, |t| t.frames))),
            fade_out: fade(c.fade_out),
            fade_in_curve: Curve::EqualPower,
            fade_out_curve: Curve::EqualPower,
            muted: c.mute,
        });
    }
    if clips.is_empty() {
        return Ok(None);
    }
    let xf = audio::auto_crossfades(&mut clips);
    let mix = audio::mix(&clips, &tracks, total);
    let info = json!({ "clips": clips.iter().map(|c| json!({ "id": c.id, "track": c.track, "start_sample": c.start, "samples": c.len, "source_in_sample": c.source_in, "muted": c.muted })).collect::<Vec<_>>(),
        "crossfades": xf.iter().map(|(a, b, n)| json!({ "from": a, "to": b, "samples": n })).collect::<Vec<_>>(), "samples": total, "rate": audio::RATE });
    Ok(Some((mix, info)))
}

#[cfg(test)]
mod preflight_tests {
    use super::*;

    /// Unmeasured memory (Windows, macOS) is `null` with a note, never u64::MAX.
    #[test]
    fn unmeasured_memory_is_null_with_a_note() {
        let v = preflight_info(10.0, 4.0, 6.0, None);
        assert!(v["available_bytes"].is_null(), "{v}");
        assert!(v["available_note"].as_str().is_some_and(|s| s.contains("not measured")), "{v}");
        let v = preflight_info(10.0, 4.0, 6.0, Some(2048.0));
        assert_eq!(v["available_bytes"], 2048);
        assert!(v.get("available_note").is_none(), "{v}");
        assert_ne!(v["available_bytes"], u64::MAX);
    }
}
