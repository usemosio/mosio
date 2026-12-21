//! The second half of `Project::check`: paths, renderer, requirements, renders, outputs, assets and params.

use super::*;

/// The first part of `rel` below `dir` that is a symlink (the file itself or a folder on the way), if any. A project can
/// come from anyone: a linked `assets/` or `assets/a.mp4` would make a render read a file outside it.
pub(crate) fn linked_part(dir: &Path, rel: &str) -> Option<String> {
    let mut at = dir.to_path_buf();
    let mut shown = PathBuf::new();
    for c in Path::new(rel).components() {
        let std::path::Component::Normal(name) = c else { continue };
        at.push(name);
        shown.push(name);
        match std::fs::symlink_metadata(&at) {
            Ok(m) if m.file_type().is_symlink() => return Some(shown.to_string_lossy().replace('\\', "/")),
            Ok(_) => {}
            Err(_) => return None,
        }
    }
    None
}

impl Project {
    pub(super) fn check_paths_and_outputs(
        &self,
        dir: &Path,
        check_files: bool,
        declared: &HashSet<&str>,
        errors: &mut Vec<Issue>,
        warnings: &mut Vec<Issue>,
    ) {
        let mut err = |code, message: String, fix: &str| errors.push(Issue { code, message, fix: fix.into() });
        // paths are checked on every load (also before rendering), not only when files must exist
        let files: Vec<&str> = self.scenes.iter().map(|s| s.src.as_str()).chain(declared.iter().copied()).collect();
        for f in &files {
            // `Path` also reads `\` and drive letters on Windows, where `C:\x` or `..\x` would leave the project
            let escapes = Path::new(f).components().any(|c| !matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir));
            if f.starts_with('/') || f.split('/').any(|c| c == "..") || f.contains('\0') || escapes {
                err("E_PATH", format!("path '{f}' must be project-relative without '..'"), "use a relative path inside the project");
            } else if let Some(link) = linked_part(dir, f) {
                // always, not only with check_files: a render reads these files (FFmpeg follows links), and the asset
                // origin never serves symlinks and the revision token never tracks them
                err(
                    "E_SYMLINK",
                    format!("{f} is a symlink or lies in a linked folder ({link}); symlinks are never read, served or tracked"),
                    "copy the file into the project (or import it) instead of linking it",
                );
            } else if check_files && !dir.join(f).is_file() {
                err("E_ASSET_MISSING", format!("file not found: {f}"), "create the file or run scripts/gen-assets.sh");
            }
        }
        if let Some(r) = &self.renderer {
            if !["off", "swiftshader", "gpu"].contains(&r.webgpu.as_str()) {
                err("E_RENDERER_PROFILE", format!("renderer.webgpu '{}'", r.webgpu), "use off, swiftshader or gpu");
            }
            if !is_auto(&r.adapter) && !crate::gpu_pick::valid_setting(&r.adapter) {
                err(
                    "E_RENDERER_PROFILE",
                    format!("renderer.adapter '{}'", r.adapter),
                    "use auto, integrated, an adapter index from mosio caps, or nvidia/amd/intel/qualcomm",
                );
            }
            if !is_auto(&r.canary) && !["exact", "tolerance"].contains(&r.canary.as_str()) {
                err("E_RENDERER_PROFILE", format!("renderer.canary '{}'", r.canary), "use auto, exact or tolerance");
            }
            if !is_auto(&r.raster) && !["gpu", "cpu"].contains(&r.raster.as_str()) {
                err("E_RENDERER_PROFILE", format!("renderer.raster '{}'", r.raster), "use auto, gpu or cpu");
            }
            if !["swiftshader", "gpu"].contains(&r.webgl.as_str()) {
                err("E_RENDERER_PROFILE", format!("renderer.webgl '{}'", r.webgl), "use swiftshader or gpu");
            }
        }
        for c in &self.requires {
            if let Some((name, n)) = c.split_once(">=") {
                if name.trim() == "mosio" {
                    // satisfied when the manifest was read (else E_MOSIO_TOO_OLD); only the form is checked here
                    if release_version(n).is_none() {
                        err("E_REQUIRES_UNKNOWN", format!("'{c}' needs a release version"), "write it as mosio>=1.0.1");
                    }
                    continue;
                }
                let have = match name.trim() {
                    "engine" => ENGINE_MAJOR,
                    "key_schema" => KEY_SCHEMA_VERSION,
                    "videos" => VIDEOS_VERSION,
                    other => {
                        err(
                            "E_REQUIRES_UNKNOWN",
                            format!("unknown requirement '{other}' in '{c}'"),
                            "use mosio>=X.Y.Z, engine>=N, key_schema>=N or videos>=N",
                        );
                        continue;
                    }
                };
                match n.trim().parse::<u32>() {
                    Ok(want) if want <= have => {}
                    Ok(want) => err(
                        "E_REQUIRES_UNSATISFIED",
                        format!("the project needs {} >= {want}; this engine provides {have}", name.trim()),
                        "upgrade mosio",
                    ),
                    Err(_) => err("E_REQUIRES_UNKNOWN", format!("'{c}' needs an integer version"), "write it as name>=N"),
                }
                continue;
            }
            if !CAPABILITIES.contains(&c.as_str()) {
                err(
                    "E_CAPABILITY_UNKNOWN",
                    format!("unknown capability '{c}'"),
                    "use webgl, webgl2, webgpu, blender, blender-eevee, blender-cycles or gpu",
                );
            }
        }
        let mut rids = HashSet::new();
        for r in &self.renders {
            if !rids.insert(r.id.as_str()) || r.id.is_empty() || !r.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                err(
                    "E_RENDER_ID",
                    format!("render id '{}' is empty, duplicated or not [A-Za-z0-9_-]+", r.id),
                    "give every render a unique id",
                );
            }
            if r.kind != "blender" {
                err("E_RENDER_KIND", format!("render '{}' has kind '{}'", r.id, r.kind), "use \"blender\"");
            }
            if !r.scene.ends_with(".blend") && !r.scene.ends_with(".py") && !crate::bscene::is_spec_scene(&r.scene) {
                err(
                    "E_RENDER_SCENE",
                    format!("render '{}' scene '{}' is neither .blend, .py nor .blender.json", r.id, r.scene),
                    "point \"scene\" at a .blender.json scene spec (docs/3d/BLENDER-SCENES.md), a .blend file or a scene script",
                );
            }
            if !declared.contains(r.scene.as_str()) {
                err("E_UNDECLARED_ASSET", format!("render '{}' uses undeclared file {}", r.id, r.scene), "add it to \"assets\"");
            }
            if r.frames == 0 {
                err("E_RENDER_FRAMES", format!("render '{}' has 0 frames", r.id), "set frames > 0");
            }
            if !["eevee", "cycles"].contains(&r.engine.as_str()) {
                err("E_RENDER_ENGINE", format!("render '{}' engine '{}'", r.id, r.engine), "use eevee or cycles");
            }
            if r.engine == "eevee" && r.device == "gpu" {
                // EEVEE renders on the host GL/Vulkan context; the sandbox exposes no GPU device, so it would silently
                // run on llvmpipe while the key claims a GPU
                err(
                    "E_RENDER_DEVICE",
                    format!("render '{}': device \"gpu\" is only supported with engine \"cycles\"", r.id),
                    "use device cpu for eevee, or engine cycles",
                );
            }
            if !["cpu", "gpu"].contains(&r.device.as_str()) {
                err("E_RENDER_DEVICE", format!("render '{}' device '{}'", r.id, r.device), "use cpu or gpu");
            }
            if !["png8", "png16", "exr"].contains(&r.output.as_str()) {
                err("E_RENDER_OUTPUT", format!("render '{}' output '{}'", r.id, r.output), "use png8, png16 or exr");
            }
            if !["standard", "agx", "filmic"].contains(&r.view.as_str()) {
                err("E_RENDER_VIEW", format!("render '{}' view '{}'", r.id, r.view), "use standard, agx or filmic");
            }
            if !["trusted", "sandboxed"].contains(&r.trust.as_str()) {
                err("E_RENDER_TRUST", format!("render '{}' trust '{}'", r.id, r.trust), "use trusted or sandboxed");
            }
            if r.width.is_some_and(|w| w == 0 || w % 2 == 1) || r.height.is_some_and(|h| h == 0 || h % 2 == 1) {
                err("E_SIZE", format!("render '{}' size must be non-zero and even", r.id), "use even dimensions");
            } else if r.width.is_some_and(|w| w > MAX_SIDE)
                || r.height.is_some_and(|h| h > MAX_SIDE)
                || u64::from(r.width.unwrap_or(1)) * u64::from(r.height.unwrap_or(1)) > MAX_PIXELS
            {
                err("E_SIZE_LIMIT", format!("render '{}' size is over the limit ({MAX_SIDE} per side)", r.id), "use a smaller size");
            }
        }
        for (what, r) in std::iter::once(("project".to_string(), &self.replay))
            .chain(self.scenes.iter().map(|s| (format!("scene '{}'", s.id), &s.replay)))
        {
            if let Some(r) = r
                && r != "canonical"
            {
                err(
                    "E_REPLAY_UNSUPPORTED",
                    format!("{what}: replay '{r}' is not supported by this engine (it never downgrades silently)"),
                    "use \"canonical\" or leave replay out",
                );
            }
        }
        for s in &self.scenes {
            if let Some(m) = &s.seek
                && m != "direct"
                && m != "replay"
            {
                err(
                    "E_SEEK_MODE",
                    format!("scene '{}': seek '{m}' is not a seek mode", s.id),
                    "use \"direct\" (stills and frames seek straight to the frame) or \"replay\" (the default), or leave seek out",
                );
            }
        }
        for (name, o) in &self.output {
            if let Some(why) = crate::encode::preset_field_error(o) {
                err("E_OUTPUT_FORMAT", format!("output '{name}': {why}"), "pick a value from the list (docs/PROJECT-FORMAT.md, output)");
            }
        }
        for (name, o) in &self.output {
            let Some(c) = o.get("color") else { continue };
            let ok = c.as_object().is_some_and(|m| {
                m.keys().all(|k| OUTPUT_COLOR.iter().any(|(w, _)| w == k))
                    && OUTPUT_COLOR.iter().all(|(k, v)| {
                        m.get(*k).is_none_or(|x| x.as_str() == Some(*v) || x.as_u64().is_some_and(|n| v.parse::<u64>() == Ok(n)))
                    })
            });
            if !ok {
                err(
                    "E_COLOR_UNSUPPORTED",
                    format!("output '{name}': color {c} is not supported"),
                    "use primaries bt709, transfer bt709, range tv, bit_depth 8 (the defaults), or leave color out",
                );
            }
        }
        for (name, o) in &self.output {
            let Some(a) = o.get("audio") else { continue };
            let mut bad = |what: String| {
                err("E_AUDIO_UNSUPPORTED", format!("output '{name}': audio {what}"), "see docs/PROJECT-FORMAT.md, output audio");
            };
            let Some(m) = a.as_object() else {
                bad("must be an object".into());
                continue;
            };
            let container = match o["codec"].as_str().unwrap_or("h264") {
                "prores_ks" => ("mov", "pcm_s16le"),
                "libvpx-vp9" => ("webm", "opus"),
                _ => ("mp4", "aac"),
            };
            for k in m.keys() {
                if !OUTPUT_AUDIO_KEYS.contains(&k.as_str()) {
                    bad(format!("has an unknown key '{k}'"));
                }
            }
            if let Some(c) = m.get("codec").and_then(|c| c.as_str())
                && c != container.1
            {
                bad(format!("codec '{c}': a {} output carries {}", container.0, container.1));
            }
            if m.get("bitrate_kbps").is_some_and(|b| !b.as_u64().is_some_and(|b| (32..=512).contains(&b))) {
                bad("bitrate_kbps must be 32..512".into());
            } else if m.contains_key("bitrate_kbps") && container.1 == "pcm_s16le" {
                bad("bitrate_kbps: a mov output carries uncompressed PCM, which has no bitrate".into());
            }
            if m.get("sample_rate").is_some_and(|r| r.as_u64() != Some(48000)) {
                bad("sample_rate: only 48000 is supported".into());
            }
            if m.get("channels").is_some_and(|c| c.as_u64() != Some(2)) {
                bad("channels: only 2 (stereo) is supported".into());
            }
            if let Some(l) = m.get("loudness") {
                let Some(l) = l.as_object() else {
                    bad("loudness must be an object".into());
                    continue;
                };
                for k in l.keys() {
                    if !LOUDNESS_KEYS.contains(&k.as_str()) {
                        bad(format!("loudness has an unknown key '{k}'"));
                    }
                }
                let num_in = |k: &str, lo: f64, hi: f64| l.get(k).is_none_or(|v| v.as_f64().is_some_and(|x| (lo..=hi).contains(&x)));
                if l.get("standard").is_some_and(|s| s != "ebu-r128") {
                    bad("loudness.standard: only ebu-r128".into());
                }
                if l.get("mode").is_some_and(|s| s != "measure" && s != "normalize") {
                    bad("loudness.mode must be measure or normalize".into());
                }
                if !num_in("target_lufs", -70.0, -5.0) || !num_in("true_peak_dbtp", -9.0, 0.0) || !num_in("lra_max", 1.0, 20.0) {
                    bad("loudness targets out of range (target_lufs -70..-5, true_peak_dbtp -9..0, lra_max 1..20)".into());
                }
            }
        }
        for p in self.assets.iter() {
            let Some(m) = self.assets.meta(p) else { continue };
            for (label, path, sha) in std::iter::once(("asset", p.as_str(), m.sha256.as_deref()))
                .chain(m.proxy.iter().map(|x| ("proxy", x.path.as_str(), x.sha256.as_deref())))
            {
                if !crate::safefs::plain_relative(Path::new(path)) {
                    err("E_PATH", format!("{label} path '{path}' must be project-relative"), "use a path below the project");
                    continue;
                }
                if let Some(want) = sha {
                    if want.len() != 64 || !want.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) {
                        err(
                            "E_ASSET_HASH",
                            format!("{label} '{path}': sha256 must be 64 lowercase hex digits"),
                            "write the hash in lowercase hex",
                        );
                    } else if check_files && let Ok(bytes) = std::fs::read(dir.join(path)) {
                        use sha2::Digest;
                        let have = format!("{:x}", sha2::Sha256::digest(&bytes));
                        if have != want {
                            err(
                                "E_ASSET_HASH",
                                format!("{label} '{path}' does not match its sha256 (it is {have})"),
                                "update the sha256, or restore the file it names",
                            );
                        }
                    }
                }
            }
        }
        let declared: HashSet<&str> = self.assets.iter().chain(self.shared.iter()).map(String::as_str).collect();
        if let Some(ps) = &self.params {
            for (k, spec) in &ps.schema {
                if k.is_empty() || !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                    err("E_PARAM_SCHEMA", format!("param name '{k}'"), "use letters, digits, - and _");
                }
                if !PARAM_TYPES.contains(&spec.kind.as_str()) {
                    err(
                        "E_PARAM_SCHEMA",
                        format!("param '{k}': unknown type '{}'", spec.kind),
                        "use string, number, color, boolean, enum, font, image or asset",
                    );
                    continue;
                }
                if spec.kind == "enum" && spec.options.is_empty() {
                    err("E_PARAM_SCHEMA", format!("param '{k}': an enum needs options"), "list the allowed values in \"options\"");
                }
                if let Some(why) = spec.invalid(&spec.default, &declared) {
                    err("E_PARAM_SCHEMA", format!("param '{k}': default {}: {why}", spec.default), "fix the default");
                }
            }
            for (k, v) in &ps.values {
                match ps.schema.get(k) {
                    None => err(
                        "E_PARAM_UNKNOWN",
                        format!("params.values sets '{k}', which params.schema does not declare"),
                        "declare it in params.schema",
                    ),
                    Some(spec) => {
                        if let Some(why) = spec.invalid(v, &declared) {
                            err("E_PARAM_VALUE", format!("param '{k}' = {v}: {why}"), "use a value of the declared type");
                        }
                    }
                }
            }
        }
        for s in &self.scenes {
            let Some(r) = &s.reads else { continue };
            for k in r.params.iter().flatten() {
                if !self.params.as_ref().is_some_and(|ps| ps.schema.contains_key(k)) {
                    err(
                        "E_PARAM_UNKNOWN",
                        format!("scene '{}' reads param '{k}', which params.schema does not declare", s.id),
                        "declare it in params.schema",
                    );
                }
            }
            for f in r.files.iter().flatten() {
                if !declared.contains(f.as_str()) {
                    err(
                        "E_UNDECLARED_READ",
                        format!("scene '{}' reads {f}, which is not declared in mosio.json", s.id),
                        "add it to \"assets\" (or \"shared\")",
                    );
                }
            }
        }
        for k in self.unknown_fields.keys() {
            warnings.push(Issue {
                code: "W_UNKNOWN_FIELD",
                message: format!("unknown top-level field '{k}' is ignored (written by a newer mosio?)"),
                fix: "upgrade mosio, remove the field, or put vendor data under \"extensions\"".into(),
            });
        }
        // a mix of voice, music and effects lands wherever the gains put it (-18 to -22 LUFS is common), far below the
        // -14 that social feeds play at; normalising is opt-in so renders keep the samples the author chose
        let has_audio = !self.audio.is_empty() || self.tracks.iter().any(|t| t.kind == "audio" && !t.clips.is_empty());
        // loudness is normalised by default (-14 LUFS, -1 dBTP); a preset that opts out keeps whatever level the gains
        // add up to, so say so when there is sound to level
        let off: Vec<&str> =
            self.output.iter().filter(|(_, o)| o["audio"]["loudness"]["mode"] == "measure").map(|(k, _)| k.as_str()).collect();
        if has_audio && !off.is_empty() {
            warnings.push(Issue {
                code: "W_LOUDNESS_OFF",
                message: format!(
                    "output preset {} turns loudness normalisation off (\"mode\": \"measure\"): the render keeps whatever level the gains add up to",
                    off.join(", ")
                ),
                fix: "remove \"mode\": \"measure\" to normalise to -14 LUFS / -1 dBTP (social and web), or set target_lufs (-16 for a podcast, -23 for broadcast); keep it only when a mastered mix must pass through unchanged".into(),
            });
        }
        if self.scenes.iter().any(|s| s.frames > 0 && (s.frames as f64 / self.fps.as_f64().max(1.0)) > 600.0) {
            warnings.push(Issue {
                code: "W_LONG_SCENE",
                message: "a scene is longer than 10 minutes".into(),
                fix: "split it so edits invalidate less".into(),
            });
        }
    }
}
