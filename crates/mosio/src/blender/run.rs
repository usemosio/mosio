use super::*;

/// Render the frames of `j` that are not already verified; write frames.jsonl and the artifact manifest.
/// `only` restricts the work to selected frames (selected-frame rendering); the manifest is then partial.
///
/// Trust boundary: the job directory is host-owned. The renderer gets a fresh `out/` subdirectory as its
/// only writable path. Frame paths are derived from the frame index, never taken from renderer output; each file is
/// read with O_NOFOLLOW as a single-link regular file, checked, and copied into the host-owned `frames/` directory.
pub fn run(
    info: &BlenderInfo,
    p: &Project,
    project: &Path,
    _requested: &RenderSource,
    j: &Job,
    only: Option<&[u32]>,
    o: &RunOpts,
) -> Result<(Value, RunStats)> {
    let t0 = Instant::now();
    // the source as it runs (a declarative scene's render block applied)
    let r = &j.source;
    std::fs::create_dir_all(j.dir.join("frames"))?;
    let mut stats = RunStats::default();
    let sandboxed = !runs_trusted(r);
    if sandboxed && !sandbox_available() && j.spec.is_some() {
        bail!(
            "E_BLENDER_UNTRUSTED: render '{}' must be sandboxed and bubblewrap is not available; install bubblewrap (a declarative scene always runs sandboxed, --trust-blender and \"trust\" do not apply to it)",
            r.id
        );
    }
    if sandboxed && !sandbox_available() {
        bail!(
            "E_BLENDER_UNTRUSTED: render '{}' runs scene code ({}) and must be sandboxed, but bubblewrap is not available; install bubblewrap, or opt in to running scene code without a sandbox with --trust-blender (or MOSIO_TRUST_BLENDER=1) for a project you trust and that requests \"trust\": \"trusted\". A project file alone can never switch the sandbox off",
            r.id,
            r.scene
        );
    }
    stats.sandbox = if sandboxed {
        "bubblewrap: no network, no capabilities, no nested user namespaces, scene directory read-only, only out/ writable".into()
    } else {
        "none (trusted)".into()
    };
    let wanted: BTreeSet<u32> = match only {
        Some(f) => f.iter().copied().filter(|&x| x < r.frames).collect(),
        None => (0..r.frames).collect(),
    };
    // one writer per job directory: a concurrent run of the same job waits here, then resumes from what the
    // first run recorded (frames.jsonl is only appended under this lock)
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(j.dir.join(".lock"))?;
    {
        // non-blocking attempts polled with the cancel token: a blocking lock would not see Ctrl-C
        let mut announced = false;
        // released when `lock` is dropped at the end of run()
        while !crate::platform::try_lock_exclusive(&lock) {
            if cancelled() {
                bail!("E_CANCELLED: render '{}' cancelled while waiting for another process rendering this job", r.id);
            }
            if o.progress && !announced {
                eprintln!("{}", json!({ "event": "render.waiting", "render": r.id, "reason": "another process is rendering this job" }));
                announced = true;
            }
            std::thread::sleep(crate::lifecycle::POLL);
        }
    }
    // the models were hashed when the job was made: refuse to render if one changed since
    if let Some(sp) = &j.spec {
        for m in &sp.models {
            if hash_file(&m.abs).ok().as_deref() != Some(m.blake3.as_str()) {
                bail!("E_BSCENE_MODEL: model {} changed after the job was prepared; run the command again", m.rel);
            }
        }
    }
    let mut done = verified_frames(j, p.fps_int());
    stats.reused = wanted.iter().filter(|f| done.contains_key(f)).count() as u32;
    let driver = j.dir.join("driver.py");
    write_host_file(&driver, DRIVER_PY.as_bytes())?;
    let ext = if r.output == "exr" { "exr" } else { "png" };
    // leftovers of earlier versions that kept out/ inside the job directory
    if let Ok(m) = std::fs::symlink_metadata(j.dir.join("out")) {
        if m.is_dir() { std::fs::remove_dir_all(j.dir.join("out"))? } else { std::fs::remove_file(j.dir.join("out"))? }
    }
    let max_frame: u64 = (j.width as u64) * (j.height as u64) * 16 + (1 << 20);
    let mut last_err: Option<anyhow::Error> = None;
    let mut ready = json!(null);
    for attempt in 0..=o.retries {
        let todo: Vec<u32> = wanted.iter().copied().filter(|f| !done.contains_key(f)).collect();
        if todo.is_empty() {
            break;
        }
        if cancelled() {
            bail!("E_CANCELLED: render '{}' cancelled", r.id);
        }
        if attempt > 0 {
            stats.retried += 1;
        }
        // the renderer's writable directory lives outside the project and outside the job directory, is new for each
        // launch and is deleted when the launch ends on any path: renderer leftovers (links to host files,
        // fake host state written to out/..) never persist where anything is served or read back
        let scratch = Scratch::create(attempt)?;
        let out = scratch.0.join("out");
        std::fs::create_dir(&out)?;
        let s = &j.settings;
        let job_json = j.dir.join("job.json");
        let mut jv = json!({
            "scene_path": crate::platform::canonicalize(&project.join(&r.scene))?,
            "scene_kind": if j.spec.is_some() { "spec" } else if r.scene.ends_with(".py") { "py" } else { "blend" },
            "out_dir": out, "frames": todo, "frame_count": r.frames, "fps": p.fps_int(), "width": j.width, "height": j.height,
            "engine": s["engine"], "samples": j.samples, "camera": s["camera"], "transparent": r.transparent, "device": r.device,
            "output": r.output, "view": r.view, "seed": s["seed"], "params": r.params, "quality": j.quality,
            "snapshot": true, "glb_proxy": r.glb_proxy && j.quality == Quality::Final, "threads": o.threads,
        });
        let mut model_paths = Vec::new();
        if let Some(sp) = &j.spec {
            // the driver is handed the validated plan and the verified model paths, never the project's file text
            jv["plan"] = sp.plan.clone();
            jv["model_files"] = json!(sp.models.iter().map(|m| (m.id.clone(), m.abs.display().to_string())).collect::<BTreeMap<_, _>>());
            if let Some(d) = sp.spec.render.denoise {
                jv["denoise"] = json!(d);
            }
            jv["motion_blur"] = json!(sp.spec.render.motion_blur);
            model_paths = sp.models.iter().map(|m| m.abs.clone()).collect();
        }
        write_host_file(&job_json, &serde_json::to_vec(&jv)?)?;
        let mut cmd = command(info, r, project, &out, &driver, &job_json, sandboxed, &model_paths)?;
        cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        // killed with mosio even on SIGKILL (PDEATHSIG), refused if mosio already exited
        crate::lifecycle::harden(&mut cmd);
        // SAFETY: only async-signal-safe calls (setsid, setrlimit) between fork and exec. Windows: no rlimits; the
        // process-wide job from platform::init still ends Blender with mosio.
        #[cfg(unix)]
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                // local containment limits; CPU/memory need cgroups (docs/3d/BLENDER.md)
                let lim = |res, v: u64| {
                    let rl = libc::rlimit { rlim_cur: v, rlim_max: v };
                    libc::setrlimit(res, &rl);
                };
                lim(libc::RLIMIT_CORE, 0);
                lim(libc::RLIMIT_FSIZE, 8 << 30);
                lim(libc::RLIMIT_NOFILE, 4096);
                Ok(())
            });
        }
        stats.launches += 1;
        let mut proc = RenderProc { child: cmd.spawn().with_context(|| format!("E_BLENDER_LAUNCH: {}", info.path.display()))? };
        let pid = proc.child.id();
        let (tx, rx) = mpsc::channel::<String>();
        let stdout = proc.child.stdout.take().unwrap();
        let tx2 = tx.clone();
        std::thread::spawn(move || bounded_lines(stdout, tx2));
        let err_pipe = proc.child.stderr.take().unwrap();
        let err_tail = std::sync::Arc::new(std::sync::Mutex::new(std::collections::VecDeque::<String>::new()));
        let et = err_tail.clone();
        std::thread::spawn(move || {
            let (etx, erx) = mpsc::channel::<String>();
            std::thread::spawn(move || bounded_lines(err_pipe, etx));
            for l in erx {
                let mut g = et.lock_or_recover();
                g.push_back(l.chars().take(500).collect());
                if g.len() > 30 {
                    g.pop_front();
                }
            }
        });
        drop(tx);
        let deadline = Instant::now() + o.timeout;
        let mut tail = std::collections::VecDeque::<String>::new();
        let mut error_event: Option<(String, String)> = None;
        let mut killed: Option<&str> = None;
        let mut frame_t = Instant::now();
        let todo_set: BTreeSet<u32> = todo.iter().copied().collect();
        loop {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(line) => {
                    if let Some(ev) = line.strip_prefix("MOSIO_EVENT ") {
                        let v: Value = serde_json::from_str(ev).unwrap_or(json!({}));
                        match v["event"].as_str() {
                            Some("ready") => {
                                stats.load_ms.push(v["load_ms"].as_f64().unwrap_or(0.0));
                                for w in v["warnings"].as_array().into_iter().flatten().take(20) {
                                    stats.warnings.push(w.as_str().unwrap_or("").chars().take(300).collect());
                                }
                                ready = json!({ "gpu_backend": v["gpu_backend"].as_str().map(|g| g.chars().take(32).collect::<String>()) });
                            }
                            Some("frame") => {
                                // the event only says "frame k is done"; which file that is, is decided here
                                let k = frame_event(&v, &todo_set, &done).map_err(|e| anyhow!("{e:#} (render '{}')", r.id))?;
                                let bytes = read_renderer_file(&out.join(format!("{k:06}.{ext}")), max_frame)?;
                                if ext == "png" {
                                    let (w, h) = png_dims(&bytes)?;
                                    if (w, h) != (j.width, j.height) {
                                        bail!("E_BLENDER_OUTPUT: frame {k} is {w}x{h}, expected {}x{}", j.width, j.height);
                                    }
                                } else if !bytes.starts_with(&[0x76, 0x2f, 0x31, 0x01]) {
                                    bail!("E_BLENDER_OUTPUT: frame {k} is not an OpenEXR file");
                                }
                                let name = frame_name(k, ext);
                                write_host_file(&j.dir.join(&name), &bytes)?;
                                let rec = FrameRec {
                                    index: k,
                                    pts: [k, p.fps_int()],
                                    blake3: blake3::hash(&bytes).to_hex().to_string(),
                                    bytes: bytes.len() as u64,
                                    file: name,
                                    render_ms: v["ms"].as_f64().filter(|m| m.is_finite() && *m >= 0.0),
                                };
                                use std::io::Write;
                                let mut f = std::fs::OpenOptions::new().create(true).append(true).open(j.dir.join("frames.jsonl"))?;
                                writeln!(f, "{}", serde_json::to_string(&rec)?)?;
                                stats.frame_ms.push(rec.render_ms.unwrap_or(frame_t.elapsed().as_secs_f64() * 1000.0));
                                frame_t = Instant::now();
                                stats.rendered += 1;
                                done.insert(k, rec);
                                stats.peak_rss_mb = stats.peak_rss_mb.max(rss_tree_mb(pid));
                                if o.progress {
                                    eprintln!(
                                        "{}",
                                        json!({ "event": "render.progress", "render": r.id, "frame": k, "done": done.len(), "total": wanted.len(), "ms": stats.frame_ms.last() })
                                    );
                                }
                            }
                            Some("error") => error_event = Some(renderer_error(&v)),
                            _ => {}
                        }
                    } else {
                        tail.push_back(line.chars().take(500).collect());
                        if tail.len() > 30 {
                            tail.pop_front();
                        }
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    stats.peak_rss_mb = stats.peak_rss_mb.max(rss_tree_mb(pid));
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            if cancelled() {
                killed = Some("cancelled");
            } else if Instant::now() > deadline {
                killed = Some("timeout");
            }
            if killed.is_some() {
                break;
            }
        }
        // stdout can close long before the process exits (a script may close fd 1): keep honouring deadline and cancel
        let status = if killed.is_some() {
            None
        } else {
            loop {
                if let Some(st) = proc.child.try_wait()? {
                    break Some(st);
                }
                if cancelled() {
                    killed = Some("cancelled");
                    break None;
                }
                if Instant::now() > deadline {
                    killed = Some("timeout");
                    break None;
                }
                std::thread::sleep(crate::lifecycle::POLL);
            }
        };
        drop(proc); // kills and reaps the whole group (also after a normal exit: no stragglers)
        let diag = || {
            let e = err_tail.lock_or_recover();
            tail.iter().chain(e.iter()).rev().take(12).cloned().collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(" | ")
        };
        match killed {
            Some("cancelled") => bail!("E_CANCELLED: render '{}' cancelled after {} frames", r.id, stats.rendered),
            Some(_) => bail!(
                "E_BLENDER_TIMEOUT: render '{}' exceeded {:?} ({} frames done); last output: {}",
                r.id,
                o.timeout,
                stats.rendered,
                diag()
            ),
            _ => {}
        }
        if let Some((code, msg)) = error_event {
            // scene/setting errors are deterministic: retrying cannot help
            bail!("{code}: render '{}': {msg}", r.id);
        }
        if let Some(st) = status
            && !st.success()
        {
            last_err = Some(anyhow!(
                "E_BLENDER_CRASHED: render '{}' exited with {st} after {} frames; last output: {}",
                r.id,
                stats.rendered,
                diag()
            ));
        }
        // sidecars: copied only after checks, re-serialised (snapshot) or validated (GLB) by the host
        if let Ok(b) = read_renderer_file(&out.join("scene.json"), 16 << 20)
            && let Ok(v) = serde_json::from_slice::<Value>(&b)
        {
            write_host_file(&j.dir.join("scene.json"), &serde_json::to_vec_pretty(&v)?)?;
        }
        if let Ok(b) = read_renderer_file(&out.join("proxy.glb"), 256 << 20)
            && crate::gltf::parse_container(&b).is_ok()
        {
            write_host_file(&j.dir.join("proxy.glb"), &b)?;
        }
    }
    let missing: Vec<u32> = wanted.iter().copied().filter(|f| !done.contains_key(f)).collect();
    if !missing.is_empty() {
        return Err(last_err.unwrap_or_else(|| {
            anyhow!("E_BLENDER_INCOMPLETE: render '{}' is missing frames {:?}", r.id, &missing[..missing.len().min(10)])
        }));
    }
    stats.wall_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let manifest = write_manifest(info, p, r, j, &done, o, &ready)?;
    Ok((manifest, stats))
}
