//! Timeline resolution: clips, layers and what is visible at each frame.

use super::*;

// ---------------------------------------------------------------- timeline resolution

#[derive(Clone)]
pub enum Source {
    Video { info: Arc<MediaInfo>, index: Arc<FrameIndex> },
    Image { info: Arc<MediaInfo>, index: Arc<FrameIndex> },
    Sequence { art: Arc<Artifact>, dir: PathBuf },
    AudioOnly { info: Arc<MediaInfo> },
}

#[derive(Clone)]
pub struct RClip {
    pub clip: Clip,
    pub track: usize,
    pub track_id: String,
    pub track_kind: String,
    pub z: i32,
    pub order: usize,
    pub source: Source,
    pub source_in: Rational,
    pub speed: Rational,
    pub alpha: Alpha,
    /// full-resolution source display size
    pub src_size: (u32, u32),
    /// decode size and the placement for it
    pub dec_size: (u32, u32),
    pub placement: Placement,
    pub content_id: String,
    /// the clip's colour correction (None: no grade, or one that changes nothing)
    pub grade: Option<crate::grade::GradeLut>,
    /// animated transform (empty: `placement` holds for every frame)
    pub keys: Vec<crate::keyframes::Key>,
    /// canvas size and decode scale (dec_size / src_size), to place a keyed frame
    pub canvas: (u32, u32),
    pub dec_k: f64,
}

