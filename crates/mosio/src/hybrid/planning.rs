//! Planning: windows, stream-copy checks and the hybrid plan.

use super::*;

// ---------------------------------------------------------------- planning

#[derive(Debug, Clone, Serialize)]
pub struct Window {
    pub id: String,
    pub start: u64,
    pub end: u64,
    pub key: String,
    #[serde(skip)]
    pub inputs: Value,
    pub status: String,
    /// reuse | stream_copy | composite
    pub path: String,
    pub layers: Vec<String>,
    pub requires: Value,
    pub reason: String,
    pub stream_copy: Value,
}

pub struct HybridPlan {
    pub tl: Timeline,
    pub windows: Vec<Window>,
    pub scene_keys: Vec<String>,
    pub scene_inputs: Vec<Value>,
    pub preset: OutputPreset,
    pub ctxs: Vec<SceneCtx>,
    pub bg: [u8; 4],
    pub reference_extradata: Option<String>,
    /// the halved project the native side renders for the built-in draft ([`draft_half`]); None at 1x
    pub media: Option<Project>,
    /// the size the pages and captions are laid out for: the project's own, also when `media` is halved
    pub layout: (u32, u32),
}

pub(super) fn layer_desc(tl: &Timeline, scene_keys: &[String], l: &LayerRef) -> Value {
    match l {
        LayerRef::Html { scene, f } => json!({ "id": "html", "run": scene_keys[*scene], "f": f }),
        LayerRef::HtmlBlend { a, fa, b, fb, effect, k, n } => {
            json!({ "id": "html", "a": scene_keys[*a], "fa": fa, "b": scene_keys[*b], "fb": fb, "effect": effect, "k": k, "n": n })
        }
        LayerRef::Clip { clip, src, k, opacity, reveal } => {
            let c = &tl.clips[*clip];
            // a blended frame is identified by both source frames and the weight
            let i = match c.blend_at(*k, tl.fps) {
                Some((i, _, 0)) => json!(i),
                Some((i, j, w)) => json!([i, j, w]),
                None => json!(src),
            };
            json!({ "id": c.clip.id, "src": c.content_id, "i": i, "m": c.placement_at(*k).m.iter().map(|v| format!("{v:.9}")).collect::<Vec<_>>(),
                "rect": c.placement.rect, "dec": [c.dec_size.0, c.dec_size.1], "alpha": format!("{:?}", c.alpha), "op": format!("{opacity:.6}"), "reveal": reveal.map(|r| format!("{r:.4}")),
                "grade": c.grade.as_ref().map(|_| &c.clip.grade) })
        }
        LayerRef::Captions { track } => json!({ "id": format!("captions:{track}") }),
    }
}

/// Reference avcC/hvcC of the Mosio encoder for this preset and size: a stream copy is only allowed when the
/// source's codec private data is byte-identical (concat by stream copy needs one decoder configuration).
pub(super) fn reference_extradata(preset: &OutputPreset, w: u32, hgt: u32, fps: u32, cache: &Cache) -> Result<String> {
    let key = h(
        &json!({ "unit": "reference_extradata", "preset": preset.key(), "w": w, "h": hgt, "fps": fps, "ffmpeg": encode::ffmpeg_build_id()? }),
    );
    let marker = cache.root.join("ref-extradata").join(&key);
    if let Ok(s) = std::fs::read_to_string(&marker) {
        return Ok(s);
    }
    let tdir = crate::lifecycle::TempDir::new("mosio-work-")?;
    let tmp = tdir.path().join(format!("ref.{}", preset.container()));
    let mut e = SegmentEncoder::start(&tmp, w, hgt, fps, preset, crate::lifecycle::global().clone())?;
    let black = vec![0u8; (w as usize).saturating_mul(hgt as usize).saturating_mul(4)];
    for _ in 0..preset.gop_frames.min(4) {
        e.write(&black)?;
    }
    e.finish()?;
    let (info, _) = media::probe(&tmp)?;
    drop(tdir);
    let ed = info.video.and_then(|v| v.extradata_blake3).unwrap_or_default();
    cache.write_aux(&Path::new("ref-extradata").join(&key), ed.as_bytes())?;
    Ok(ed)
}

