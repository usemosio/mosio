//! The determinism canary's comparison policy.
//!
//! The canary re-renders one frame of a scene on a fresh page and compares it with the frame the scene run produced.
//! The default policy is exact (equal RGBA bytes), which is what every CPU/SwiftShader render promises. A project can
//! opt into a tolerance policy (`renderer.canary = "tolerance"`) for a hardware GPU whose driver is not bit-exact
//! between pages. The tolerance is strict, is named in the render report together with the renderer identity, and the
//! measured numbers go into every failure message, so an output is never described as bit-exact when it was only
//! within tolerance.

use crate::render::{Frame, render_error};
use anyhow::Result;
use serde_json::{Value, json};
use std::path::Path;

/// Strict defaults, in 8-bit channel units (docs/REPRODUCIBILITY.md explains the choice).
pub const DEFAULT_TOLERANCE: Tolerance = Tolerance { delta: 2, max_fraction: 0.001, min_psnr: 50.0, ceiling: 32 };

/// A frame passes when all three hold: at most `max_fraction` of its pixels have a channel off by more than
/// `delta`, the PSNR over all channels is at least `min_psnr` dB, and no channel is off by more than `ceiling`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tolerance {
    pub delta: u8,
    pub max_fraction: f64,
    pub min_psnr: f64,
    pub ceiling: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Policy {
    Exact,
    /// `identity` names the renderer the tolerance was applied on (see [`identity`])
    Tolerance {
        tol: Tolerance,
        identity: String,
    },
    /// `renderer.canary = "auto"` on a hardware GPU profile: bytes are compared first. A difference is accepted within
    /// the tolerance when no pixel is off by more than its `delta` (driver noise: invisible, wherever it comes from),
    /// or when a second fresh page disagrees with the first (the GPU itself is not repeatable). A larger difference
    /// that a second fresh page reproduces is the scene run's own state and fails.
    AutoGpu {
        tol: Tolerance,
        identity: String,
    },
}

/// What a comparison measured.
#[derive(Clone, Debug, PartialEq)]
pub struct Measure {
    pub pixels: u64,
    /// pixels with a channel off by more than the policy's `delta`
    pub over_delta: u64,
    /// pixels that differ at all
    pub differing: u64,
    pub max_delta: u8,
    pub psnr: f64,
}

impl Measure {
    pub fn exact(&self) -> bool {
        self.differing == 0
    }
    pub fn json(&self) -> Value {
        json!({ "pixels": self.pixels, "differing_pixels": self.differing, "pixels_over_delta": self.over_delta,
            "max_delta": self.max_delta, "psnr_db": if self.psnr.is_finite() { json!((self.psnr * 100.0).round() / 100.0) } else { Value::Null } })
    }
    pub fn text(&self) -> String {
        format!(
            "{} of {} pixels differ, {} by more than the delta limit, max channel delta {}/255, PSNR {}",
            self.differing,
            self.pixels,
            self.over_delta,
            self.max_delta,
            if self.psnr.is_finite() { format!("{:.2} dB", self.psnr) } else { "inf".into() }
        )
    }
}

/// Compare two RGBA frames of the same size. `delta` is the per-channel limit that counts toward `over_delta`.
pub fn measure(a: &[u8], b: &[u8], delta: u8) -> Measure {
    let pixels = (a.len().min(b.len()) / 4) as u64;
    let (mut over, mut diff, mut max, mut sq) = (0u64, 0u64, 0u8, 0u64);
    for (x, y) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
        let mut m = 0u8;
        for c in 0..4 {
            let d = x[c].abs_diff(y[c]);
            sq += u64::from(d) * u64::from(d);
            m = m.max(d);
        }
        if m > 0 {
            diff += 1;
            max = max.max(m);
        }
        if m > delta {
            over += 1;
        }
    }
    let mse = sq as f64 / (pixels.max(1) * 4) as f64;
    let psnr = if sq == 0 { f64::INFINITY } else { 10.0 * (255.0f64 * 255.0 / mse).log10() };
    Measure { pixels, over_delta: over, differing: diff, max_delta: max, psnr }
}

impl Tolerance {
    pub fn accepts(&self, m: &Measure) -> bool {
        m.exact()
            || (m.pixels > 0
                && m.over_delta as f64 / m.pixels as f64 <= self.max_fraction
                && m.psnr >= self.min_psnr
                && m.max_delta <= self.ceiling)
    }
    pub fn json(&self) -> Value {
        json!({ "delta": self.delta, "max_fraction": self.max_fraction, "min_psnr_db": self.min_psnr, "ceiling": self.ceiling })
    }
}

