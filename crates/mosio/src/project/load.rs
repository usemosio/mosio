//! Loading and parsing a project, resolving its videos, and the frame arithmetic.

use super::*;

/// An unknown field is most often one a newer mosio added: say which mosio this is, and how a project can ask for a
/// newer one so the next older CLI fails with E_MOSIO_TOO_OLD instead.
fn newer_field_hint(e: serde_json::Error) -> anyhow::Error {
    if e.to_string().contains("unknown field") {
        anyhow::anyhow!(
            "{e} (this is mosio {}; a field from a newer mosio needs that version: upgrade mosio; a project can say so with \"requires\": [\"mosio>=VERSION\"])",
            crate::cli::version_long()
        )
    } else {
        e.into()
    }
}

impl Project {
    /// A manifest parse error with its code: a typed inner error (E_FORMAT_VERSION) keeps it, a plain one is E_MANIFEST.
    fn manifest_error(e: anyhow::Error, what: &str) -> anyhow::Error {
        if crate::render::error_code(&e).is_some() {
            e.context(format!("parsing {what}"))
        } else {
            e.context(format!("E_MANIFEST: parsing {what}"))
        }
    }

    pub fn load(dir: &Path) -> Result<Project> {
        let p = dir.join("mosio.json");
        let text = std::fs::read_to_string(&p).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                anyhow::anyhow!("E_NOT_A_PROJECT: {} has no mosio.json (mosio init creates a project)", dir.display())
            } else {
                anyhow::Error::new(e).context(format!("E_MANIFEST: reading {}", p.display()))
            }
        })?;
        let mut project = Project::parse(&text).map_err(|e| Project::manifest_error(e, &p.display().to_string()))?;
        project.timing = crate::timing::load(dir)?;
        Ok(project)
    }

    /// Parse a manifest. Format 0 is strict (an unknown key is an error). Format 1 sets unknown top-level keys
    /// aside (`unknown_fields`) so a file from a newer minor version opens; nested objects stay strict.
    pub fn parse(text: &str) -> Result<Project> {
        let v: serde_json::Value = serde_json::from_str(text)?;
        require_mosio(&v, env!("CARGO_PKG_VERSION"))?;
        if let Some(n) = v.get("mosio").and_then(|m| m.as_u64())
            && !FORMAT_VERSIONS.contains(&(n as u32))
        {
            anyhow::bail!("E_FORMAT_VERSION: mosio.json is format {n}; this engine reads formats 0 and 1 (upgrade mosio)");
        }
        if v.get("mosio").and_then(|m| m.as_u64()) != Some(1) {
            return serde_json::from_str(text).map_err(newer_field_hint);
        }
        let serde_json::Value::Object(mut o) = v else { anyhow::bail!("mosio.json must be an object") };
        let unknown: Vec<String> = o.keys().filter(|k| !TOP_LEVEL_FIELDS.contains(&k.as_str())).cloned().collect();
        let mut unknown_fields = BTreeMap::new();
        for k in unknown {
            if let Some(val) = o.remove(&k) {
                unknown_fields.insert(k, val);
            }
        }
        let mut p: Project = serde_json::from_value(serde_json::Value::Object(o)).map_err(newer_field_hint)?;
        p.unknown_fields = unknown_fields;
        Ok(p)
    }

    /// The manifest as written to `mosio.json` (pretty JSON + newline), keeping the top-level keys this engine did
    /// not know.
    pub fn to_manifest(&self) -> Result<String> {
        let mut v = serde_json::to_value(self)?;
        if let Some(o) = v.as_object_mut() {
            for (k, val) in &self.unknown_fields {
                o.insert(k.clone(), val.clone());
            }
        }
        Ok(serde_json::to_string_pretty(&v)? + "\n")
    }

    /// Fields that need format 1; a format-0 manifest that uses one fails with E_FORMAT_FIELD.
    pub(super) fn v1_fields(&self) -> Vec<&'static str> {
        let mut f = Vec::new();
        if !self.fps.is_integer() {
            f.push("a fractional fps");
        }
        if self.time.is_some() {
            f.push("time");
        }
        if self.assets.has_objects() {
            f.push("asset objects");
        }
        if self.replay.is_some() || self.scenes.iter().any(|s| s.replay.is_some()) {
            f.push("replay");
        }
        if self.params.is_some() {
            f.push("params");
        }
        if self.scenes.iter().any(|s| s.reads.is_some()) {
            f.push("scene reads");
        }
        if self.transitions.iter().any(|t| t.kind.contains('.') || !t.params.is_empty() || t.easing.is_some()) {
            f.push("transition params, easing or namespaced kinds");
        }
        if self.output.values().any(|o| o.get("color").is_some()) {
            f.push("output color");
        }
        if self.output.values().any(|o| o.get("audio").is_some()) {
            f.push("output audio");
        }
        if !self.extensions.is_empty() {
            f.push("extensions");
        }
        if self.requires.iter().any(|r| r.contains(">=")) {
            f.push("requires version constraints");
        }
        if self.videos.is_some() {
            f.push("videos");
        }
        f
    }

    /// Load and validate the manifest (structure only, not file existence). Every command that renders uses this,
    /// so an invalid project (0 fps, a transition longer than its scene, …) is a typed error, never arithmetic on
    /// bad numbers.
    pub fn load_checked(dir: &Path) -> Result<Project> {
        Project::checked(Project::load(dir)?, dir)
    }

    /// Parse and validate a manifest given as text (e.g. the `mosio.json` blob of a committed revision).
    pub fn parse_checked(text: &str, dir: &Path) -> Result<Project> {
        Project::checked(Project::parse(text).map_err(|e| Project::manifest_error(e, "mosio.json"))?, dir)
    }

    /// The checked project of a command that is not video-aware. A project with more than one video is refused
    /// (`E_VIDEO_UNSUPPORTED`) instead of silently using the primary one; video-aware commands use
    /// [`Project::parse_video_checked`].
    pub(super) fn checked(p: Project, dir: &Path) -> Result<Project> {
        if p.video_count() > 1 {
            anyhow::bail!(
                "E_VIDEO_UNSUPPORTED: this command does not support projects with more than one video yet \
                 (fix: use `mosio videos`, `render`, `plan`, `frames` or `cache explain` with --video ID)"
            );
        }
        let p = Project::checked_video(p, dir)?;
        // a one-video project with a `videos` block works on its resolved primary video
        match p.videos {
            Some(_) => p.resolve_video(&p.primary_video_id()),
            None => Ok(p),
        }
    }

    pub(super) fn checked_video(p: Project, dir: &Path) -> Result<Project> {
        let r = p.check(dir, false);
        if let Some(e) = r.errors.first() {
            anyhow::bail!("{}: {} (fix: {})", e.code, e.message, e.fix);
        }
        Ok(p)
    }

    /// Load without validating, for an edit that rewrites the program of "the" video: refused on a project with more
    /// than one video (`E_VIDEO_UNSUPPORTED`).
    pub fn load_single(dir: &Path) -> Result<Project> {
        let p = Project::load(dir)?;
        anyhow::ensure!(
            p.video_count() <= 1,
            "E_VIDEO_UNSUPPORTED: this edit does not support projects with more than one video yet (fix: use `mosio videos` and --video where available)"
        );
        Ok(p)
    }

    /// Load and validate a manifest for a video-aware command: the project as written (`videos` block included).
    pub fn load_video_checked(dir: &Path) -> Result<Project> {
        Project::checked_video(Project::load(dir)?, dir)
    }

    /// Like [`Project::parse_checked`] for a video-aware command.
    pub fn parse_video_checked(text: &str, dir: &Path) -> Result<Project> {
        Project::checked_video(Project::parse(text).map_err(|e| Project::manifest_error(e, "mosio.json"))?, dir)
    }

    /// The id of the video the top-level fields describe.
    pub fn primary_video_id(&self) -> String {
        self.videos.as_ref().and_then(|b| b.primary.as_ref()).and_then(|m| m.id.clone()).unwrap_or_else(|| MAIN_VIDEO.to_string())
    }

    /// The normalised list of videos: the primary one first. A project without a `videos` block has one, `main`.
    pub fn video_list(&self) -> Vec<VideoRef> {
        let name = self.videos.as_ref().and_then(|b| b.primary.as_ref()).and_then(|m| m.name.clone());
        let mut v = vec![VideoRef { id: self.primary_video_id(), name, primary: true }];
        if let Some(b) = &self.videos {
            v.extend(b.more.iter().map(|m| VideoRef { id: m.id.clone(), name: m.name.clone(), primary: false }));
        }
        v
    }

    pub fn video_count(&self) -> usize {
        1 + self.videos.as_ref().map_or(0, |b| b.more.len())
    }

    /// The video `id` as a plain single-video project (no `videos` block): its program, size, rate, transitions, audio
    /// and param values. Everything downstream (plan, cache keys, render) works on this, so a video's output and keys
    /// are exactly those of the equivalent standalone project.
    pub fn resolve_video(&self, id: &str) -> Result<Project> {
        let ids: Vec<String> = self.video_list().into_iter().map(|v| v.id).collect();
        let unknown = || anyhow::anyhow!("E_VIDEO_UNKNOWN: no video '{id}' (fix: use one of: {})", ids.join(", "));
        if !ids.iter().any(|i| i == id) {
            return Err(unknown());
        }
        let mut p = self.clone();
        let Some(block) = p.videos.take() else { return Ok(p) };
        let strip = |s: &mut Scene| s.primary = None;
        if id == self.primary_video_id() {
            p.scenes.retain(|s| s.primary != Some(false));
            p.scenes.iter_mut().for_each(strip);
            return Ok(p);
        }
        let v = block.more.iter().find(|v| v.id == id).ok_or_else(unknown)?;
        let mut scenes = Vec::new();
        for vs in &v.scenes {
            let mut s = self.scenes.iter().find(|s| s.id == vs.scene).cloned().ok_or_else(|| {
                anyhow::anyhow!(
                    "E_VIDEO_SCENE_UNKNOWN: video '{id}' plays scene '{}', which is not in the project (fix: use a scene id of \"scenes\")",
                    vs.scene
                )
            })?;
            strip(&mut s);
            if let Some(f) = vs.frames {
                s.frames = f;
            }
            scenes.push(s);
        }
        p.scenes = scenes;
        p.transitions = v.transitions.clone();
        p.audio = v.audio.clone();
        p.width = v.width.unwrap_or(p.width);
        p.height = v.height.unwrap_or(p.height);
        p.fps = v.fps.unwrap_or(p.fps);
        if let Some(b) = &v.background {
            p.background = b.clone();
        }
        if let Some(o) = &v.output {
            p.output = o.clone();
        }
        if let Some(vp) = v.params.as_ref().filter(|vp| !vp.values.is_empty()) {
            let ps = p.params.as_mut().ok_or_else(|| {
                anyhow::anyhow!(
                    "E_VIDEO_PARAMS: video '{id}' sets param values but the project declares no params (fix: add params.schema)"
                )
            })?;
            ps.values.extend(vp.values.clone());
        }
        Ok(p)
    }

    /// `check` of a project with a `videos` block: the block itself, then every video as the project it resolves to.
    pub(super) fn check_videos(&self, dir: &Path, check_files: bool) -> CheckReport {
        let block = self.videos.as_ref().expect("called with a videos block");
        let mut errors: Vec<Issue> = Vec::new();
        let mut warnings: Vec<Issue> = Vec::new();
        let mut err = |code, message: String, fix: &str| errors.push(Issue { code, message, fix: fix.into() });
        if self.mosio != 1 {
            err("E_FORMAT_FIELD", "videos needs format version 1, but the manifest says \"mosio\": 0".into(), "run `mosio migrate P`");
        }
        if !self.requires.iter().any(|r| r.split_once(">=").is_some_and(|(n, _)| n.trim() == "videos")) {
            err(
                "E_VIDEO_REQUIRES",
                "the manifest has a videos block but requires does not list \"videos>=1\"".into(),
                "add \"videos>=1\" to requires so an older engine refuses the project instead of rendering only the primary video",
            );
        }
        if !self.tracks.is_empty() || !self.captions.is_empty() {
            err(
                "E_VIDEO_UNSUPPORTED",
                "projects with several videos cannot use native media tracks or captions yet".into(),
                "remove tracks and captions, or keep one video",
            );
        }
        let list = self.video_list();
        let mut seen = HashSet::new();
        for v in &list {
            if !valid_video_id(&v.id) {
                err("E_VIDEO_ID", format!("video id '{}' must match [a-z0-9][a-z0-9-]{{0,31}}", v.id), "rename the video");
            }
            if !seen.insert(v.id.as_str()) {
                err("E_VIDEO_EXISTS", format!("video id '{}' is used twice", v.id), "give every video a unique id");
            }
        }
        if let Some(d) = &block.default
            && !list.iter().any(|v| &v.id == d)
        {
            err("E_VIDEO_UNKNOWN", format!("videos.default '{d}' is not a video of the project"), "name an existing video id");
        }
        for v in &block.more {
            if v.scenes.is_empty() {
                err("E_VIDEO_SCENES", format!("video '{}' has no scenes", v.id), "list at least one pool scene");
            }
        }
        // the pool is one id space: a pool scene that shares an id with another scene would be played or checked ambiguously
        let mut pool_ids = HashSet::new();
        for s in &self.scenes {
            if !pool_ids.insert(s.id.as_str()) {
                err("E_DUPLICATE_SCENE", format!("scene id '{}' is used twice in the scene pool", s.id), "give every scene a unique id");
            }
        }
        for v in &block.more {
            for k in v.extensions.keys() {
                if k.split('.').count() < 2 || k.split('.').any(str::is_empty) {
                    err("E_EXTENSION_NAME", format!("video '{}': extension key '{k}' is not namespaced", v.id), "name it \"vendor.name\"");
                }
            }
        }
        let mut base: Option<CheckReport> = None;
        let mut reported: HashSet<(&'static str, String)> = HashSet::new();
        let (mut errors2, mut warnings2) = (Vec::new(), Vec::new());
        for v in &list {
            match self.resolve_video(&v.id) {
                Err(e) => {
                    let m = format!("{e:#}");
                    let (code, rest) = m.split_once(": ").unwrap_or(("E_VIDEO", m.as_str()));
                    let code: &'static str = match code {
                        "E_VIDEO_SCENE_UNKNOWN" => "E_VIDEO_SCENE_UNKNOWN",
                        "E_VIDEO_PARAMS" => "E_VIDEO_PARAMS",
                        _ => "E_VIDEO_UNKNOWN",
                    };
                    errors2.push(Issue { code, message: rest.to_string(), fix: "fix the video entry".into() });
                }
                Ok(d) => {
                    let mut r = d.check(dir, check_files);
                    let max = crate::videos::MAX_SIDE;
                    // an over-long side is reported once, as E_VIDEO_SIZE; E_SIZE_LIMIT stays for the pixel-area bound
                    r.errors.retain(|i| i.code != "E_SIZE_LIMIT" || (d.width <= max && d.height <= max));
                    if d.width > max || d.height > max {
                        r.errors.push(Issue {
                            code: "E_VIDEO_SIZE",
                            message: format!("size {}x{} is over {max} per side", d.width, d.height),
                            fix: "use at most 16384 per side".into(),
                        });
                    }
                    for (src, dst) in [(r.errors, &mut errors2), (r.warnings, &mut warnings2)] {
                        for mut i in src {
                            if reported.insert((i.code, i.message.clone())) && !v.primary {
                                i.message = format!("video '{}': {}", v.id, i.message);
                            } else if !v.primary {
                                continue;
                            }
                            dst.push(i);
                        }
                    }
                    if v.primary {
                        base = Some(r_summary(&d, dir));
                    }
                }
            }
        }
        // pool scenes no video plays are still scenes of the project: validate them on their own
        let played: HashSet<&str> = block
            .more
            .iter()
            .flat_map(|v| v.scenes.iter().map(|s| s.scene.as_str()))
            .chain(self.scenes.iter().filter(|s| s.primary != Some(false)).map(|s| s.id.as_str()))
            .collect();
        let mut pool = self.clone();
        pool.videos = None;
        pool.scenes.retain(|s| !played.contains(s.id.as_str()));
        if !pool.scenes.is_empty() {
            pool.scenes.iter_mut().for_each(|s| s.primary = None);
            (pool.transitions, pool.audio) = (Vec::new(), Vec::new());
            let r = pool.check(dir, check_files);
            for i in r.errors {
                if reported.insert((i.code, i.message.clone())) {
                    errors2.push(Issue { message: format!("unused pool scene: {}", i.message), ..i });
                }
            }
        }
        errors.extend(errors2);
        warnings.extend(warnings2);
        let mut rep = base.unwrap_or_else(|| r_summary(self, dir));
        rep.errors = errors;
        rep.warnings = warnings;
        rep
    }

    /// Total output frames: scenes overlap by each transition's length. With media tracks the timeline is as
    /// long as the later of the scene program and the last clip.
    /// Every param's value for this variant: its default, overridden by `params.values`.
    pub fn param_values(&self) -> BTreeMap<String, serde_json::Value> {
        let Some(ps) = &self.params else { return BTreeMap::new() };
        ps.schema.iter().map(|(k, spec)| (k.clone(), ps.values.get(k).cloned().unwrap_or_else(|| spec.default.clone()))).collect()
    }

    /// The params scene `s` sees: all of them, or only those in `reads.params`.
    pub fn scene_params(&self, s: &Scene) -> BTreeMap<String, serde_json::Value> {
        let all = self.param_values();
        match s.reads.as_ref().and_then(|r| r.params.as_ref()) {
            Some(names) => all.into_iter().filter(|(k, _)| names.contains(k)).collect(),
            None => all,
        }
    }

    /// Project files named by the font, image and asset params scene `s` sees.
    pub fn scene_param_files(&self, s: &Scene) -> Vec<String> {
        let Some(ps) = &self.params else { return Vec::new() };
        self.scene_params(s)
            .into_iter()
            .filter(|(k, _)| ps.schema.get(k).is_some_and(|spec| matches!(spec.kind.as_str(), "font" | "image" | "asset")))
            .filter_map(|(_, v)| v.as_str().map(String::from))
            .collect()
    }

    /// The frame rate as an integer, for the engine (fractional rates are refused by `check` with
    /// E_FPS_UNSUPPORTED; this rounds if one gets through unchecked).
    pub fn fps_int(&self) -> u32 {
        debug_assert!(self.fps.is_integer(), "fractional fps {} reached the engine (check refuses it with E_FPS_UNSUPPORTED)", self.fps);
        self.fps.as_f64().round() as u32
    }

    pub fn total_frames(&self) -> u64 {
        self.scene_program_frames().max(self.tracks_end())
    }

    pub fn scene_program_frames(&self) -> u64 {
        let scenes: u64 = self.scenes.iter().map(|s| s.frames as u64).sum();
        let overlap: u64 = self.transitions.iter().map(|t| t.frames as u64).sum();
        scenes.saturating_sub(overlap)
    }

    pub fn tracks_end(&self) -> u64 {
        self.tracks.iter().flat_map(|t| &t.clips).map(|c| c.start as u64 + c.frames as u64).max().unwrap_or(0)
    }

    /// Projects with media tracks or native captions use the hybrid (native compositing) export.
    pub fn is_hybrid(&self) -> bool {
        !self.tracks.is_empty() || !self.captions.is_empty()
    }
}