/// Stream-copy eligibility of one window. Every condition is checked; the first failing one is the reason.
pub(super) fn stream_copy_check(
    p: &Project,
    tl: &Timeline,
    range: (u64, u64),
    stacks: &[Vec<LayerRef>],
    preset: &OutputPreset,
    ref_ed: Option<&String>,
) -> Result<(usize, usize), String> {
    let mut clip = None;
    for (k, st) in stacks.iter().enumerate() {
        match st.as_slice() {
            [LayerRef::Clip { clip: c, src, opacity, reveal, .. }] => {
                if *opacity < 1.0 || reveal.is_some() {
                    return Err("opacity, fade or transition in the window".into());
                }
                match clip {
                    None => clip = Some((*c, *src)),
                    Some((c0, s0)) => {
                        if c0 != *c {
                            return Err("more than one clip in the window".into());
                        }
                        if *src != s0 + k {
                            return Err("source frames are not consecutive (speed, VFR or rate mismatch)".into());
                        }
                    }
                }
            }
            [] => return Err("empty frames (background only)".into()),
            _ => return Err("more than one layer (HTML, captions or several clips)".into()),
        }
    }
    let (ci, s0) = clip.ok_or("no clip")?;
    let c = &tl.clips[ci];
    let Source::Video { info, index } = &c.source else { return Err("not a video clip".into()) };
    let v = info.video.as_ref().unwrap();
    let n = (range.1 - range.0) as usize;
    let checks: [(bool, String); 9] = [
        (preset.codec == "h264" && v.codec == "h264", format!("codec {} vs preset {}", v.codec, preset.codec)),
        (v.pix_fmt == preset.pix_fmt, format!("pix_fmt {} vs {}", v.pix_fmt, preset.pix_fmt)),
        (
            (v.width, v.height) == (p.width, p.height) && v.rotation == 0,
            format!("size {}x{} rot {} vs {}x{}", v.width, v.height, v.rotation, p.width, p.height),
        ),
        (
            c.placement.integer_offset == Some((0, 0))
                && c.dec_size == c.src_size
                && c.grade.is_none()
                && c.keys.is_empty()
                && c.clip.retime.as_deref() != Some("blend"),
            "transform, crop, fit, grade, keyframes or blend change pixels".into(),
        ),
        (
            !v.vfr && v.avg_frame_rate == Rational::int(p.fps_int() as i64),
            format!("rate {} (vfr {}) vs {} fps", v.avg_frame_rate, v.vfr, p.fps_int()),
        ),
        (
            index.key[s0] && (s0 + n == index.len() || index.key.get(s0 + n).copied().unwrap_or(false)),
            "window does not start and end on source keyframes".into(),
        ),
        (
            v.color.matrix == "bt709" && v.color.range == "tv" && !v.color.assumed,
            format!("colour {}/{} (assumed {})", v.color.matrix, v.color.range, v.color.assumed),
        ),
        (
            ref_ed.is_some() && v.extradata_blake3.as_ref() == ref_ed,
            "codec configuration (SPS/PPS) differs from the Mosio encoder's".into(),
        ),
        (preset.scale == 1.0, "preset scale".into()),
    ];
    for (ok, why) in checks {
        if !ok {
            return Err(why);
        }
    }
    Ok((ci, s0))
}

