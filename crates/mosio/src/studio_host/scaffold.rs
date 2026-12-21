//! New-video scaffolding for the Studio host (scaffold.ts and the parts of scripts/prim.mjs it uses: `ids`, `manifest`,
//! `bundle`, `install`, `copyFonts`). Nothing here needs Node. Primitives are read from `<kit>/primitives` at run time;
//! the files written are byte-identical to what the removed Node host wrote.

use super::hosterr::HostError;
use super::hostproto::valid_scene_id;
use super::ojson::{J, js_num};
use regex::Regex;
use std::path::{Path, PathBuf};

pub const GSAP: &str = "gsap@3.15.1";
const FONTS: [&str; 3] = ["Inter-Regular.otf", "Inter-Bold.otf", "Inter-ExtraBold.otf"];
const MAX_SCENES: usize = 200;
const RATIOS: [&str; 3] = ["16:9", "9:16", "1:1"];
const BLANK_FPS: [f64; 4] = [24.0, 25.0, 30.0, 60.0];
const BLANK_DURATION: (f64, f64) = (2.0, 120.0);

fn io(e: std::io::Error) -> HostError {
    HostError::raw(e.to_string())
}

/// `fail(msg)` of prim.mjs: an Error with no usable code
fn prim_fail(msg: impl Into<String>) -> HostError {
    HostError::raw(msg)
}

fn bad_request(m: impl Into<String>) -> HostError {
    HostError::bad("E_BAD_REQUEST", m)
}

/// the primitives of a kit
pub struct Prims {
    pub root: PathBuf,
    /// where Inter is looked for after `fonts_from`: $`MOSIO_FONT_DIR`, $`FONT_DIR`, /usr/share/fonts/opentype/inter
    pub font_dirs: Vec<PathBuf>,
}

impl Prims {
    pub fn new(repo: &Path) -> Prims {
        let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        let font_dirs = [env("MOSIO_FONT_DIR"), env("FONT_DIR"), Some(PathBuf::from("/usr/share/fonts/opentype/inter"))]
            .into_iter()
            .flatten()
            .collect();
        Prims { root: repo.join("primitives"), font_dirs }
    }

    fn read(&self, p: &Path) -> Result<String, HostError> {
        std::fs::read_to_string(p).map_err(io)
    }

    /// every primitive directory (one with a primitive.json), sorted
    pub fn ids(&self) -> Result<Vec<String>, HostError> {
        let mut out: Vec<String> = std::fs::read_dir(&self.root)
            .map_err(io)?
            .flatten()
            .filter(|d| d.file_type().is_ok_and(|t| t.is_dir()) && d.path().join("primitive.json").exists())
            .filter_map(|d| d.file_name().into_string().ok())
            .collect();
        out.sort();
        Ok(out)
    }

    pub fn manifest(&self, id: &str) -> Result<J, HostError> {
        let text = self.read(&self.root.join(id).join("primitive.json"))?;
        J::parse(&text).map_err(HostError::raw)
    }

    fn golden_frames(&self, id: &str) -> Result<f64, HostError> {
        let m = self.manifest(id)?;
        m.get("golden")
            .and_then(|g| g.get("scene_frames"))
            .and_then(J::as_f64)
            .ok_or_else(|| HostError::raw("Cannot read properties of undefined (reading 'scene_frames')"))
    }

    /// shared/prim.css plus the CSS of every converted primitive
    fn prim_css(&self) -> Result<String, HostError> {
        let mut extra = Vec::new();
        for i in self.ids()? {
            let f = self.root.join(&i).join("prim.css");
            if f.exists() {
                extra.push(self.read(&f)?.trim_end().to_string());
            }
        }
        let mut css = self.read(&self.root.join("shared/prim.css"))?;
        if !extra.is_empty() {
            css.push_str(&format!("\n{}\n", extra.join("\n")));
        }
        Ok(css)
    }