/// The renderer identity a tolerance is keyed by: Chromium version plus the GPU name and driver (or PCI ids) of the
/// host, as `caps::gpu_identity` reports them. A different driver or browser is a different identity.
pub fn identity(chrome_version: &str, gpu: Option<&str>) -> String {
    format!("chromium/{chrome_version}; gpu={}", gpu.unwrap_or("none"))
}

impl Policy {
    /// The policy of a project on this host. The GPU identity is only probed on a GPU profile that may use a tolerance.
    pub fn for_project(p: &crate::project::Project, env: &crate::render::Env) -> Policy {
        let setting = p.renderer.as_ref().map_or("auto", |r| r.canary.as_str());
        // GPU raster (renderer.raster) is no more bit-exact across drivers than a GPU WebGL profile
        let gpu_profile = crate::render::gpu_profile(p) || env.gpu_raster();
        // the adapter the render really uses (its WebGL renderer string with the driver), not just any GPU of the host
        let gpu = if setting != "exact" && gpu_profile {
            env.gpu_pick.as_ref().map(|s| s.identity()).or_else(crate::caps::gpu_identity)
        } else {
            None
        };
        Policy::from_setting_on(setting, gpu_profile, identity(&env.chrome_version, gpu.as_deref()))
    }

    /// `setting` is `renderer.canary`: "exact" compares bytes, "tolerance" applies [`DEFAULT_TOLERANCE`], and "auto"
    /// is exact except on a GPU profile ([`Policy::AutoGpu`]).
    pub fn from_setting_on(setting: &str, gpu_profile: bool, identity: String) -> Policy {
        match setting {
            "tolerance" => Policy::Tolerance { tol: DEFAULT_TOLERANCE, identity },
            "exact" => Policy::Exact,
            _ if gpu_profile => Policy::AutoGpu { tol: DEFAULT_TOLERANCE, identity },
            _ => Policy::Exact,
        }
    }

    pub fn judge(&self, a: &[u8], b: &[u8]) -> (bool, Measure) {
        let delta = match self {
            Policy::Tolerance { tol, .. } | Policy::AutoGpu { tol, .. } => tol.delta,
            Policy::Exact => 0,
        };
        let m = measure(a, b, delta);
        let ok = match self {
            Policy::Exact | Policy::AutoGpu { .. } => m.exact(),
            Policy::Tolerance { tol, .. } => tol.accepts(&m),
        };
        (ok, m)
    }

    /// The report entry that says which comparison was applied (`determinism` in the execution report).
    pub fn describe(&self, records: Vec<Value>) -> Value {
        match self {
            Policy::Exact => json!({ "canary": "exact", "guarantee": "bit-exact: the canary frame was identical on a fresh page" }),
            Policy::Tolerance { tol, identity } | Policy::AutoGpu { tol, identity } => {
                let exact = records.iter().all(|r| r["exact"].as_bool().unwrap_or(false));
                let name = if matches!(self, Policy::AutoGpu { .. }) { "auto" } else { "tolerance" };
                json!({ "canary": name, "renderer_identity": identity, "tolerance": tol.json(), "checked": records,
                    "guarantee": if exact { "bit-exact on the frames the canary checked (a tolerance was allowed but not needed)" }
                        else { "within tolerance: at least one canary frame differed on a fresh page by no more than the stated tolerance" } })
            }
        }
    }
}

/// The result of one canary comparison, as stored in the report.
pub fn record(scene: &str, frame: u32, m: &Measure) -> Value {
    json!({ "scene": scene, "frame": frame, "exact": m.exact(), "measured": m.json() })
}