pub fn plan(p: &Project, dir: &Path, env: &Env, cache: &Cache, opts: &Opts) -> Result<HybridPlan> {
    let mut preset = OutputPreset::from_project(&p.output, &opts.preset, p.fps_int())?;
    preset.hw = opts.hw.clone();
    // the built-in draft keeps its faster encode
    if opts.capture_requested == "fast" {
        preset.speed_up_for_draft();
    }
    if opts.fast {
        preset.make_fast();
    }
    // The built-in draft renders at half size when the project can be halved ([`draft_half`]): the pages keep their
    // layout and are captured at a device scale of 0.5, and everything native (decode, composite, encode) runs on the
    // halved project. Any other preset, and a project that cannot be halved, renders at 1x.
    let half = if preset.builtin_draft && !fast::enabled() { draft_half(p) } else { None };
    if half.is_none() && preset.builtin_draft {
        preset.scale = 1.0;
    }
    ensure!(half.is_some() || preset.scale == 1.0, "E_PRESET: hybrid projects render at 1x (preset scale {})", preset.scale);
    let layout = p;
    let p = half.as_ref().unwrap_or(p);
    let bg = parse_color(&p.background).ok_or_else(|| anyhow!("E_BACKGROUND: '{}' is not #RRGGBB[AA] or transparent", p.background))?;
    let tl = resolve_for(p, dir, (layout.width, layout.height))?;
    // HTML scene runs: page background transparent so footage below shows through
    let deps = crate::compile::all_deps(layout, dir)?;
    let mut pt = layout.clone();
    pt.background = "transparent".into();
    let mut scene_inputs = Vec::new();
    let mut scene_keys = Vec::new();
    let mut ctxs = Vec::new();
    for (i, s) in p.scenes.iter().enumerate() {
        let si = export::scene_key_inputs(&pt, dir, i, &deps[&s.id], env, &preset, &opts.capture)?;
        let inputs = json!({ "v": HVER, "schema": KEY_SCHEMA, "unit": "scene_frames", "scene": si, "scene_frames": s.frames });
        scene_keys.push(h(&inputs));
        scene_inputs.push(inputs);
        let mut c = SceneCtx::new(&pt, s, &deps[&s.id], preset.scale, opts.timeout_ms, &opts.capture);
        c.transparent = true;
        c.capture = opts.capture.clone();
        ctxs.push(c);
    }
    let enc = json!({ "preset": preset.key(), "ffmpeg": env.ffmpeg_build_id });

    let gop = preset.gop_frames.max(1) as u64;
    let prev: HashMap<String, Value> = std::fs::read(dir.join(".mosio/last-render.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v["windows"].as_array().cloned())
        .map(|a| a.into_iter().filter_map(|s| Some((s["id"].as_str()?.to_string(), s["inputs"].clone()))).collect())
        .unwrap_or_default();
    let ref_ed = if tl.clips.iter().any(|c| matches!(c.source, Source::Video { .. })) && preset.codec == "h264" {
        Some(reference_extradata(&preset, p.width, p.height, p.fps_int(), cache)?)
    } else {
        None
    };
    let mut windows = Vec::new();
    let mut ws = 0u64;
    while ws < tl.total {
        let we = (ws + gop).min(tl.total);
        let mut frames = Vec::new();
        let mut stacks = Vec::new();
        let mut kinds = BTreeSet::new();
        for f in ws..we {
            let st: Vec<LayerRef> = tl.layers_at(p, f).into_iter().map(|x| x.4).collect();
            for l in &st {
                kinds.insert(match l {
                    LayerRef::Html { .. } | LayerRef::HtmlBlend { .. } => "html",
                    LayerRef::Clip { clip, .. } => match tl.clips[*clip].source {
                        Source::Video { .. } => "video",
                        Source::Image { .. } => "image",
                        Source::Sequence { .. } => "external_sequence",
                        Source::AudioOnly { .. } => "audio",
                    },
                    LayerRef::Captions { .. } => "captions",
                });
            }
            frames.push(st.iter().map(|l| layer_desc(&tl, &scene_keys, l)).collect::<Vec<_>>());
            stacks.push(st);
        }
        let caps: Vec<Value> = p
            .captions
            .iter()
            .enumerate()
            .map(|(ti, c)| -> Result<Value> {
                let fonts: BTreeMap<&String, String> = c.fonts.iter().map(|f| Ok((f, hash_file(&dir.join(f))?))).collect::<Result<_>>()?;
                let families = captions::check_font(dir, c)?;
                let renderer = if captions::is_words(c) {
                    format!("mosio-ass-script-v1+libass-ass-filter+{}", captions::WORD_RENDERER)
                } else {
                    "mosio-ass-script-v1+libass-ass-filter".to_string()
                };
                let cues = match &tl.cues[ti] {
                    Some(cs) => json!(captions::cues_in(cs, p.fps_int(), c.offset_frames, ws, we)),
                    None => json!(hash_file(&dir.join(&c.src))?),
                };
                let mut v = json!({ "id": c.id, "style": c.style, "offset": c.offset_frames, "fonts": fonts, "families": families,
                    "font_isolation": "fontconfig-private-dir-v1", "renderer": renderer, "cues": cues, "z": c.z });
                // the half-size draft draws captions laid out for the full size: not the picture of a render whose
                // own size is this raster, so not its cache entry either
                if half.is_some() {
                    v["layout"] = json!([layout.width, layout.height]);
                }
                Ok(v)
            })
            .collect::<Result<_>>()?;
        // MOSIO_NO_STREAM_COPY=1: benchmark switch for equal-work comparisons (decode + composite + encode everything)
        let sc = if std::env::var("MOSIO_NO_STREAM_COPY").as_deref() == Ok("1") {
            Err("disabled by MOSIO_NO_STREAM_COPY".into())
        } else if kinds.contains("video") {
            stream_copy_check(p, &tl, (ws, we), &stacks, &preset, ref_ed.as_ref())
        } else {
            Err("no footage".into())
        };
        let mut inputs = json!({ "v": HVER, "schema": KEY_SCHEMA, "unit": "window", "size": [p.width, p.height], "fps": p.fps_int(),
            "background": p.background, "encoder": enc, "range_len": we - ws, "frames": frames, "captions": caps,
            // a copied window stores the source's packets, a composited one Mosio's encode: different bytes, different key
            "stream_copy": sc.is_ok(), });
        // the fast path's windows are different bytes: they never share a cache entry with the default path's
        if fast::enabled() {
            inputs["pipeline"] = json!("fast-1");
        }
        let key = h(&inputs);
        let id = format!("win:{:05}-{:05}", ws, we);
        let hit = !opts.no_cache && !opts.fresh && cache.get(&key).is_some();
        let mut win = Window {
            id: id.clone(),
            start: ws,
            end: we,
            key,
            inputs: inputs.clone(),
            status: if hit { "hit" } else { "miss" }.into(),
            path: String::new(),
            layers: kinds.iter().map(|s| s.to_string()).collect(),
            requires: json!({ "chromium": kinds.contains("html"), "decode": kinds.contains("video") || kinds.contains("image"),
                "external_artifact": kinds.contains("external_sequence"), "captions": kinds.contains("captions") }),
            reason: String::new(),
            stream_copy: Value::Null,
        };
        win.stream_copy = match &sc {
            Ok((c, s0)) => json!({ "eligible": true, "clip": tl.clips[*c].clip.id, "source_frame": s0 }),
            Err(why) => json!({ "eligible": false, "why": why }),
        };
        win.path = if hit {
            "reuse"
        } else if sc.is_ok() {
            "stream_copy"
        } else {
            "composite"
        }
        .into();
        win.reason = if hit {
            "cached (identical layer stack)".into()
        } else if opts.no_cache {
            "clean render requested".into()
        } else if opts.fresh {
            "fresh render requested (--fresh)".into()
        } else {
            match prev.get(&id) {
                None if prev.is_empty() => "no previous render".into(),
                None => "new window (timeline length changed)".into(),
                Some(old) => explain_window(old, &inputs).unwrap_or_else(|| "not in cache".into()),
            }
        };
        // identical layer stacks (a held still, a long freeze) share one unit: render it once
        if win.status == "miss"
            && let Some(first) = windows.iter().find(|x: &&Window| x.key == win.key && x.status == "miss")
        {
            win.path = "reuse".into();
            win.status = "dedup".into();
            win.reason = format!("identical to {} in this render (rendered once)", first.id);
        }
        windows.push(win);
        ws = we;
    }
    Ok(HybridPlan {
        tl,
        windows,
        scene_keys,
        scene_inputs,
        preset,
        ctxs,
        bg,
        reference_extradata: ref_ed,
        layout: (layout.width, layout.height),
        media: half,
    })
}

/// The project at half size, for the built-in draft: the canvas and every length given in output pixels are halved, so
/// the clips land where they do at full size. A `fit: "none"` clip is drawn at its source size, so its scale is
/// halved too, in the static transform and in every key that sets one. Captions are not touched here: they are laid
/// out for the full size and drawn smaller ([`HybridPlan::layout`]). `None` for a canvas whose halves are not even
/// (4:2:0 needs even sides).
pub(super) fn draft_half(p: &Project) -> Option<Project> {
    if !p.width.is_multiple_of(4) || !p.height.is_multiple_of(4) {
        return None;
    }
    let mut h = p.clone();
    (h.width, h.height) = (p.width / 2, p.height / 2);
    for c in h.tracks.iter_mut().flat_map(|t| t.clips.iter_mut()) {
        let unfitted = c.fit.as_deref() == Some("none");
        if unfitted && c.transform.is_none() {
            c.transform = Some(crate::project::Transform { x: 0.0, y: 0.0, scale: 1.0, rotation: 0.0 });
        }
        if let Some(t) = c.transform.as_mut() {
            (t.x, t.y) = (t.x / 2.0, t.y / 2.0);
            if unfitted {
                t.scale /= 2.0;
            }
        }
        for k in &mut c.transform_keys {
            (k.x, k.y) = (k.x.map(|v| v / 2.0), k.y.map(|v| v / 2.0));
            if unfitted {
                k.scale = k.scale.map(|v| v / 2.0);
            }
        }
    }
    Some(h)
}

/// Which layers changed, by id ("clip c2", "html", "captions:0"), instead of JSON paths.
pub(super) fn explain_window(old: &Value, new: &Value) -> Option<String> {
    let mut changed = BTreeSet::new();
    let (of, nf) = (old["frames"].as_array()?, new["frames"].as_array()?);
    for (a, b) in of.iter().zip(nf) {
        if a == b {
            continue;
        }
        let ids = |v: &Value| -> BTreeMap<String, Value> {
            v.as_array().into_iter().flatten().filter_map(|l| Some((l["id"].as_str()?.to_string(), l.clone()))).collect()
        };
        let (ia, ib) = (ids(a), ids(b));
        for k in ia.keys().chain(ib.keys()) {
            if ia.get(k) != ib.get(k) {
                changed.insert(if k == "html" { "html scene".to_string() } else { format!("layer {k}") });
            }
        }
        if ia.keys().collect::<Vec<_>>() != ib.keys().collect::<Vec<_>>() && changed.is_empty() {
            changed.insert("layer order".into());
        }
    }
    if old["captions"] != new["captions"] {
        changed.insert("captions in this range".into());
    }
    if changed.is_empty() {
        return export::explain(old, new);
    }
    Some(changed.into_iter().collect::<Vec<_>>().join("; ") + " changed")
}