    /// core + the chosen primitives (default all) as one script
    pub fn bundle(&self, only: &[String]) -> Result<String, HostError> {
        let all = self.ids()?;
        let pick: &[String] = if only.is_empty() { &all } else { only };
        for i in pick {
            if !all.contains(i) {
                return Err(prim_fail(format!("unknown primitive '{i}' (known: {})", all.join(", "))));
            }
        }
        let chosen: Vec<&String> = all.iter().filter(|i| pick.contains(i)).collect();
        let mut parts = Vec::new();
        for i in &chosen {
            parts.push(self.read(&self.root.join(i).join(format!("{i}.js")))?.trim_end().to_string());
        }
        let mut particles = false;
        for i in &chosen {
            if self.manifest(i)?.get("kind").and_then(J::as_str) == Some("particles") {
                particles = true;
                break;
            }
        }
        let fx = if particles { format!("{}\n", self.read(&self.root.join("shared/particles.js"))?.trim_end()) } else { String::new() };
        let names: Vec<&str> = chosen.iter().map(|s| s.as_str()).collect();
        Ok(format!(
            "/* mosio-prims bundle: {} */\n{}\n{fx}{}\n",
            names.join(", "),
            self.read(&self.root.join("shared/mosio-prims.js"))?.trim_end(),
            parts.join("\n")
        ))
    }

    /// shared/tokens.css for a W x H canvas: the sizes scale with the shorter side (1080 is the reference)
    fn tokens_for(&self, w: f64, h: f64) -> Result<String, HostError> {
        let k = w.min(h) / 1080.0;
        let px = |n: f64| format!("{}px", js_num((n * k + 0.5).floor()));
        let mut t = self.read(&self.root.join("shared/tokens.css"))?;
        let margin = if w < h { 72.0 } else { 140.0 };
        for (re, to) in [
            (r"--w: \d+px;", format!("--w: {}px;", js_num(w))),
            (r"--h: \d+px;", format!("--h: {}px;", js_num(h))),
            (r"--fs-display: \d+px;", format!("--fs-display: {};", px(112.0))),
            (r"--fs-body: \d+px;", format!("--fs-body: {};", px(48.0))),
            (r"--margin: \d+px;", format!("--margin: {};", px(margin))),
            (r"--radius: \d+px;", format!("--radius: {};", px(16.0))),
        ] {
            let re = Regex::new(re).map_err(|e| HostError::raw(e.to_string()))?;
            t = re.replace(&t, regex::NoExpand(&to)).into_owned();
        }
        Ok(t)
    }

    fn font_dir(&self, from: Option<&Path>) -> Option<PathBuf> {
        from.map(Path::to_path_buf).into_iter().chain(self.font_dirs.iter().cloned()).find(|d| FONTS.iter().all(|f| d.join(f).exists()))
    }

    /// copy Inter into `dest/assets/fonts`; the paths as the manifest names them
    pub fn copy_fonts(&self, dest: &Path, from: Option<&Path>) -> Result<Vec<String>, HostError> {
        let Some(dir) = self.font_dir(from) else {
            let tried: Vec<String> =
                from.map(Path::to_path_buf).into_iter().chain(self.font_dirs.iter().cloned()).map(|d| d.display().to_string()).collect();
            return Err(prim_fail(format!("Inter fonts not found in {} (use --fonts-from DIR)", tried.join(", "))));
        };
        std::fs::create_dir_all(dest.join("assets/fonts")).map_err(io)?;
        for f in FONTS {
            std::fs::copy(dir.join(f), dest.join("assets/fonts").join(f)).map_err(io)?;
        }
        Ok(FONTS.iter().map(|f| format!("assets/fonts/{f}")).collect())
    }

