use super::*;

// ---------------------------------------------------------------- run

pub(super) struct Progress {
    pub(super) on: bool,
    pub(super) last: Instant,
    pub(super) total: u64,
}

impl Progress {
    pub(super) fn emit(&mut self, event: &str, done: u64, force: bool) {
        if !self.on || (!force && self.last.elapsed() < Duration::from_millis(100)) {
            return;
        }
        self.last = Instant::now();
        let _ = writeln!(std::io::stderr().lock(), "{}", json!({ "event": event, "frames_done": done, "frames_total": self.total }));
    }
}

pub(super) fn ram_gib() -> Option<u64> {
    let t = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kb: u64 = t.lines().find_map(|l| l.strip_prefix("MemTotal:"))?.split_whitespace().next()?.parse().ok()?;
    Some(kb / (1 << 20))
}

pub(super) fn default_out(input: &Path, ext: &str) -> PathBuf {
    let stem = input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "out".into());
    PathBuf::from(format!("{stem}-cutout{ext}"))
}

pub fn run(a: &CutoutArgs, lock_path: &Path) -> Result<Value> {
    let params = Params::from_args(a)?;
    let lock: Value = serde_json::from_str(&std::fs::read_to_string(lock_path)?).context("parsing toolchain.lock.json")?;
    let reg = Registry::from_lock(&lock)?;
    let spec = reg.resolve(&a.model)?.clone();
    let home = mosio_home(lock_path);
    let may_fetch = !offline(a);

    if a.fetch {
        ensure!(may_fetch, "E_CUTOUT_PARAM: --fetch needs the network, but --offline / MOSIO_OFFLINE is set");
        let inst = ensure_installed(&home, &reg, &spec, true, true)?;
        return Ok(
            json!({ "ok": true, "schema": SCHEMA, "fetched": inst.fetched, "runtime": format!("{} {}", reg.runtime.name, reg.runtime.version),
            "model": { "id": spec.id, "description": spec.description, "sha256": spec.sha256, "licence": spec.licence }, "home": home.join("cutout") }),
        );
    }
    let input =
        a.input.as_deref().ok_or_else(|| anyhow!("E_CUTOUT_PARAM: give an input file (or --fetch to install the runtime and model)"))?;

    // ---- input
    let (info, index) = media::probe(input)?;
    let video = info.video.clone().ok_or_else(|| anyhow!("E_MEDIA_NO_VIDEO: {} has no video stream", input.display()))?;
    let is_image = info.kind == "image";
    ensure!(
        !spec.still_only || is_image,
        "E_CUTOUT_PARAM: model {} is for single images only (it needs {} GiB of memory and seconds per frame); use --model portrait for video",
        spec.id,
        spec.min_ram_gib
    );
    ensure!(!(is_image && a.png), "E_CUTOUT_PARAM: an image input writes one PNG; --png is for video");
    if let Some(have) = ram_gib() {
        ensure!(
            have >= spec.min_ram_gib,
            "E_CUTOUT_MEMORY: model {} needs about {} GiB of RAM, this machine reports {have} GiB",
            spec.id,
            spec.min_ram_gib
        );
    }
    let (w, h) = (video.width, video.height);
    ensure!(w >= 32 && h >= 32 && (w as u64) * (h as u64) <= 8192 * 8192, "E_CUTOUT_PARAM: unsupported size {w}x{h}");
    let refiner = Refiner::new(w as usize, h as usize, &params)?; // validates the garbage matte boxes against the frame
    let png_dir = a.png && !is_image;
    let out = a.out.clone().unwrap_or_else(|| {
        default_out(
            input,
            if is_image {
                ".png"
            } else if png_dir {
                ""
            } else {
                ".webm"
            },
        )
    });
    if is_image {
        ensure!(out.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")), "E_CUTOUT_FORMAT: an image cutout is written as .png");
    } else if !png_dir {
        ensure!(
            out.extension().is_some_and(|e| e.eq_ignore_ascii_case("webm")),
            "E_CUTOUT_FORMAT: a video cutout is written as .webm (or a directory with --png)"
        );
    } else if out.read_dir().is_ok_and(|mut d| d.next().is_some()) {
        bail!("E_CUTOUT_PARAM: output directory {} is not empty", out.display());
    }
    if video.alpha {
        // a source that already has alpha is matted on its colour; say so
        eprintln!("W_CUTOUT_SOURCE_ALPHA: the input has an alpha channel; it is ignored");
    }

    // ---- cache (WebM only)
    let fp = fingerprint(&reg, a.threads);
    let mut warnings: Vec<Value> = Vec::new();
    let fps = if video.avg_frame_rate.num > 0 { video.avg_frame_rate } else { video.r_frame_rate };
    if video.vfr && !is_image {
        warnings.push(json!({ "code": "W_CUTOUT_VFR", "message": "variable frame rate source: the cutout is written at its average rate, so frame times can shift" }));
    }
    let cacheable = !a.no_cache && !png_dir && !is_image;
    let key = blake3::hash(
        json!({ "schema": KEY_SCHEMA, "op": "cutout.output/1", "input": info.blake3, "model_sha256": spec.sha256, "params": params,
            "fingerprint": fp, "encoder": ENCODER, "ffmpeg": crate::encode::ffmpeg_build_id().unwrap_or_default() })
        .to_string()
        .as_bytes(),
    )
    .to_hex()
    .to_string();
    let cache = cacheable.then(|| Cache::open(&home.join("cache/cutout"))).transpose()?;
    if let Some(c) = &cache
        && let Some((e, blob)) = c.get(&key)
        && let Some(mut res) = e.inputs.as_object().cloned()
    {
        let staged = lifecycle::Staged::next_to(&out)?;
        std::fs::copy(&blob, staged.path())?;
        staged.publish(&out)?;
        res.insert("output".into(), json!(out));
        res.insert("cache".into(), json!("hit"));
        let v = Value::Object(res);
        write_atomic(&sidecar_path(&out, false), &serde_json::to_vec_pretty(&v)?)?;
        return Ok(v);
    }

    // ---- install, helper, source, sink
    let inst = ensure_installed(&home, &reg, &spec, may_fetch, false)?;
    let input_dims = spec.input.dims(w, h);
    let mut helper = Helper::spawn(&spec, &inst, (w, h), input_dims, a.threads)?;
    let total = if is_image { 1 } else { info.video.as_ref().map_or(0, |v| v.frames) };
    let mut source: Source = if is_image {
        Source::Still(Box::new(Some(media::VideoSource::open(input, None)?)))
    } else {
        let idx = std::sync::Arc::new(index.ok_or_else(|| anyhow!("E_MEDIA_CORRUPT: no frame index for {}", input.display()))?);
        Source::Video(Box::new(Decoder::open(input, &video, idx, 0, None)?))
    };
    let t0 = Instant::now();
    let mut sink = if is_image {
        Sink::Image(None)
    } else if png_dir {
        std::fs::create_dir_all(&out)?;
        Sink::Png { dir: out.clone(), written: Vec::new() }
    } else {
        Sink::Webm(Box::new(Webm::spawn(&out, w, h, fps)?))
    };
    let mut prog = Progress { on: a.progress.is_some(), last: Instant::now(), total };
    prog.emit("start", 0, true);

    let n = params.smooth as usize;
    let (wu, hu) = (w as usize, h as usize);
    struct Pending {
        rgba: Vec<u8>,
        raw: Vec<u8>,
    }
    let mut ring: VecDeque<Pending> = VecDeque::new();
    let mut base = 0usize; // absolute index of ring[0]
    let (mut decoded, mut next_out) = (0usize, 0usize);
    let mut alpha_hash = blake3::Hasher::new();
    let (mut empty, mut skipped): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
    let mut max_cov = 0u32;
    let mut result_err: Option<anyhow::Error> = None;

    let mut emit = |o: usize, decoded: usize, ring: &VecDeque<Pending>, base: usize, sink: &mut Sink| -> Result<()> {
        let (lo, hi) = (o.saturating_sub(n), (o + n).min(decoded - 1));
        let planes: Vec<&[u8]> = (lo..=hi).map(|i| ring[i - base].raw.as_slice()).collect();
        let (alpha, fi) = refiner.alpha(m::window_mean(&planes));
        let mut rgba = ring[o - base].rgba.clone();
        refiner.compose(&mut rgba, &alpha);
        if fi.coverage_bp == 0 && !fi.skipped {
            empty.push(o);
        }
        if fi.skipped {
            skipped.push(o);
        }
        max_cov = max_cov.max(fi.coverage_bp);
        alpha_hash.update(&alpha);
        sink.write(o, &rgba, w, h)?;
        prog.emit("progress", o as u64 + 1, false);
        Ok(())
    };
    let mut step = || -> Result<()> {
        loop {
            lifecycle::global().check("cutout")?;
            let Some(rgba) = source.next()? else { break };
            let q = helper.infer(&rgba)?;
            let up = m::resize(&q, input_dims.0 as usize, input_dims.1 as usize, 1, wu, hu, 1);
            let raw: Vec<u8> = up.iter().map(|&v| m::grid_to_u8(v)).collect();
            ring.push_back(Pending { rgba, raw });
            decoded += 1;
            while next_out + n < decoded {
                emit(next_out, decoded, &ring, base, &mut sink)?;
                next_out += 1;
                while base + n < next_out {
                    ring.pop_front();
                    base += 1;
                }
            }
        }
        while next_out < decoded {
            emit(next_out, decoded, &ring, base, &mut sink)?;
            next_out += 1;
        }
        Ok(())
    };
    if let Err(e) = step() {
        result_err = Some(e);
    }
    helper.finish();
    if let Some(e) = result_err {
        sink.abort();
        return Err(e);
    }
    ensure!(decoded > 0, "E_MEDIA_DECODE: {} produced no frames", input.display());
    prog.emit("done", decoded as u64, true);

    // ---- publish
    let out_kind = sink.finish(&out)?;
    let secs = t0.elapsed().as_secs_f64();
    let cap = |v: &[usize]| v.iter().take(1000).copied().collect::<Vec<_>>();
    if !empty.is_empty() {
        warnings.push(json!({ "code": "W_CUTOUT_EMPTY_MASK", "message": format!("{} frame(s) have no subject; their alpha is fully transparent", empty.len()), "frames": cap(&empty) }));
    }
    if !skipped.is_empty() {
        warnings.push(json!({ "code": "W_CUTOUT_FRAME_SKIPPED", "message": format!("{} frame(s) were below --skip-empty and made transparent", skipped.len()), "frames": cap(&skipped) }));
    }
    let mut res = json!({
        "ok": true, "schema": SCHEMA, "output": out, "kind": out_kind, "cache": "miss", "key": key,
        "frames": decoded, "size": [w, h], "fps": format!("{}/{}", fps.num, fps.den),
        "model": { "id": spec.id, "sha256": spec.sha256, "licence": spec.licence, "input": [input_dims.0, input_dims.1] },
        "runtime": { "name": reg.runtime.name, "version": reg.runtime.version, "licence": reg.runtime.licence },
        "params": params, "fingerprint": fp,
        "alpha_blake3": alpha_hash.finalize().to_hex().to_string(), "max_coverage_bp": max_cov,
        "empty_frames": cap(&empty), "skipped_frames": cap(&skipped),
        "timing": { "seconds": (secs * 100.0).round() / 100.0, "ms_per_frame": (secs * 1000.0 / decoded as f64).round() },
        "warnings": warnings,
    });
    res["bytes"] = json!(if png_dir { dir_bytes(&out) } else { std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0) });
    if let Some(c) = &cache
        && out_kind == "webm"
    {
        let blob = c.put_file(&out)?;
        let mut entry_inputs = res.clone();
        entry_inputs.as_object_mut().map(|o| o.remove("output"));
        c.put(
            &key,
            &Entry { schema: KEY_SCHEMA.into(), blob, frames: vec![], stateful: false, inputs: entry_inputs, head: vec![], tail: vec![] },
        )?;
    }
    write_atomic(&sidecar_path(&out, png_dir), &serde_json::to_vec_pretty(&res)?)?;
    Ok(res)
}

