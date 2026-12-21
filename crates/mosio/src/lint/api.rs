use super::*;

// ---------------------------------------------------------------------------------------------------------------
// Entropy and clocks the page runtime cannot reach (W_NONDETERMINISTIC_API). Math.random, crypto.getRandomValues,
// crypto.randomUUID, Date, performance.now/timeOrigin, requestAnimationFrame and timers are seeded or virtual in
// the page, so they are not reported. Matched on the comment- and string-blanked script text.

/// (pattern, the API as reported, why it is not deterministic, fix)
pub(super) type ApiRule = (Regex, &'static str, &'static str, &'static str);
pub(super) static NONDETERMINISTIC: LazyLock<Vec<ApiRule>> = LazyLock::new(|| {
    vec![
        (
            Regex::new(r"\bnew\s+(?:Shared)?Worker\s*\(|\b(?:audio|paint|animation|layout)Worklet\s*\.\s*addModule\s*\(").unwrap(),
            "a worker or worklet",
            "it runs outside the page runtime, so Math.random, Date, performance.now and timers inside it are real (unseeded, wall clock)",
            "compute in the page, or pass __mosio.seed and the frame time (__mosio.onSeek) to the worker and derive everything from them",
        ),
        (
            Regex::new(r"\bdocument\s*\.\s*timeline\s*\.\s*currentTime\b").unwrap(),
            "document.timeline.currentTime",
            "it is the browser's animation clock, not the frame clock",
            "read the scene time from __mosio.time or the t argument of __mosio.onSeek",
        ),
        (
            Regex::new(r"\bperformance\s*\.\s*(?:timing|getEntries(?:ByType|ByName)?|mark|measure)\b").unwrap(),
            "performance timing entries",
            "their timestamps come from the real clock; only performance.now() and timeOrigin are virtual",
            "use performance.now() or __mosio.time",
        ),
        (
            // the usual names of an event parameter only, so a data field called timeStamp is not reported
            Regex::new(r"\b(?:e|ev|evt|event)\s*\.\s*timeStamp\b").unwrap(),
            "Event.timeStamp",
            "event timestamps come from the real clock",
            "use performance.now() or __mosio.time",
        ),
        (
            Regex::new(r"\bsubtle\s*\.\s*generateKey\s*\(").unwrap(),
            "crypto.subtle.generateKey",
            "generated keys are random and not seeded",
            "derive values from crypto.getRandomValues or Math.random (both seeded per scene)",
        ),
        (
            Regex::new(r"\.\s*contentWindow\b").unwrap(),
            "another frame's window (contentWindow)",
            "the page runtime is installed in the scene document only, so Math.random, crypto, Date and timers of a frame's window are real",
            "draw in the scene document, or derive the frame's values from the scene's seeded APIs and __mosio.time",
        ),
    ]
});

/// A bundled third-party file the project ships (minified, or under a vendor directory): its code is not the scene's,
/// and its feature probes would be reported as uses.
pub(super) fn vendored(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.ends_with(".min.js") || p.ends_with(".min.mjs") || p.split('/').any(|c| c == "vendor" || c == "node_modules" || c == "third_party")
}

/// One finding per API per file, at its first use.
pub(super) fn nondeterministic_apis(sc: &Scan) -> Vec<Finding> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (ji, js) in sc.scripts.iter().enumerate() {
        if vendored(&sc.files[js.file].0) {
            continue;
        }
        for (re, api, why, fix) in NONDETERMINISTIC.iter() {
            if let Some(m) = re.find(&js.skel)
                && seen.insert((js.file, *api))
            {
                out.push(Finding {
                    code: "W_NONDETERMINISTIC_API",
                    file: sc.files[js.file].0.clone(),
                    line: sc.line(ji, m.start()),
                    message: format!(
                        "uses {api}, which Mosio does not seed or freeze: {why}; frames can differ between renders and from preview"
                    ),
                    fix: (*fix).to_string(),
                });
            }
        }
    }
    out
}

static CLOCK_CALL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(requestAnimationFrame|setTimeout|setInterval)\s*\(").unwrap());

/// A scene whose own script calls requestAnimationFrame, setTimeout or setInterval is "stateful": its picture depends on
/// every frame before it, so it cannot seek straight to a frame and a render replays it from frame 0 (a long scene
/// renders on one page instead of in parallel slices). One finding per file, at its first call.
pub(super) fn replay_fallback(sc: &Scan) -> Vec<Finding> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (ji, js) in sc.scripts.iter().enumerate() {
        if vendored(&sc.files[js.file].0) {
            continue;
        }
        if let Some(c) = CLOCK_CALL.captures(&js.skel)
            && let m = c.get(1).expect("group 1")
            && seen.insert(js.file)
        {
            out.push(Finding {
                code: "W_REPLAY_FALLBACK",
                file: sc.files[js.file].0.clone(),
                line: sc.line(ji, m.start()),
                message: format!(
                    "calls {}, so the scene cannot seek straight to a frame: every render replays it from frame 0 and it renders on one page, which makes a long scene slow",
                    m.as_str()
                ),
                fix: "drive the picture from the GSAP timeline (a paused timeline registered with __mosio.timeline) or __mosio.onSeek(t) instead of rAF/timers; remove the call if it is only a leftover (e.g. an imported HyperFrames loop)".into(),
            });
        }
    }
    out
}

static BIG_BOX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|[;{\s])(?:width|height)\s*:\s*(\d{4,})(?:\.\d+)?px").unwrap());

/// An "endless canvas": a CSS box 4000 px or more on a side that a camera moves or scales. Chromium rasterises it again at
/// every new scale, on the CPU, every frame (a 7100x7600 dot grid made a 60 s render 3x slower: 339 s against 114 s with
/// `will-change: transform` on the camera). One finding per file, when the file names no `will-change`.
pub(super) fn big_canvas(sc: &Scan) -> Vec<Finding> {
    let mut out = Vec::new();
    for (fi, (name, text)) in sc.files.iter().enumerate() {
        if vendored(name) || !name.ends_with(".html") || text.contains("will-change") {
            continue;
        }
        if let Some(m) = BIG_BOX.captures(text).filter(|c| c[1].parse::<u32>().is_ok_and(|n| n >= 4000)).and_then(|c| c.get(1)) {
            out.push(Finding {
                code: "W_BIG_ANIMATED_LAYER",
                file: name.clone(),
                line: sc.line_at(fi, m.start()),
                message: format!("a box {}px on a side: if a camera moves or scales it, Chromium re-rasterises it every frame and the render is several times slower", m.as_str()),
                fix: "add `will-change: transform` to the element the timeline moves or scales (the camera wrapper) so it is rasterised once; or keep only what is near the view in the DOM".into(),
            });
        }
    }
    out
}

impl Tween {
    /// One cycle: duration plus stagger plus the repeat delay.
    pub(super) fn len_one(&self) -> f64 {
        let n = self.count() as f64;
        let st = match self.settings.get("stagger") {
            Some(v) => num(v).map_or(0.0, |e| e * (n - 1.0)),
            None => 0.0,
        };
        self.dur + st + self.settings.get("repeatDelay").and_then(|v| num(v)).unwrap_or(0.0)
    }
}