    /// copy the bundle, prim.css and tokens sized for the project (if absent) into `project/shared`, and declare them
    /// and the gsap library in `project/mosio.json`
    pub fn install(&self, project: &Path, only: &[String], fonts_from: Option<&Path>) -> Result<(), HostError> {
        let mp = project.join("mosio.json");
        if !mp.exists() {
            return Err(prim_fail(format!("{} not found", mp.display())));
        }
        let mut j = J::parse(&self.read(&mp)?).map_err(HostError::raw)?;
        let sh = project.join("shared");
        std::fs::create_dir_all(&sh).map_err(io)?;
        std::fs::write(sh.join("mosio-prims.js"), self.bundle(only)?).map_err(io)?;
        // tokens sized for this canvas: --w/--h and the type scale follow the project (a 9:16 project gets 1080x1920)
        if !sh.join("tokens.css").exists() {
            let dim = |k: &str, d: f64| j.get(k).filter(|v| v.truthy()).and_then(J::as_f64).unwrap_or(d);
            std::fs::write(sh.join("tokens.css"), self.tokens_for(dim("width", 1920.0), dim("height", 1080.0))?).map_err(io)?;
        }
        // Inter: copy it in and declare it when this machine has it; otherwise leave the @font-face rules out
        if !j.get("assets").is_some_and(J::truthy) {
            j.set("assets", J::Arr(vec![]));
        }
        let mut fonts = FONTS.iter().all(|f| project.join("assets/fonts").join(f).exists());
        if !fonts && self.font_dir(fonts_from).is_some() {
            self.copy_fonts(project, fonts_from)?;
            fonts = true;
        }
        if fonts {
            push_unique(&mut j, "assets", FONTS.iter().map(|f| format!("assets/fonts/{f}")))?;
        }
        let css = self.prim_css()?;
        let css = if fonts {
            css
        } else {
            Regex::new(r"(?m)^@font-face[^\n]*\n").map_err(|e| HostError::raw(e.to_string()))?.replace_all(&css, "").into_owned()
        };
        std::fs::write(sh.join("prim.css"), css).map_err(io)?;
        push_unique(&mut j, "shared", ["shared/tokens.css", "shared/prim.css", "shared/mosio-prims.js"].map(String::from))?;
        push_unique(&mut j, "libraries", [GSAP.to_string()])?;
        std::fs::write(&mp, format!("{}\n", j.pretty())).map_err(io)
    }
}

/// `if (!(j[key] || (j[key] = [])).includes(x)) j[key].push(x)` for each x
fn push_unique(j: &mut J, key: &str, items: impl IntoIterator<Item = String>) -> Result<(), HostError> {
    if !j.get(key).is_some_and(J::truthy) {
        j.set(key, J::Arr(vec![]));
    }
    let Some(J::Arr(a)) = j.get_mut(key) else { return Err(HostError::raw(format!("j.{key}.push is not a function"))) };
    for x in items {
        if !a.iter().any(|v| v.as_str() == Some(&x)) {
            a.push(J::Str(x));
        }
    }
    Ok(())
}

/// `[{id, title, kind, summary, frames}]` of every primitive
pub fn list_primitives(prims: &Prims) -> Result<J, HostError> {
    let mut out = Vec::new();
    for id in prims.ids()? {
        let m = prims.manifest(&id)?;
        let s = |k: &str| m.get(k).cloned().unwrap_or(J::Null);
        out.push(crate::jobj![
            ("id", id.clone()),
            ("title", s("title")),
            ("kind", s("kind")),
            ("summary", s("summary")),
            ("frames", prims.golden_frames(&id)?)
        ]);
    }
    Ok(J::Arr(out))
}

pub struct BlankOptions<'a> {
    pub name: &'a str,
    pub ratio: &'a J,
    pub fps: &'a J,
    pub duration_s: &'a J,
}