impl RClip {
    /// Source frame for clip-local frame k: sampled at the middle of the output frame interval (the same rule as
    /// the page runtime's `<video>` seek and the SDK's `mediaSeekSeconds`), last frame at or before that time.
    pub fn source_frame(&self, k: u32, fps: u32) -> usize {
        let t = self.source_in.add(Rational::new(2 * k as i128 + 1, 2 * fps as i128).mul(self.speed));
        match &self.source {
            Source::Video { index, .. } => index.frame_at(t),
            Source::Image { .. } | Source::AudioOnly { .. } => 0,
            Source::Sequence { art, .. } => art.frame_at(t) as usize,
        }
    }
    pub fn source_time_of(&self, k: u32, fps: u32) -> Rational {
        self.source_in.add(Rational::new(k as i128, fps as i128).mul(self.speed))
    }
    pub(super) fn opacity_at(&self, k: u32) -> f32 {
        let c = &self.clip;
        let mut o = c.opacity.unwrap_or(1.0) as f32;
        if c.fade_in > 0 && k < c.fade_in {
            o *= (k + 1) as f32 / (c.fade_in + 1) as f32;
        }
        if c.fade_out > 0 && c.frames - k <= c.fade_out {
            o *= (c.frames - k) as f32 / (c.fade_out + 1) as f32;
        }
        if let Some(t) = &c.transition
            && t.kind == "crossfade"
            && k < t.frames
        {
            o *= (k + 1) as f32 / (t.frames + 1) as f32;
        }
        o
    }
    /// With `retime: blend`: the two source frames around clip-local frame k and the second one's weight in 1/256.
    /// The output frame's start instant on the source timeline lies between source frame `i` (at or before it) and
    /// `i + 1`; the weight is the distance from `i`. Weight 0 (same rate, aligned) is exactly frame `i`.
    pub fn blend_at(&self, k: u32, fps: u32) -> Option<(usize, usize, u32)> {
        if self.clip.retime.as_deref() != Some("blend") {
            return None;
        }
        let Source::Video { index, .. } = &self.source else { return None };
        let t = self.source_time_of(k, fps);
        let i = index.frame_at(t);
        if i + 1 >= index.len() {
            return Some((i, i, 0));
        }
        let (ti, tj) = (index.time(i).f64(), index.time(i + 1).f64());
        let u = ((t.f64() - ti) / (tj - ti)).clamp(0.0, 1.0);
        Some((i, i + 1, (u * 256.0).round() as u32))
    }
    /// Where clip-local frame k lands: the fixed placement, or the animated transform at k.
    pub fn placement_at(&self, k: u32) -> Placement {
        if self.keys.is_empty() {
            return self.placement;
        }
        let t = crate::keyframes::at(&self.keys, k);
        let fit = self.clip.fit.as_deref().unwrap_or("contain");
        let p = place(self.canvas.0, self.canvas.1, self.src_size.0, self.src_size.1, self.clip.crop.as_ref(), fit, Some(&t));
        if self.dec_k == 1.0 { p } else { p.prescaled(self.dec_k) }
    }
    pub(super) fn reveal_at(&self, k: u32, w: u32) -> Option<f64> {
        let t = self.clip.transition.as_ref()?;
        (t.kind == "wipe-left" && k < t.frames).then(|| w as f64 * (t.frames - k) as f64 / (t.frames + 1) as f64)
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LayerRef {
    Html {
        scene: usize,
        f: u32,
    },
    HtmlBlend {
        a: usize,
        fa: u32,
        b: usize,
        fb: u32,
        effect: String,
        k: u32,
        n: u32,
    },
    /// `k`: the clip-local frame (for an animated transform)
    Clip {
        clip: usize,
        src: usize,
        k: u32,
        opacity: f32,
        reveal: Option<f64>,
    },
    Captions {
        track: usize,
    },
}

pub struct Timeline {
    pub total: u64,
    pub program: u64,
    pub html_z: i32,
    pub clips: Vec<RClip>,
    pub cues: Vec<Option<Vec<Cue>>>,
    pub fps: u32,
    pub width: u32,
    /// (scene index, scene start frame on the global timeline)
    pub(super) scene_starts: Vec<u64>,
    pub(super) transitions: Vec<(usize, u32, String)>,
}

pub(super) fn even(v: f64) -> u32 {
    ((v.round() as u32).max(2) + 1) & !1
}

pub fn resolve(p: &Project, dir: &Path) -> Result<Timeline> {
    resolve_for(p, dir, (p.width, p.height))
}

/// [`resolve`] with the captions laid out for `caption_canvas` instead of the project's own size: the half-size draft
/// keeps the pages and line breaks of the full-size render.
pub fn resolve_for(p: &Project, dir: &Path, caption_canvas: (u32, u32)) -> Result<Timeline> {
    let mut clips = Vec::new();
    let mut probes: HashMap<String, (Arc<MediaInfo>, Option<Arc<FrameIndex>>)> = HashMap::new();
    let (w, hh) = (p.width, p.height);
    for (ti, t) in p.tracks.iter().enumerate() {
        for (ci, c) in t.clips.iter().enumerate() {
            let path = dir.join(&c.src);
            let source_in = c.source_in.as_ref().map(Rational::from_json).transpose()?.unwrap_or(Rational::ZERO);
            let speed = c.speed.as_ref().map(Rational::from_json).transpose()?.unwrap_or(Rational::int(1));
            let is_manifest = c.src.ends_with("artifact.json")
                || (c.src.ends_with("manifest.json") && std::fs::read_to_string(&path).is_ok_and(|t| t.contains("mosio.render-artifact/")));
            let (source, src_size, content_id, src_alpha) = if is_manifest {
                let (a, v) = artifact::validate(&path, true)?;
                if !v.ok {
                    let e = &v.errors[0];
                    bail!("{}: clip '{}': {}", e["code"].as_str().unwrap_or("E_ARTIFACT"), c.id, e["message"].as_str().unwrap_or(""));
                }
                let size = (a.width, a.height);
                let alpha = match a.alpha.as_str() {
                    "premultiplied" => Alpha::Premultiplied,
                    "opaque" => Alpha::Ignore,
                    _ => Alpha::Straight,
                };
                // the cache identity is the content: pixels, geometry, format, alpha, colour
                let id = a.content_key.clone();
                (Source::Sequence { art: Arc::new(a), dir: path.parent().unwrap().to_path_buf() }, size, id, alpha)
            } else {
                let (info, index) = match probes.get(&c.src) {
                    Some(x) => x.clone(),
                    None => {
                        let (i, x) = media::probe(&path).with_context(|| format!("clip '{}' ({})", c.id, c.src))?;
                        let v = (Arc::new(i), x.map(Arc::new));
                        probes.insert(c.src.clone(), v.clone());
                        v
                    }
                };
                let id = info.blake3.clone();
                match (&info.video, index) {
                    (Some(v), Some(ix)) => {
                        if v.hdr {
                            bail!(
                                "E_MEDIA_HDR_UNSUPPORTED: clip '{}' is HDR ({}); the SDR baseline does not tone-map",
                                c.id,
                                v.color.transfer
                            );
                        }
                        let size = (v.width, v.height);
                        let a = if v.alpha { Alpha::Straight } else { Alpha::Ignore };
                        if info.kind == "image" {
                            (Source::Image { info: info.clone(), index: ix }, size, id, a)
                        } else {
                            (Source::Video { info: info.clone(), index: ix }, size, id, a)
                        }
                    }
                    _ => {
                        ensure!(t.kind == "audio", "E_MEDIA_NO_VIDEO: clip '{}' on video track '{}' has no picture", c.id, t.id);
                        (Source::AudioOnly { info: info.clone() }, (0, 0), id, Alpha::Ignore)
                    }
                }
            };
            let alpha = match c.alpha.as_deref() {
                Some("straight") => Alpha::Straight,
                Some("premultiplied") => Alpha::Premultiplied,
                Some("ignore") => Alpha::Ignore,
                _ => src_alpha,
            };
            let fit = c.fit.clone().unwrap_or_else(|| "contain".into());
            let keys = if t.kind == "video" { crate::keyframes::resolve(&c.transform_keys, c.transform.as_ref()) } else { Vec::new() };
            let full = if t.kind == "video" {
                place(w, hh, src_size.0, src_size.1, c.crop.as_ref(), &fit, keys.first().map(|k| &k.t).or(c.transform.as_ref()))
            } else {
                place(w, hh, 1, 1, None, "none", None)
            };
            // decode at (about) the size it is shown, so FFmpeg's bicubic scaler does large downscales instead of
            // the compositor's bilinear sampling. Sequences are composited at their own size. An animated clip
            // decodes for its largest scale, so a push-in never magnifies a downscaled frame.
            let s = keys
                .iter()
                .map(|k| place(w, hh, src_size.0, src_size.1, c.crop.as_ref(), &fit, Some(&k.t)).output_scale())
                .fold(full.output_scale(), f64::max);
            let (dec_size, placement) = if t.kind == "video" && s < 0.95 && fit != "fill" && !matches!(source, Source::Sequence { .. }) {
                let (dw, dh) = (even(src_size.0 as f64 * s), even(src_size.1 as f64 * s));
                let k = dw as f64 / src_size.0 as f64;
                ((dw, dh), full.prescaled(k))
            } else {
                (src_size, full)
            };
            clips.push(RClip {
                clip: c.clone(),
                track: ti,
                track_id: t.id.clone(),
                track_kind: t.kind.clone(),
                z: t.z,
                order: ci,
                source,
                source_in,
                speed,
                alpha,
                src_size,
                dec_size,
                placement,
                content_id,
                grade: c.grade.as_ref().and_then(|g| crate::grade::GradeLut::new(g, alpha)),
                dec_k: dec_size.0 as f64 / src_size.0.max(1) as f64,
                keys,
                canvas: (w, hh),
            });
        }
    }
    let cues = p.captions.iter().map(|c| captions::load(dir, c, caption_canvas.0, caption_canvas.1)).collect::<Result<Vec<_>>>()?;
    let mut scene_starts = Vec::new();
    let mut at = 0u64;
    let mut transitions = Vec::new();
    for (i, s) in p.scenes.iter().enumerate() {
        scene_starts.push(at);
        let t = p.scenes.get(i + 1).and_then(|n| p.transitions.iter().find(|t| t.from == s.id && t.to == n.id));
        at += (s.frames as u64).saturating_sub(t.map_or(0, |t| t.frames as u64));
        if let Some(t) = t {
            transitions.push((i, t.frames, t.effect().to_string()));
        }
    }
    Ok(Timeline {
        total: p.total_frames(),
        program: p.scene_program_frames(),
        html_z: p.html_layer.as_ref().map_or(0, |l| l.z),
        clips,
        cues,
        fps: p.fps_int(),
        width: w,
        scene_starts,
        transitions,
    })
}

impl Timeline {
    /// The ordered layer stack at global frame f (bottom first). Ties at equal z: media tracks in declaration
    /// order, then the HTML program, then captions.
    pub fn layers_at(&self, p: &Project, f: u64) -> Vec<(i32, u8, usize, usize, LayerRef)> {
        let mut out = Vec::new();
        for (ci, c) in self.clips.iter().enumerate() {
            if c.track_kind != "video" || f < c.clip.start as u64 || f >= c.clip.start as u64 + c.clip.frames as u64 {
                continue;
            }
            let k = (f - c.clip.start as u64) as u32;
            let op = c.opacity_at(k);
            if op <= 0.0 {
                continue;
            }
            out.push((
                c.z,
                0,
                c.track,
                c.order,
                LayerRef::Clip { clip: ci, src: c.source_frame(k, self.fps), k, opacity: op, reveal: c.reveal_at(k, self.width) },
            ));
        }
        if f < self.program && !p.scenes.is_empty() {
            let i = self.scene_starts.iter().rposition(|&s| s <= f).unwrap_or(0);
            let local = (f - self.scene_starts[i]) as u32;
            let html = match self.transitions.iter().find(|t| t.0 == i) {
                Some((_, n, effect)) if local >= p.scenes[i].frames - n => {
                    let k = local - (p.scenes[i].frames - n);
                    LayerRef::HtmlBlend { a: i, fa: local, b: i + 1, fb: k, effect: effect.clone(), k, n: *n }
                }
                _ => LayerRef::Html { scene: i, f: local },
            };
            out.push((self.html_z, 1, 0, 0, html));
        }
        for (ti, c) in p.captions.iter().enumerate() {
            let visible = match &self.cues[ti] {
                Some(cues) => !captions::cues_in(cues, self.fps, c.offset_frames, f, f + 1).is_empty(),
                None => true,
            };
            if visible {
                out.push((c.z, 2, ti, 0, LayerRef::Captions { track: ti }));
            }
        }
        out.sort_by_key(|x| (x.0, x.1, x.2, x.3));
        out
    }
}
