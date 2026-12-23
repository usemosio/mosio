//! `Project::check`: the static validation of a single-video project.

use super::*;

impl Project {
    /// Static validation without touching the browser. `check_files` also requires every
    /// referenced file to exist (generated assets must have been produced first).
    pub fn check(&self, dir: &Path, check_files: bool) -> CheckReport {
        if self.videos.is_some() {
            return self.check_videos(dir, check_files);
        }
        let mut errors = Vec::new();
        let mut warnings = Vec::new();
        let declared = self.check_structure(&mut errors);
        self.check_paths_and_outputs(dir, check_files, &declared, &mut errors, &mut warnings);
        warnings.extend(crate::timing::check_warnings(self));
        if check_files {
            warnings.extend(crate::scene_audio::unmixed_issues(self, dir));
        }
        let total = self.total_frames();
        CheckReport {
            project: self.name.clone(),
            dir: dir.to_path_buf(),
            total_frames: total,
            duration_s: total as f64 / self.fps.as_f64().max(1.0),
            scenes: self.scenes.len(),
            errors,
            warnings,
        }
    }

    /// Format, frame size, timing, scenes, transitions, libraries, audio, tracks and captions. Returns the declared
    /// asset paths (`assets` and `shared`), which the path checks use next.
    fn check_structure(&self, errors: &mut Vec<Issue>) -> HashSet<&str> {
        let mut err = |code, message: String, fix: &str| errors.push(Issue { code, message, fix: fix.into() });

        if !FORMAT_VERSIONS.contains(&self.mosio) {
            err("E_FORMAT_VERSION", format!("unsupported format version {}", self.mosio), "set \"mosio\": 1 (or 0)");
        }
        if self.mosio == 0 {
            for f in self.v1_fields() {
                err(
                    "E_FORMAT_FIELD",
                    format!("{f} needs format version 1, but the manifest says \"mosio\": 0"),
                    "run `mosio migrate P` (it sets \"mosio\": 1 and records a revision)",
                );
            }
        }
        if self.scenes.iter().any(|s| s.primary.is_some()) {
            err(
                "E_VIDEO_POOL",
                "a scene sets \"primary\" but the manifest has no videos block".into(),
                "remove \"primary\" or add a videos block",
            );
        }
        for k in self.extensions.keys() {
            // vendor.name: at least two parts, none empty (the schema's pattern)
            if k.split('.').count() < 2 || k.split('.').any(str::is_empty) {
                err("E_EXTENSION_NAME", format!("extension key '{k}' is not namespaced"), "name it \"vendor.name\"");
            }
        }
        if self.width == 0 || self.height == 0 || self.width % 2 == 1 || self.height % 2 == 1 {
            err("E_SIZE", format!("size {}x{} must be non-zero and even (yuv420p)", self.width, self.height), "use even dimensions");
        } else if self.width > MAX_SIDE || self.height > MAX_SIDE || u64::from(self.width) * u64::from(self.height) > MAX_PIXELS {
            err(
                "E_SIZE_LIMIT",
                format!("size {}x{} is over the limit ({MAX_SIDE} per side, {MAX_PIXELS} pixels)", self.width, self.height),
                "use a smaller frame size",
            );
        }
        if self.total_frames() > MAX_TOTAL_FRAMES {
            err(
                "E_FRAMES_LIMIT",
                format!("the project runs {} frames, over the limit of {MAX_TOTAL_FRAMES}", self.total_frames()),
                "shorten the scenes or split the video",
            );
        }
        if !(1.0..=120.0).contains(&self.fps.as_f64()) {
            err("E_FPS", format!("fps {} out of range 1..=120", self.fps), "use an fps such as 30");
        } else if !self.fps.is_integer() {
            err(
                "E_FPS_UNSUPPORTED",
                format!("fps {} is fractional; the format accepts it, this engine renders integer fps only", self.fps),
                "use an integer fps such as 30 for now",
            );
        }
        if let Some(t) = &self.time {
            if t.mode != "cfr" {
                err("E_TIME_UNSUPPORTED", format!("time.mode '{}'", t.mode), "use \"cfr\" (constant frame rate)");
            }
            if t.audio_rate != 48000 {
                err("E_TIME_UNSUPPORTED", format!("time.audio_rate {}", t.audio_rate), "use 48000");
            }
        }
        if self.scenes.is_empty() && self.tracks.is_empty() {
            err("E_NO_SCENES", "project has no scenes".into(), "add at least one scene");
        }
        let mut ids = HashSet::new();
        for s in &self.scenes {
            if !ids.insert(s.id.as_str()) {
                err("E_DUPLICATE_SCENE", format!("scene id '{}' is used twice", s.id), "give every scene a unique id");
            }
            if s.id.is_empty() || !s.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                err("E_SCENE_ID", format!("scene id '{}' must be [A-Za-z0-9_-]+", s.id), "rename the scene");
            }
            if s.frames == 0 {
                err("E_SCENE_FRAMES", format!("scene '{}' has 0 frames", s.id), "set frames > 0");
            }
        }
        for t in &self.transitions {
            let pos = |id: &str| self.scenes.iter().position(|s| s.id == id);
            match (pos(&t.from), pos(&t.to)) {
                (Some(a), Some(b)) if b == a + 1 => {
                    let min = self.scenes[a].frames.min(self.scenes[b].frames);
                    if t.frames == 0 || t.frames > min {
                        err(
                            "E_TRANSITION_FRAMES",
                            format!("transition {}>{} has {} frames (allowed 1..={min})", t.from, t.to, t.frames),
                            "shorten the transition",
                        );
                    }
                }
                (Some(_), Some(_)) => err(
                    "E_TRANSITION_ORDER",
                    format!("transition {}>{} joins scenes that are not adjacent", t.from, t.to),
                    "transitions must join consecutive scenes",
                ),
                _ => err("E_TRANSITION_SCENE", format!("transition {}>{} names an unknown scene", t.from, t.to), "use existing scene ids"),
            }
            if TRANSITION_KINDS.contains(&t.effect()) {
                if !t.params.is_empty() {
                    err(
                        "E_TRANSITION_UNSUPPORTED",
                        format!("transition {}>{}: '{}' takes no params", t.from, t.to, t.kind),
                        "remove \"params\"",
                    );
                }
                if t.easing.as_deref().is_some_and(|e| e != "linear") {
                    err(
                        "E_TRANSITION_UNSUPPORTED",
                        format!("transition {}>{}: easing '{}' is not supported", t.from, t.to, t.easing.as_deref().unwrap_or_default()),
                        "use \"linear\" or leave easing out",
                    );
                }
            } else if t.kind.contains('.') {
                err(
                    "E_TRANSITION_UNSUPPORTED",
                    format!("transition kind '{}' is not implemented by this engine", t.kind),
                    "use crossfade, wipe-left or push-left",
                );
            } else {
                err("E_TRANSITION_KIND", format!("unknown transition kind '{}'", t.kind), "use crossfade, wipe-left or push-left");
            }
        }
        // every scene needs at least one frame of its own between its incoming and outgoing transitions
        for (i, s) in self.scenes.iter().enumerate() {
            let len = |a: usize, b: usize| {
                self.transitions.iter().find(|t| t.from == self.scenes[a].id && t.to == self.scenes[b].id).map_or(0, |t| t.frames as u64)
            };
            let t_in = if i > 0 { len(i - 1, i) } else { 0 };
            let t_out = if i + 1 < self.scenes.len() { len(i, i + 1) } else { 0 };
            if s.frames > 0 && t_in + t_out >= s.frames as u64 {
                err(
                    "E_SCENE_FRAMES",
                    format!("scene '{}' has {} frames but its transitions take {}", s.id, s.frames, t_in + t_out),
                    "lengthen the scene or shorten its transitions",
                );
            }
        }
        if self.background == "transparent"
            && self
                .output
                .get("default")
                .and_then(|o| o.get("pix_fmt"))
                .and_then(|v| v.as_str())
                .is_some_and(|f| !f.starts_with("yuva") && !f.starts_with("rgba"))
        {
            err(
                "E_ALPHA_FORMAT",
                "transparent background with a non-alpha default pix_fmt".into(),
                "use an alpha preset (prores_ks 4444 or libvpx-vp9 yuva420p)",
            );
        }
        for lib in &self.libraries {
            if !lib.contains('@') {
                err("E_LIBRARY_PIN", format!("library '{lib}' has no pinned version"), "write it as name@version");
            }
        }
        let declared: HashSet<&str> = self.assets.iter().chain(self.shared.iter()).map(String::as_str).collect();
        for a in &self.audio {
            if !declared.contains(a.src.as_str()) {
                err("E_UNDECLARED_ASSET", format!("audio '{}' uses undeclared file {}", a.id, a.src), "add it to \"assets\"");
            }
        }
        let mut clip_ids = HashSet::new();
        for t in &self.tracks {
            if !matches!(t.kind.as_str(), "video" | "audio") {
                err("E_TRACK_KIND", format!("track '{}' has kind '{}'", t.id, t.kind), "use \"video\" or \"audio\"");
            }
            if let Some(d) = &t.duck {
                let key = self.tracks.iter().find(|k| k.id == d.under);
                let why = if t.kind != "audio" {
                    Some("only an audio track can duck".to_string())
                } else if d.under == t.id {
                    Some("a track cannot duck under itself".into())
                } else if key.is_none_or(|k| k.kind != "audio") {
                    Some(format!("'{}' is not an audio track", d.under))
                } else if key.is_some_and(|k| k.duck.is_some()) {
                    Some(format!("'{}' ducks itself; a duck key must not duck", d.under))
                } else if !(-40.0..=-1.0).contains(&d.db)
                    || d.attack_ms > 2000
                    || d.release_ms > 4000
                    || !(-80.0..=-10.0).contains(&d.threshold_db)
                {
                    Some("db -40..-1, attack_ms 0..2000, release_ms 0..4000, threshold_db -80..-10".into())
                } else {
                    None
                };
                if let Some(why) = why {
                    err(
                        "E_TRACK_DUCK",
                        format!("track '{}' duck: {why}", t.id),
                        "name another audio track in \"under\" and keep the values in range",
                    );
                }
            }
            for c in &t.clips {
                if !clip_ids.insert(c.id.as_str()) {
                    err("E_DUPLICATE_CLIP", format!("clip id '{}' is used twice", c.id), "give every clip a unique id");
                }
                if let Some(l) = &c.label
                    && (l.trim().is_empty() || l.chars().count() > MAX_CLIP_LABEL_CHARS || l.chars().any(char::is_control))
                {
                    err(
                        "E_CLIP_LABEL",
                        format!(
                            "clip '{}' label must be 1 to {MAX_CLIP_LABEL_CHARS} characters of plain text (no control characters)",
                            c.id
                        ),
                        "shorten the label, or remove it",
                    );
                }
                if c.frames == 0 {
                    err("E_CLIP_FRAMES", format!("clip '{}' has 0 frames", c.id), "set frames > 0");
                }
                if !declared.contains(c.src.as_str()) {
                    err("E_UNDECLARED_ASSET", format!("clip '{}' uses undeclared file {}", c.id, c.src), "add it to \"assets\"");
                }
                for (what, v) in [("source_in", &c.source_in), ("speed", &c.speed)] {
                    if let Some(v) = v {
                        match crate::media::Rational::from_json(v) {
                            Ok(r) if what == "speed" && !crate::audio::speed_supported(r) => err(
                                "E_SPEED",
                                format!("clip '{}' speed {r} outside 1/4..=8 (0 = freeze)", c.id),
                                "use 0 (freeze) or a speed in 1/4..=8",
                            ),
                            Ok(r) if what == "source_in" && r.num < 0 => {
                                err("E_SOURCE_IN", format!("clip '{}' source_in is negative", c.id), "use >= 0")
                            }
                            Ok(_) => {}
                            Err(e) => {
                                err("E_RATIONAL", format!("clip '{}' {what}: {e}", c.id), "use a number, \"a/b\" or a decimal string")
                            }
                        }
                    }
                }
                if let Some(f) = &c.fit
                    && !matches!(f.as_str(), "contain" | "cover" | "fill" | "none")
                {
                    err("E_FIT", format!("clip '{}' fit '{f}'", c.id), "use contain, cover, fill or none");
                }
                if let Some(a) = &c.alpha
                    && !matches!(a.as_str(), "auto" | "straight" | "premultiplied" | "ignore")
                {
                    err("E_ALPHA_MODE", format!("clip '{}' alpha '{a}'", c.id), "use auto, straight, premultiplied or ignore");
                }
                if let Some(g) = &c.grade {
                    for (name, v, lo, hi) in [
                        ("exposure", g.exposure, -4.0, 4.0),
                        ("contrast", g.contrast, 0.0, 3.0),
                        ("saturation", g.saturation, 0.0, 3.0),
                        ("temperature", g.temperature, -1.0, 1.0),
                    ] {
                        if v.is_some_and(|v| !(v.is_finite() && (lo..=hi).contains(&v))) {
                            err("E_GRADE", format!("clip '{}' grade.{name} outside {lo}..={hi}", c.id), "use a value in range");
                        }
                    }
                }
                if c.retime.as_deref().is_some_and(|r| !matches!(r, "nearest" | "blend")) {
                    err("E_RETIME", format!("clip '{}' retime must be nearest or blend", c.id), "use nearest or blend");
                }
                let mut prev: Option<u32> = None;
                for k in &c.transform_keys {
                    let bad = if prev.is_some_and(|p| k.frame <= p) {
                        Some("frames must increase".to_string())
                    } else if k.frame > c.frames {
                        Some(format!("frame {} is past the clip's {} frames", k.frame, c.frames))
                    } else if k.scale.is_some_and(|v| !(v.is_finite() && v > 0.0 && v <= 20.0)) {
                        Some("scale must be in (0, 20]".into())
                    } else if [k.x, k.y, k.rotation].iter().flatten().any(|v| !v.is_finite()) {
                        Some("x, y and rotation must be numbers".into())
                    } else if k.ease.as_deref().is_some_and(|e| !matches!(e, "in-out" | "linear" | "hold")) {
                        Some("ease is in-out, linear or hold".into())
                    } else {
                        None
                    };
                    if let Some(why) = bad {
                        err("E_TRANSFORM_KEYS", format!("clip '{}' transform_keys at frame {}: {why}", c.id, k.frame), "fix the keyframe");
                    }
                    prev = Some(k.frame);
                }
                if c.opacity.is_some_and(|o| !(0.0..=1.0).contains(&o)) {
                    err("E_OPACITY", format!("clip '{}' opacity outside 0..1", c.id), "use 0..1");
                }
                if c.fade_in + c.fade_out > c.frames {
                    err(
                        "E_FADE",
                        format!("clip '{}' fades ({} + {}) exceed its {} frames", c.id, c.fade_in, c.fade_out, c.frames),
                        "shorten the fades",
                    );
                }
                if let Some(tr) = &c.transition {
                    if !matches!(tr.kind.as_str(), "crossfade" | "wipe-left") {
                        err("E_TRANSITION_KIND", format!("clip '{}' transition '{}'", c.id, tr.kind), "use crossfade or wipe-left");
                    }
                    if tr.frames == 0 || tr.frames > c.frames {
                        err("E_TRANSITION_FRAMES", format!("clip '{}' transition of {} frames", c.id, tr.frames), "1..=clip frames");
                    }
                }
            }
        }
        for c in &self.captions {
            for (what, v) in [("color", &c.style.color), ("outline_color", &c.style.outline_color)] {
                if let Some(v) = v
                    && !crate::captions::valid_color(v)
                {
                    err("E_CAPTION_STYLE", format!("captions '{}' {what} '{v}' is not #RRGGBB", c.id), "use a hex colour like #FFFFFF");
                }
            }
            let words = crate::captions::is_words(c);
            if !(crate::captions::is_ass(&c.src)
                || c.src.ends_with(".srt")
                || c.src.ends_with(".vtt")
                || (words && c.src.ends_with(".json")))
            {
                err(
                    "E_CAPTION_FORMAT",
                    format!("captions '{}' file {} is not .srt, .vtt, .ass or .ssa (.json word timings need a word preset)", c.id, c.src),
                    "convert the captions",
                );
            }
            for e in crate::captions::check_preset(c) {
                err(e.0, e.1, e.2);
            }
            if !declared.contains(c.src.as_str()) {
                err("E_UNDECLARED_ASSET", format!("captions '{}' use undeclared file {}", c.id, c.src), "add it to \"assets\"");
            }
            for f in &c.fonts {
                if !declared.contains(f.as_str()) {
                    err("E_UNDECLARED_ASSET", format!("captions '{}' use undeclared font {f}", c.id), "add it to \"assets\"");
                }
            }
        }
        declared
    }
}