/// an empty project (mosio.json with no scenes yet) at the chosen size; the first scene is added with `add_scene`
pub fn create_blank(prims: &Prims, dest: &Path, o: &BlankOptions) -> Result<(), HostError> {
    let ratio = o
        .ratio
        .as_str()
        .filter(|r| RATIOS.contains(r))
        .ok_or_else(|| bad_request(format!("ratio must be one of {}", RATIOS.join(", "))))?;
    let fps = o
        .fps
        .as_f64()
        .filter(|f| BLANK_FPS.contains(f))
        .ok_or_else(|| bad_request(format!("fps must be one of {}", BLANK_FPS.map(js_num).join(", "))))?;
    let dur = o
        .duration_s
        .as_f64()
        .filter(|d| *d >= BLANK_DURATION.0 && *d <= BLANK_DURATION.1)
        .ok_or_else(|| bad_request(format!("duration_s must be {} to {}", js_num(BLANK_DURATION.0), js_num(BLANK_DURATION.1))))?;
    let (width, height) = match ratio {
        "16:9" => (1920.0, 1080.0),
        "9:16" => (1080.0, 1920.0),
        _ => (1080.0, 1080.0),
    };
    std::fs::create_dir_all(dest.join("scenes")).map_err(io)?;
    let empty = || J::Arr(vec![]);
    let manifest = crate::jobj![
        ("mosio", 0usize),
        ("name", o.name),
        ("description", "Blank video created in Studio."),
        ("width", width),
        ("height", height),
        ("fps", fps),
        ("seed", 1usize),
        ("background", "#0b1020"),
        ("libraries", empty()),
        ("shared", empty()),
        ("assets", empty()),
        ("scenes", empty()),
        ("transitions", empty()),
        ("audio", empty())
    ];
    std::fs::write(dest.join("mosio.json"), format!("{}\n", manifest.pretty())).map_err(io)?;
    // tokens sized for the chosen format (the primitives read --w/--h/--fs-*/--margin)
    let base = prims.read(&prims.root.join("shared/tokens.css"))?;
    let portrait = height > width;
    let sq = width == height;
    let pick = |p: &str, s: &str, l: &str| {
        (if portrait {
            p
        } else if sq {
            s
        } else {
            l
        })
        .to_string()
    };
    let sizes = [
        ("--w", format!("{}px", js_num(width))),
        ("--h", format!("{}px", js_num(height))),
        ("--fs-display", pick("120px", "96px", "112px")),
        ("--fs-body", pick("54px", "44px", "48px")),
        ("--margin", pick("96px", "80px", "140px")),
    ];
    let mut tokens = base;
    for (k, v) in sizes {
        let re = Regex::new(&format!(r"({}\s*:)[^;]+;", regex::escape(k))).map_err(|e| HostError::raw(e.to_string()))?;
        tokens = re.replace(&tokens, |c: &regex::Captures| format!("{} {v};", &c[1])).into_owned();
    }
    std::fs::create_dir_all(dest.join("shared")).map_err(io)?;
    std::fs::write(dest.join("shared/tokens.css"), tokens).map_err(io)?;
    add_scene(prims, dest, "title-card", Some("intro"), Some((dur * fps + 0.5).floor()))?;
    Ok(())
}

/// Project content is untrusted (a template or imported project can carry symlinks): everything add-scene writes must
/// be a plain directory or file inside the project, never a link to somewhere else.
fn assert_plain(dir: &Path) -> Result<(), HostError> {
    for (rel, is_dir) in [
        ("mosio.json", false),
        ("scenes", true),
        ("shared", true),
        ("shared/mosio-prims.js", false),
        ("shared/prim.css", false),
        ("shared/tokens.css", false),
        ("assets", true),
        ("assets/fonts", true),
    ] {
        let Ok(st) = std::fs::symlink_metadata(dir.join(rel)) else { continue }; // absent: created by us as a plain entry
        if st.file_type().is_symlink() || (if is_dir { !st.is_dir() } else { !st.is_file() }) {
            let kind = if is_dir { "dir" } else { "file" };
            return Err(HostError::bad(
                "E_BAD_PROJECT",
                format!("{rel} in the project is a link or not a plain {kind}; refusing to write through it"),
            ));
        }
    }
    Ok(())
}

