//! The project's audio for the final mux: mixed, loudness-measured and encoded once per set of audio inputs, then kept
//! in the render cache, so a re-render whose audio did not change only copies the encoded stream (a 60 s mix cost
//! about 0.9 s to mix and 1.5 s to encode on every render before, cache hit or not).

use super::*;

/// Mix the project's audio over `total_frames` and measure (and, when the preset asks, normalise) its loudness:
/// the WAV with its PCM hash, and the loudness report; `None` and null without audio. EBU R128 loudness is always
/// measured and reported (OD-39).
pub(crate) fn mix_project_audio(
    p: &Project,
    dir: &Path,
    total_frames: u64,
    preset: &OutputPreset,
    work: &Path,
    cancel: &crate::lifecycle::CancelToken,
) -> Result<(Option<(PathBuf, String)>, Value)> {
    let audio_inputs: Vec<AudioInput> =
        p.audio.iter().map(|a| AudioInput { path: dir.join(&a.src), start_frame: a.start_frame, gain_db: a.gain_db }).collect();
    let audio = encode::mix_audio(&audio_inputs, p.fps_int(), total_frames, &work.join("audio.wav"), cancel)?;
    Ok(match audio {
        Some((wav, hash)) => match encode::apply_loudness(&wav, &preset.audio.loudness, preset.container() != "mov", work, cancel)? {
            (Some(norm), rep) => {
                let h = encode::pcm_hash(&norm, cancel)?;
                (Some((norm, h)), rep)
            }
            (None, rep) => (Some((wav, hash)), rep),
        },
        None => (None, Value::Null),
    })
}

/// Every input of the mixed and encoded audio track; `None` when the project has no audio.
fn audio_key_inputs(p: &Project, dir: &Path, env: &Env, plan: &Plan) -> Result<Option<Value>> {
    if p.audio.is_empty() {
        return Ok(None);
    }
    let (total_frames, preset) = (plan.total_frames, &plan.preset);
    let inputs = p
        .audio
        .iter()
        .map(|a| Ok(json!({ "src": hash_file(&dir.join(&a.src))?, "start_frame": a.start_frame, "gain_db": a.gain_db })))
        .collect::<Result<Vec<_>>>()?;
    Ok(Some(json!({
        "v": VER, "schema": KEY_SCHEMA, "unit": "audio_track", "inputs": inputs, "fps": p.fps_int(), "frames": total_frames,
        "audio": format!("{:?}", preset.audio), "tp_headroom": encode::LOSSY_TP_HEADROOM_DB, "container": preset.container(), "ffmpeg": env.ffmpeg_build_id,
    })))
}

/// The cache key of the project's audio track (`render --plan` reports it, so a shared cache can carry the mix too).
pub(crate) fn audio_key(p: &Project, dir: &Path, env: &Env, plan: &Plan) -> Result<Option<String>> {
    Ok(audio_key_inputs(p, dir, env, plan)?.map(|v| h(&v)))
}

/// The output's audio stream, encoded (`encode::encode_audio_track`), with the PCM hash of the mix and the loudness
/// report. The cache key covers every input of the mix and the encode: the audio files' bytes, their placement and
/// gain, the timeline length, the preset's audio settings and container, and the FFmpeg build.
/// `fresh` (`--fresh`): mix again even when the cache holds the track (the new one is stored).
#[expect(clippy::too_many_arguments, reason = "the export's pieces, each used once")]
pub(super) fn audio_track(
    p: &Project,
    dir: &Path,
    env: &Env,
    plan: &Plan,
    cache: Option<&Cache>,
    fresh: bool,
    work: &Path,
    cancel: &crate::lifecycle::CancelToken,
) -> Result<(Option<(PathBuf, String)>, Value)> {
    let Some(key_inputs) = audio_key_inputs(p, dir, env, plan)? else { return Ok((None, Value::Null)) };
    let (total_frames, preset) = (plan.total_frames, &plan.preset);
    let key = h(&key_inputs);
    if let Some((e, blob)) = cache.filter(|_| !fresh).and_then(|c| c.get(&key))
        && let Some(pcm) = e.inputs["pcm"].as_str()
    {
        return Ok((Some((blob, pcm.to_string())), e.inputs["loudness"].clone()));
    }
    let (mix, loudness) = mix_project_audio(p, dir, total_frames, preset, work, cancel)?;
    let Some((wav, pcm)) = mix else { return Ok((None, loudness)) };
    let track = encode::encode_audio_track(&wav, preset, work, cancel)?;
    if let Some(c) = cache {
        let blob = c.put_file(&track)?;
        let mut inputs = key_inputs;
        inputs["pcm"] = pcm.clone().into();
        inputs["loudness"] = loudness.clone();
        let e = Entry { schema: KEY_SCHEMA.into(), blob, frames: Vec::new(), stateful: false, inputs, head: Vec::new(), tail: Vec::new() };
        c.put(&key, &e)?;
    }
    Ok((Some((track, pcm)), loudness))
}
