//! The helper process, the output sinks and the refiner.

use super::*;

// ---------------------------------------------------------------- helper process

pub(super) struct Helper {
    pub(super) child: Child,
    pub(super) stdin: Option<ChildStdin>,
    pub(super) stdout: ChildStdout,
    pub(super) ring: StderrRing,
    pub(super) wd: Watchdog,
    pub(super) plane: usize,
}

impl Helper {
    pub(super) fn spawn(spec: &ModelSpec, inst: &Installed, src: (u32, u32), input: (u32, u32), threads: u32) -> Result<Helper> {
        let exe = std::env::current_exe().context("E_CUTOUT_INFER: cannot locate the running mosio executable")?;
        let mut cmd = Command::new(exe);
        let list = |t: [f32; 3]| format!("{:?},{:?},{:?}", t[0], t[1], t[2]);
        cmd.arg("__infer")
            .args(["--lib"])
            .arg(&inst.lib)
            .args(["--lib-sha256", &inst.lib_sha256])
            .arg("--model")
            .arg(&inst.model)
            .args([
                "--src-w",
                &src.0.to_string(),
                "--src-h",
                &src.1.to_string(),
                "--in-w",
                &input.0.to_string(),
                "--in-h",
                &input.1.to_string(),
            ])
            .args(["--kind", if spec.kind == OutKind::Logit { "logit" } else { "prob" }])
            .args(["--mean", &list(spec.mean), "--std", &list(spec.std)])
            .args(["--threads", &threads.to_string(), "--out-index", &spec.out_index.to_string()]);
        if spec.low_memory {
            cmd.arg("--low-memory");
        }
        lifecycle::harden(&mut cmd);
        #[cfg(target_os = "linux")]
        let as_limit = (spec.min_ram_gib + 8) << 30;
        // SAFETY: setrlimit is async-signal-safe. Linux-only: macOS does not enforce RLIMIT_AS.
        #[cfg(target_os = "linux")]
        unsafe {
            use std::os::unix::process::CommandExt;
            cmd.pre_exec(move || {
                let lim = libc::rlimit { rlim_cur: as_limit, rlim_max: as_limit };
                if libc::setrlimit(libc::RLIMIT_AS, &lim) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("E_CUTOUT_INFER: spawning mosio __infer")?;
        let wd = Watchdog::start(child.id(), Duration::from_secs(900));
        let ring = StderrRing::drain(child.stderr.take().context("stderr")?, 20, |_| {});
        Ok(Helper {
            stdin: child.stdin.take(),
            stdout: child.stdout.take().context("stdout")?,
            child,
            ring,
            wd,
            plane: (input.0 * input.1) as usize,
        })
    }

    /// The error for a helper that stopped answering: cancel, stall, a typed message from the helper, or a signal.
    pub(super) fn failure(&mut self, io: &std::io::Error) -> anyhow::Error {
        if let Some(code) = self.wd.fired() {
            self.wd.disarm();
            let _ = self.child.wait();
            return anyhow!(
                "{code}: inference stopped ({})",
                if code == "E_CANCELLED" { "cancelled" } else { "no progress for 15 minutes" }
            );
        }
        self.stdin.take();
        self.wd.disarm();
        let st = self.child.wait().ok();
        let text = self.ring.text();
        let typed = text.split(" | ").find(|l| l.starts_with("E_CUTOUT_"));
        if let Some(t) = typed {
            return anyhow!("{t}");
        }
        let how = match st {
            #[cfg(unix)]
            Some(s) => {
                use std::os::unix::process::ExitStatusExt;
                match s.signal() {
                    Some(sig) => format!("killed by signal {sig}{}", if sig == libc::SIGKILL { " (out of memory?)" } else { "" }),
                    None => format!("exited with {s}"),
                }
            }
            // Windows: no signals; an out-of-memory process ends with STATUS_NO_MEMORY (0xC0000017)
            #[cfg(windows)]
            Some(s) => format!("exited with {s}{}", if s.code() == Some(0xC000_0017_u32 as i32) { " (out of memory?)" } else { "" }),
            None => "stopped".into(),
        };
        anyhow!("E_CUTOUT_INFER: the inference helper {how} ({io}); last output: {text}")
    }

    pub(super) fn infer(&mut self, rgba: &[u8]) -> Result<Vec<u16>> {
        let w = self.stdin.as_mut().context("helper stdin closed")?.write_all(rgba);
        if let Err(e) = w {
            return Err(self.failure(&e));
        }
        let mut buf = vec![0u8; self.plane * 2];
        if let Err(e) = self.stdout.read_exact(&mut buf) {
            return Err(self.failure(&e));
        }
        self.wd.tick();
        Ok(buf.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect())
    }

    pub(super) fn finish(mut self) {
        self.stdin.take();
        self.wd.disarm();
        let _ = self.child.wait();
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.wd.disarm();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// ---------------------------------------------------------------- sinks

pub(super) struct Webm {
    pub(super) child: Child,
    pub(super) stdin: Option<ChildStdin>,
    pub(super) ring: StderrRing,
    pub(super) wd: Watchdog,
    pub(super) staged: Option<lifecycle::Staged>,
}

impl Webm {
    pub(super) fn spawn(dst: &Path, w: u32, h: u32, fps: Rational) -> Result<Webm> {
        let enc = lifecycle::output(
            crate::childenv::command("ffmpeg").args(["-hide_banner", "-encoders"]),
            "ffmpeg -encoders",
            lifecycle::global(),
        )
        .context("E_FFMPEG_MISSING: ffmpeg not runnable")?;
        ensure!(
            String::from_utf8_lossy(&enc.stdout).lines().any(|l| l.split_whitespace().nth(1) == Some("libvpx-vp9")),
            "E_CUTOUT_FORMAT: this FFmpeg build has no libvpx-vp9 encoder, so a WebM with alpha cannot be written (use --png)"
        );
        let staged = lifecycle::Staged::next_to(dst)?;
        let mut cmd = crate::childenv::command("ffmpeg");
        cmd.args(["-hide_banner", "-nostdin", "-loglevel", "error", "-y", "-threads", "1"])
            .args([
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "-s",
                &format!("{w}x{h}"),
                "-framerate",
                &format!("{}/{}", fps.num, fps.den),
                "-i",
                "pipe:0",
            ])
            .args(["-vf", "scale=out_color_matrix=bt709:out_range=tv:flags=accurate_rnd+full_chroma_int+bitexact,format=yuva420p"])
            .args([
                "-c:v",
                "libvpx-vp9",
                "-pix_fmt",
                "yuva420p",
                "-auto-alt-ref",
                "0",
                "-row-mt",
                "0",
                "-deadline",
                "good",
                "-cpu-used",
                "4",
            ])
            .args(["-crf", "24", "-b:v", "0"])
            .args(["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv"])
            .args(["-fflags", "+bitexact", "-flags:v", "+bitexact", "-map_metadata", "-1", "-f", "webm"])
            .arg(staged.path());
        let mut child = crate::ffjob::prepare(&mut cmd)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .context("E_FFMPEG_MISSING: spawning ffmpeg")?;
        let wd = Watchdog::start(child.id(), Duration::from_secs(300));
        let ring = StderrRing::drain(child.stderr.take().context("stderr")?, 20, |_| {});
        Ok(Webm { stdin: child.stdin.take(), child, ring, wd, staged: Some(staged) })
    }

    pub(super) fn write(&mut self, rgba: &[u8]) -> Result<()> {
        if let Some(code) = self.wd.fired() {
            bail!("{code}: encoding stopped");
        }
        let r = self.stdin.as_mut().context("encoder stdin closed")?.write_all(rgba);
        if let Err(e) = r {
            if let Some(code) = self.wd.fired() {
                bail!("{code}: encoding stopped");
            }
            bail!("E_ENCODE: the VP9 encoder stopped: {e}; {}", self.ring.text());
        }
        self.wd.tick();
        Ok(())
    }

    pub(super) fn finish(mut self) -> Result<lifecycle::Staged> {
        self.stdin.take();
        let st = self.child.wait()?;
        if let Some(code) = self.wd.fired() {
            self.wd.disarm();
            bail!("{code}: encoding stopped");
        }
        self.wd.disarm();
        ensure!(st.success(), "E_ENCODE: the VP9 alpha encode failed: {}", self.ring.text());
        self.staged.take().context("E_ENCODE: output already taken")
    }
}

impl Drop for Webm {
    fn drop(&mut self) {
        self.wd.disarm();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub(super) fn write_png(path: &Path, rgba: &[u8], w: u32, h: u32) -> Result<()> {
    let mut buf = Vec::new();
    let mut enc = png::Encoder::new(&mut buf, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(rgba)?;
    write_atomic(path, &buf)
}

/// Write `bytes` to `path` through a staged sibling and a rename: a crash never leaves a truncated file, and a
/// planted link at `path` is replaced rather than followed.
pub(super) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let staged = lifecycle::Staged::next_to(path)?;
    std::fs::write(staged.path(), bytes).with_context(|| format!("writing {}", path.display()))?;
    staged.publish(path)
}

// ---------------------------------------------------------------- refine

pub(super) struct Refiner {
    pub(super) w: usize,
    pub(super) h: usize,
    pub(super) p: Params,
    pub(super) lut: [u8; 256],
    pub(super) keep: Vec<m::Rect>,
    pub(super) drop: Vec<m::Rect>,
}

#[derive(Default)]
pub(super) struct FrameInfo {
    pub(super) components: usize,
    pub(super) coverage_bp: u32,
    pub(super) skipped: bool,
}

impl Refiner {
    pub(super) fn new(w: usize, h: usize, p: &Params) -> Result<Refiner> {
        let boxes = |v: &[String]| -> Result<Vec<m::Rect>> {
            v.iter().map(|b| m::parse_box(b, w, h).map_err(|e| anyhow!("E_CUTOUT_PARAM: {e}"))).collect()
        };
        Ok(Refiner { w, h, p: p.clone(), lut: m::levels_lut(p.clamp[0], p.clamp[1]), keep: boxes(&p.keep)?, drop: boxes(&p.drop)? })
    }

    /// Raw matte (after window smoothing) to the final alpha: levels clamp, subject clean-up, erode, feather.
    pub(super) fn alpha(&self, raw: Vec<u8>) -> (Vec<u8>, FrameInfo) {
        let (w, h) = (self.w, self.h);
        let mut raw = raw;
        m::apply_boxes(&mut raw, w, h, &self.keep, &self.drop);
        let mut a: Vec<u8> = raw.iter().map(|&v| self.lut[v as usize]).collect();
        let mut info = FrameInfo::default();
        if self.p.keep_all {
            info.components = usize::from(a.iter().any(|&v| v > 0));
        } else {
            let min_area = (w * h / 200).max(16) as u32;
            let band = (h / 120).max(3);
            let max_hole = (w * h / 500).max(4) as u32;
            info.components = m::keep_subject(&mut a, w, h, min_area, band, max_hole);
        }
        a = m::erode(&a, w, h, self.p.erode as usize);
        a = m::feather(&a, w, h, self.p.feather as usize);
        info.coverage_bp = m::coverage_bp(&a);
        if info.coverage_bp == 0 || self.p.skip_empty_bp.is_some_and(|t| info.coverage_bp < t) {
            info.skipped = self.p.skip_empty_bp.is_some() && info.coverage_bp > 0;
            a.fill(0);
        }
        (a, info)
    }

    /// Write alpha into the RGBA frame, after clearing the old background's colour at the edge.
    pub(super) fn compose(&self, rgba: &mut [u8], alpha: &[u8]) {
        if self.p.decontaminate {
            m::decontaminate(rgba, alpha, self.w, self.h, (self.h / 135).clamp(3, 10));
        }
        for (px, &a) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(alpha) {
            if a == 0 {
                px.copy_from_slice(&[0, 0, 0, 0]);
            } else {
                px[3] = a;
            }
        }
    }
}