/// Insert a scene made from a primitive: installs the bundle (union with the primitives the project already has),
/// copies the primitive's scene file with its semantic ids namespaced to the new scene, and appends the scene to
/// mosio.json. Returns `{sceneId, primitive, frames}`.
pub fn add_scene(prims: &Prims, dir: &Path, primitive: &str, id: Option<&str>, frames: Option<f64>) -> Result<J, HostError> {
    assert_plain(dir)?;
    let ids = prims.ids()?;
    if !ids.iter().any(|i| i == primitive) {
        return Err(HostError::new("E_UNKNOWN_PRIMITIVE", format!("no primitive {}", J::from(primitive).compact()), 404));
    }
    let mp = dir.join("mosio.json");
    let man = J::parse(&prims.read(&mp)?).map_err(HostError::raw)?;
    let scenes =
        man.get("scenes").and_then(J::as_arr).ok_or_else(|| HostError::raw("Cannot read properties of undefined (reading 'length')"))?;
    if scenes.len() >= MAX_SCENES {
        return Err(bad_request(format!("a project takes at most {MAX_SCENES} scenes here")));
    }
    let taken: Vec<&str> = scenes.iter().filter_map(|s| s.get("id").and_then(J::as_str)).collect();
    let mut scene_id = id.unwrap_or(primitive).to_string();
    if !valid_scene_id(&scene_id) {
        return Err(bad_request("scene id: lowercase letters, digits and dash, starting with a letter"));
    }
    if id.is_none() {
        let mut n = 2;
        while taken.contains(&scene_id.as_str()) {
            scene_id = format!("{primitive}-{n}").chars().take(32).collect();
            n += 1;
        }
    }
    if taken.contains(&scene_id.as_str()) {
        return Err(HostError::new("E_EXISTS", format!("scene {scene_id} already exists"), 409));
    }
    let frames = match frames {
        Some(f) => f,
        None => prims.golden_frames(primitive)?,
    };
    if frames.fract() != 0.0 || !(1.0..=1_000_000.0).contains(&frames) {
        return Err(bad_request("frames out of range"));
    }
    // the primitives the project's bundle already has
    let mut have: Vec<String> = Vec::new();
    if let Ok(text) = std::fs::read_to_string(dir.join("shared/mosio-prims.js")) {
        let first = text.split('\n').next().unwrap_or("");
        let re = Regex::new(r"^/\* mosio-prims bundle: ([a-z0-9, -]+) \*/").map_err(|e| HostError::raw(e.to_string()))?;
        if let Some(c) = re.captures(first) {
            have = c[1].split(',').map(|s| s.trim().to_string()).collect();
        }
    }
    have.push(primitive.to_string());
    let mut set: Vec<String> = Vec::new();
    for h in have {
        if !set.contains(&h) {
            set.push(h);
        }
    }
    prims.install(dir, &set, None)?;
    let mut m = J::parse(&prims.read(&mp)?).map_err(HostError::raw)?;
    let font_re = Regex::new(r"\.(otf|ttf|woff2?)$").map_err(|e| HostError::raw(e.to_string()))?;
    let has_font = m.get("assets").and_then(J::as_arr).is_some_and(|a| a.iter().any(|v| v.as_str().is_some_and(|s| font_re.is_match(s))));
    if !has_font {
        let fonts = prims.copy_fonts(dir, None)?;
        let mut assets = m.get("assets").and_then(J::as_arr).cloned().unwrap_or_default();
        assets.extend(fonts.into_iter().map(J::Str));
        m.set("assets", J::Arr(assets));
    }
    let src = prims.read(&prims.root.join(primitive).join("scene.html"))?.replace(&format!("\"{primitive}/"), &format!("\"{scene_id}/"));
    std::fs::create_dir_all(dir.join("scenes")).map_err(io)?;
    let rel = format!("scenes/{scene_id}.html");
    {
        use std::io::Write;
        // O_EXCL: never follows or replaces an existing entry
        match std::fs::OpenOptions::new().write(true).create_new(true).open(dir.join(&rel)) {
            Ok(mut f) => f.write_all(src.as_bytes()).map_err(io)?,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(HostError::new("E_EXISTS", format!("{rel} already exists"), 409));
            }
            Err(e) => return Err(io(e)),
        }
    }
    if let Some(J::Arr(a)) = m.get_mut("scenes") {
        a.push(crate::jobj![("id", scene_id.clone()), ("src", rel), ("frames", frames)]);
    }
    assert_plain(dir)?;
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let tmp = PathBuf::from(format!("{}.{}.{ms}.tmp", mp.display(), std::process::id()));
    std::fs::write(&tmp, format!("{}\n", m.pretty())).map_err(io)?;
    std::fs::rename(&tmp, &mp).map_err(io)?;
    Ok(crate::jobj![("sceneId", scene_id), ("primitive", primitive), ("frames", frames)])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kit() -> PathBuf {
        crate::platform::canonicalize(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap()
    }

    /// Inter stand-ins (the bytes only have to be the same on both sides)
    fn fake_fonts(dir: &Path) {
        std::fs::create_dir_all(dir).unwrap();
        for (i, f) in FONTS.iter().enumerate() {
            std::fs::write(dir.join(f), format!("not a font {i}")).unwrap();
        }
    }

    fn prims_with(fonts: &Path) -> Prims {
        let mut p = Prims::new(&kit());
        p.font_dirs = vec![fonts.to_path_buf()];
        p
    }

    #[test]
    fn lists_primitives_and_refuses_bad_input() {
        let d = tempfile::tempdir().unwrap();
        let fonts = d.path().join("fonts");
        fake_fonts(&fonts);
        let prims = prims_with(&fonts);
        let list = list_primitives(&prims).unwrap();
        let first = list.as_arr().unwrap().iter().find(|p| p.get("id").and_then(J::as_str) == Some("title-card")).unwrap();
        for k in ["id", "title", "kind", "summary", "frames"] {
            assert!(first.get(k).is_some(), "{k}");
        }
        assert!(list.as_arr().unwrap().len() >= 70);
        let proj = d.path().join("p");
        let bad = |ratio: &str, fps: f64, dur: f64| {
            create_blank(&prims, &proj, &BlankOptions { name: "x", ratio: &J::from(ratio), fps: &J::from(fps), duration_s: &J::from(dur) })
                .unwrap_err()
        };
        assert_eq!(bad("4:3", 30.0, 10.0).message(), "ratio must be one of 16:9, 9:16, 1:1");
        assert_eq!(bad("16:9", 29.0, 10.0).message(), "fps must be one of 24, 25, 30, 60");
        assert_eq!(bad("16:9", 30.0, 1.0).message(), "duration_s must be 2 to 120");
        create_blank(&prims, &proj, &BlankOptions { name: "x", ratio: &J::from("16:9"), fps: &J::from(30.0), duration_s: &J::from(2.0) })
            .unwrap();
        let e = add_scene(&prims, &proj, "nope", None, None).unwrap_err();
        assert_eq!((e.code(), e.status()), ("E_UNKNOWN_PRIMITIVE", 404));
        let e = add_scene(&prims, &proj, "title-card", Some("Bad Id"), None).unwrap_err();
        assert_eq!(e.code(), "E_BAD_REQUEST");
        let e = add_scene(&prims, &proj, "title-card", Some("intro"), None).unwrap_err();
        assert_eq!((e.code(), e.status()), ("E_EXISTS", 409));
        // a link in the project is never written through
        #[cfg(unix)]
        {
            let other = d.path().join("elsewhere");
            std::fs::create_dir_all(&other).unwrap();
            std::fs::remove_dir_all(proj.join("shared")).unwrap();
            std::os::unix::fs::symlink(&other, proj.join("shared")).unwrap();
            let e = add_scene(&prims, &proj, "title-card", Some("two"), None).unwrap_err();
            assert_eq!((e.code(), e.status()), ("E_BAD_PROJECT", 400));
            assert!(std::fs::read_dir(&other).unwrap().next().is_none());
        }
        // no Inter anywhere: the Node host fails the same way (code E_HOST)
        let none = Prims { font_dirs: vec![], ..Prims::new(&kit()) };
        let e = create_blank(
            &none,
            &d.path().join("q"),
            &BlankOptions { name: "x", ratio: &J::from("16:9"), fps: &J::from(30.0), duration_s: &J::from(2.0) },
        )
        .unwrap_err();
        assert_eq!((e.code(), e.status()), ("E_HOST", 500));
        assert!(e.message().starts_with("Inter fonts not found in "));
    }
}