pub(super) fn dir_bytes(d: &Path) -> u64 {
    std::fs::read_dir(d).map(|rd| rd.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum()).unwrap_or(0)
}

pub(super) fn sidecar_path(out: &Path, dir: bool) -> PathBuf {
    if dir {
        out.join("cutout.json")
    } else {
        let mut s = out.as_os_str().to_owned();
        s.push(".cutout.json");
        PathBuf::from(s)
    }
}

pub(super) enum Source {
    Video(Box<Decoder>),
    Still(Box<Option<media::VideoSource>>),
}

impl Source {
    pub(super) fn next(&mut self) -> Result<Option<Vec<u8>>> {
        match self {
            Source::Video(d) => Ok(d.next_frame()?.map(|f| f.rgba)),
            Source::Still(s) => match s.take() {
                None => Ok(None),
                Some(mut src) => Ok(Some(src.frame(0, &std::sync::Mutex::new(media::FrameCache::new(0)))?.to_vec())),
            },
        }
    }
}

pub(super) enum Sink {
    Webm(Box<Webm>),
    Png { dir: PathBuf, written: Vec<PathBuf> },
    Image(Option<(Vec<u8>, u32, u32)>),
}

impl Sink {
    pub(super) fn write(&mut self, i: usize, rgba: &[u8], w: u32, h: u32) -> Result<()> {
        match self {
            Sink::Webm(e) => e.write(rgba),
            Sink::Png { dir, written } => {
                let p = dir.join(format!("frame_{:06}.png", i + 1));
                written.push(p.clone());
                write_png(&p, rgba, w, h)
            }
            Sink::Image(slot) => {
                *slot = Some((rgba.to_vec(), w, h));
                Ok(())
            }
        }
    }

    pub(super) fn abort(self) {
        if let Sink::Png { written, .. } = self {
            for p in written {
                let _ = std::fs::remove_file(p);
            }
        }
    }

    pub(super) fn finish(self, out: &Path) -> Result<&'static str> {
        match self {
            Sink::Webm(e) => {
                e.finish()?.publish(out)?;
                Ok("webm")
            }
            Sink::Png { .. } => Ok("png-sequence"),
            Sink::Image(slot) => {
                let (rgba, w, h) = slot.context("E_CUTOUT_INFER: no frame was produced")?;
                write_png(out, &rgba, w, h)?;
                Ok("png")
            }
        }
    }
}