/// `W_CANARY_WITHIN_TOLERANCE` for each canary frame that was accepted without being bit-exact (`determinism` is the
/// report entry [`Policy::describe`] wrote): the render succeeded and says so, with the numbers, instead of failing.
pub fn warnings(determinism: &Value) -> Vec<Value> {
    let checked = determinism["checked"].as_array().map(Vec::as_slice).unwrap_or_default();
    checked
        .iter()
        .filter(|r| r["exact"] == false)
        .map(|r| {
            let m = &r["measured"];
            json!({ "code": "W_CANARY_WITHIN_TOLERANCE",
                "message": format!("determinism canary: scene '{}' frame {} differed on a fresh page within the tolerance ({} of {} pixels differ, {} over the delta, max channel delta {}/255, PSNR {} dB) on {}",
                    r["scene"].as_str().unwrap_or(""), r["frame"], m["differing_pixels"], m["pixels"], m["pixels_over_delta"], m["max_delta"],
                    m["psnr_db"], determinism["renderer_identity"].as_str().unwrap_or("this renderer")),
                "fix": "nothing to do for a GPU profile (the output is within tolerance, not bit-exact); set renderer.canary to \"exact\" to fail instead, or render on the CPU baseline for bit-exact output" })
        })
        .collect()
}

fn write_png(path: &Path, rgba: &[u8], w: u32, h: u32) -> Result<()> {
    let mut e = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(path)?), w, h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header()?.write_image_data(rgba)?;
    Ok(())
}

/// Frames to triage a canary failure without rerunning: both captured images, an amplified difference image and the
/// per-frame hashes, in `dir`. `third` is a second fresh page's hash when one was rendered: equal to `fresh` means
/// fresh pages agree with each other and only the long-running page differs (state carried across frames).
pub struct Diag<'a> {
    pub scene: &'a str,
    pub frame: u32,
    pub sequential_png: &'a [u8],
    pub fresh_png: &'a [u8],
    pub sequential_rgba: &'a [u8],
    pub fresh_rgba: &'a [u8],
    pub size: (u32, u32),
    pub second_fresh_hash: Option<String>,
    pub identity: String,
}

pub fn write_diag(dir: &Path, d: &Diag, m: &Measure) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let stem = format!("{}-f{:06}", d.scene, d.frame);
    std::fs::write(dir.join(format!("{stem}-sequential.png")), d.sequential_png)?;
    std::fs::write(dir.join(format!("{stem}-fresh.png")), d.fresh_png)?;
    let diff: Vec<u8> = d
        .sequential_rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(d.fresh_rgba.as_chunks::<4>().0)
        .flat_map(|(x, y)| [0, 1, 2].map(|c| x[c].abs_diff(y[c]).saturating_mul(16)).into_iter().chain([255]))
        .collect();
    write_png(&dir.join(format!("{stem}-diff.png")), &diff, d.size.0, d.size.1)?;
    let seq = blake3::hash(d.sequential_rgba).to_hex().to_string();
    let fresh = blake3::hash(d.fresh_rgba).to_hex().to_string();
    let carried = d.second_fresh_hash.as_ref().map(|h| *h == fresh);
    let j = json!({ "scene": d.scene, "frame": d.frame, "renderer_identity": d.identity, "sequential_hash": seq, "fresh_hash": fresh,
        "second_fresh_hash": d.second_fresh_hash, "fresh_pages_agree": carried, "measured": m.json(),
        "reading": match carried { Some(true) => "two fresh pages agree and the scene run differs: state carried across frames or concurrent GPU use in the run",
            Some(false) => "fresh pages disagree with each other: the renderer itself is not repeatable for this frame", None => "no second fresh page rendered" },
        "diff_image": "channel difference x16, clamped" });
    std::fs::write(dir.join(format!("{stem}.json")), serde_json::to_vec_pretty(&j)?)?;
    Ok(())
}

/// The message of the `E_NONDETERMINISTIC` error, with the measured numbers and where the evidence went.
pub fn failure_text(policy: &Policy, m: &Measure, dir: &Path, second_fresh_agrees: Option<bool>) -> String {
    let rule = match policy {
        Policy::Exact => "exact comparison".to_string(),
        Policy::AutoGpu { tol, identity } => format!(
            "auto policy on a GPU: exact first, the tolerance (delta {}, at most {}% of pixels over it, PSNR >= {} dB, ceiling {}) only when fresh pages disagree, on {identity}",
            tol.delta,
            tol.max_fraction * 100.0,
            tol.min_psnr,
            tol.ceiling
        ),
        Policy::Tolerance { tol, identity } => format!(
            "tolerance policy (delta {}, at most {}% of pixels over it, PSNR >= {} dB, ceiling {}) on {identity}",
            tol.delta,
            tol.max_fraction * 100.0,
            tol.min_psnr,
            tol.ceiling
        ),
    };
    let note = match second_fresh_agrees {
        Some(true) => "; a second fresh page matched the fresh frame, so the scene run is the odd one out",
        Some(false) => "; a second fresh page differed too, so the renderer is not repeatable here",
        None => "",
    };
    format!(
        "determinism canary: the same frame rendered on a fresh page differs ({}; {rule}{note}); frames and diff written to {}; the scene is not cached",
        m.text(),
        dir.display()
    )
}

/// Where the evidence of a canary failure goes: `<output file name>.canary/` next to the output file (`out.mp4.canary/`).
pub fn diag_dir(out: &Path) -> std::path::PathBuf {
    let name = out.file_name().map_or_else(|| "output".into(), |s| s.to_string_lossy().into_owned());
    out.with_file_name(format!("{name}.canary"))
}

/// Which scene frame a comparison is about, its output size and where failure evidence goes.
#[derive(Clone, Copy)]
pub struct At<'a> {
    pub scene: &'a str,
    pub frame: u32,
    pub size: (u32, u32),
    pub dir: &'a Path,
}

/// Compare the scene run's frame with the same frame rendered on a fresh page. Ok = the record for the report;
/// Err = `E_NONDETERMINISTIC` with the measured numbers, after the frames and a diff image were written to `dir`.
/// `second_fresh` renders the frame on one more fresh page (hash) and runs only on a failure.
pub fn compare(policy: &Policy, at: &At, run: &Frame, fresh: &Frame, second_fresh: impl FnOnce() -> Option<String>) -> Result<Value> {
    let At { scene, frame: f, size, dir } = *at;
    let (ok, m) = policy.judge(&run.rgba, &fresh.rgba);
    if ok {
        return Ok(record(scene, f, &m));
    }
    // GPU noise below the delta (a few pixels 1/255 apart) is no carried state: accepted without a second page
    if let Policy::AutoGpu { tol, .. } = policy
        && m.over_delta == 0
        && tol.accepts(&m)
    {
        return Ok(record(scene, f, &m));
    }
    let second = second_fresh();
    let agree = second.as_ref().map(|h| *h == blake3::hash(&fresh.rgba).to_hex().to_string());
    if let Policy::AutoGpu { tol, .. } = policy
        && agree == Some(false)
        && tol.accepts(&m)
    {
        return Ok(record(scene, f, &m));
    }
    let identity = match policy {
        Policy::Tolerance { identity, .. } | Policy::AutoGpu { identity, .. } => identity.clone(),
        Policy::Exact => String::new(),
    };
    let d = Diag {
        scene,
        frame: f,
        sequential_png: &run.png,
        fresh_png: &fresh.png,
        sequential_rgba: &run.rgba,
        fresh_rgba: &fresh.rgba,
        size,
        second_fresh_hash: second,
        identity,
    };
    let wrote = write_diag(dir, &d, &m);
    let mut text = failure_text(policy, &m, dir, agree);
    if let Err(e) = wrote {
        text.push_str(&format!(" (writing the evidence failed: {e})"));
    }
    Err(render_error("E_NONDETERMINISTIC", scene, Some(f), text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(n: usize, v: u8) -> Vec<u8> {
        std::iter::repeat_n([v, v, v, 255], n).flatten().collect()
    }

    #[test]
    fn identical_frames_measure_exact_and_pass_both_policies() {
        let a = frame(100, 7);
        let m = measure(&a, &a, 2);
        assert!(m.exact() && m.psnr.is_infinite() && m.max_delta == 0);
        assert!(Policy::Exact.judge(&a, &a).0);
        assert!(Policy::from_setting_on("tolerance", false, "x".into()).judge(&a, &a).0);
    }

    #[test]
    fn exact_policy_rejects_a_single_bit() {
        let a = frame(100, 7);
        let mut b = a.clone();
        b[0] = 8;
        assert!(!Policy::Exact.judge(&a, &b).0);
        assert_eq!(Policy::from_setting_on("auto", false, "x".into()), Policy::Exact);
    }

    #[test]
    fn tolerance_math() {
        let a = frame(10_000, 100);
        // 5 pixels (0.05%) off by 2: inside delta, inside the budget
        let mut b = a.clone();
        for p in 0..5 {
            b[p * 4] = 102;
        }
        let m = measure(&a, &b, 2);
        assert_eq!((m.differing, m.over_delta, m.max_delta), (5, 0, 2));
        assert!(DEFAULT_TOLERANCE.accepts(&m));
        // 5 pixels off by 20: over delta on 0.05% of pixels, fraction ok, below ceiling
        let mut c = a.clone();
        for p in 0..5 {
            c[p * 4] = 120;
        }
        let m = measure(&a, &c, 2);
        assert_eq!((m.over_delta, m.max_delta), (5, 20));
        assert!(DEFAULT_TOLERANCE.accepts(&m));
        // 20 pixels (0.2%) off by 3: over the fraction
        let mut d = a.clone();
        for p in 0..20 {
            d[p * 4] = 103;
        }
        assert!(!DEFAULT_TOLERANCE.accepts(&measure(&a, &d, 2)));
        // one pixel off by 200: fraction tiny, ceiling rejects it
        let mut e = a.clone();
        e[0] = 255;
        assert!(!DEFAULT_TOLERANCE.accepts(&measure(&a, &e, 2)));
        // a uniform +1 on RGB is within delta everywhere; its MSE is 3/4 (alpha equal), PSNR 49.4 dB < 50
        let f = frame(10_000, 101);
        let m = measure(&a, &f, 2);
        assert_eq!(m.over_delta, 0);
        assert!((m.psnr - 10.0 * (255.0f64 * 255.0 / 0.75).log10()).abs() < 1e-9);
        assert!(!DEFAULT_TOLERANCE.accepts(&m));
    }

    #[test]
    fn psnr_floor_rejects_broad_small_error() {
        let a = frame(10_000, 100);
        let b = frame(10_000, 102); // +2 on RGB everywhere: PSNR ~ 45 dB
        let m = measure(&a, &b, 2);
        assert_eq!(m.over_delta, 0);
        assert!(m.psnr < 50.0);
        assert!(!DEFAULT_TOLERANCE.accepts(&m));
    }

    #[test]
    fn identity_is_keyed_by_driver_and_browser() {
        let a = identity("158.0.1", Some("nvidia:RTX PRO 6000, 580.126.20"));
        assert_ne!(a, identity("158.0.1", Some("nvidia:RTX PRO 6000, 580.200.00")));
        assert_ne!(a, identity("159.0.0", Some("nvidia:RTX PRO 6000, 580.126.20")));
        assert_ne!(a, identity("158.0.1", None));
        assert_eq!(a, identity("158.0.1", Some("nvidia:RTX PRO 6000, 580.126.20")));
        let p = Policy::from_setting_on("tolerance", false, a.clone());
        let d = p.describe(vec![record("s", 10, &measure(&frame(4, 1), &frame(4, 2), 2))]);
        assert_eq!(d["renderer_identity"], a);
        assert!(d["guarantee"].as_str().unwrap().starts_with("within tolerance"));
        assert!(Policy::Exact.describe(vec![])["guarantee"].as_str().unwrap().starts_with("bit-exact"));
    }

    #[test]
    fn auto_on_a_gpu_accepts_noise_below_the_delta_and_unrepeatable_gpus() {
        assert_eq!(Policy::from_setting_on("auto", false, "x".into()), Policy::Exact);
        assert_eq!(Policy::from_setting_on("exact", true, "x".into()), Policy::Exact);
        let auto = Policy::from_setting_on("auto", true, "id".into());
        assert!(matches!(auto, Policy::AutoGpu { .. }));
        let a = frame(1000, 10);
        let mut b = a.clone();
        b[0] = 11;
        assert!(!auto.judge(&a, &b).0, "bytes are compared first");
        let (run, fresh) = (Frame { rgba: a.into(), png: Vec::new().into() }, Frame { rgba: b.into(), png: Vec::new().into() });
        let at = At { scene: "s", frame: 1, size: (1, 1000), dir: &std::env::temp_dir().join("mosio-canary-auto-test") };
        let other = Some("not-the-same-hash".to_string());
        let rec = compare(&auto, &at, &run, &fresh, || other.clone()).unwrap();
        assert_eq!(rec["exact"], false);
        assert!(auto.describe(vec![rec])["guarantee"].as_str().unwrap().starts_with("within tolerance"));
        // a difference below the delta is accepted even when a second page matches the first (no second page needed)
        let same = Some(blake3::hash(&fresh.rgba).to_hex().to_string());
        let rec = compare(&auto, &at, &run, &fresh, || panic!("no second page for noise below the delta")).unwrap();
        assert_eq!(rec["measured"]["pixels_over_delta"], 0);
        // over the delta and reproduced by a second page: the scene run is the odd one out, still a failure
        let mut c = fresh.rgba.to_vec();
        c[0] = 40;
        let over = Frame { rgba: c.into(), png: Vec::new().into() };
        let same_over = Some(blake3::hash(&over.rgba).to_hex().to_string());
        assert!(compare(&auto, &at, &run, &over, || same_over.clone()).is_err());
        // over the delta but the fresh pages disagree too: the GPU is not repeatable, within tolerance is accepted
        assert!(compare(&auto, &at, &run, &over, || other.clone()).is_ok());
        let _ = same;
        // exact never relaxes
        assert!(compare(&Policy::Exact, &at, &run, &fresh, || other.clone()).is_err());
        let _ = std::fs::remove_dir_all(at.dir);
    }

    #[test]
    fn the_windows_report_frame_passes_auto_on_a_gpu_with_a_warning() {
        // scene 'c' frame 10 of the report: 46 of 2073600 pixels differ by 1/255, PSNR ~100 dB, and a second fresh page
        // matched the fresh frame. That failed the render; it is driver noise and now passes with a warning.
        let n = 1920 * 1080;
        let a = frame(n, 128);
        let mut b = a.clone();
        for p in 0..46 {
            b[p * 4 * 997] = 129;
        }
        let auto = Policy::from_setting_on("auto", true, "chromium/158; gpu=nvidia:RTX 3060 Laptop GPU, 617.42".into());
        let (run, fresh) = (Frame { rgba: a.into(), png: Vec::new().into() }, Frame { rgba: b.into(), png: Vec::new().into() });
        let at = At { scene: "c", frame: 10, size: (1920, 1080), dir: &std::env::temp_dir().join("mosio-canary-report-test") };
        let rec = compare(&auto, &at, &run, &fresh, || None).expect("within tolerance");
        assert_eq!((rec["measured"]["differing_pixels"].as_u64(), rec["measured"]["max_delta"].as_u64()), (Some(46), Some(1)));
        let det = auto.describe(vec![rec]);
        let w = warnings(&det);
        assert_eq!(w.len(), 1);
        assert_eq!(w[0]["code"], "W_CANARY_WITHIN_TOLERANCE");
        let msg = w[0]["message"].as_str().unwrap();
        assert!(msg.contains("scene 'c' frame 10") && msg.contains("46 of 2073600") && msg.contains("RTX 3060"), "{msg}");
        // exact frames warn about nothing; "exact" still fails the same frame
        assert!(warnings(&Policy::Exact.describe(vec![])).is_empty());
        assert!(compare(&Policy::Exact, &at, &run, &fresh, || None).is_err());
        let tol = Policy::from_setting_on("tolerance", true, "id".into());
        assert!(compare(&tol, &at, &run, &fresh, || None).is_ok());
        let _ = std::fs::remove_dir_all(at.dir);
    }

    #[test]
    fn diag_dir_keeps_the_full_output_name() {
        assert_eq!(diag_dir(Path::new("/tmp/w/out.mp4")), Path::new("/tmp/w/out.mp4.canary"));
        assert_eq!(diag_dir(Path::new("out")), Path::new("out.canary"));
    }

    #[test]
    fn failure_text_carries_numbers_and_diag_files_are_written() {
        let a = frame(16, 10);
        let mut b = a.clone();
        b[0] = 90;
        let m = measure(&a, &b, 0);
        let dir = std::env::temp_dir().join(format!("mosio-canary-test-{}", std::process::id()));
        let d = Diag {
            scene: "loop",
            frame: 10,
            sequential_png: b"a",
            fresh_png: b"b",
            sequential_rgba: &a,
            fresh_rgba: &b,
            size: (4, 4),
            second_fresh_hash: None,
            identity: "id".into(),
        };
        write_diag(&dir, &d, &m).unwrap();
        for f in ["loop-f000010-sequential.png", "loop-f000010-fresh.png", "loop-f000010-diff.png", "loop-f000010.json"] {
            assert!(dir.join(f).exists(), "{f}");
        }
        let t = failure_text(&Policy::Exact, &m, &dir, Some(true));
        assert!(t.contains("max channel delta 80/255") && t.contains("1 of 16 pixels"), "{t}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
