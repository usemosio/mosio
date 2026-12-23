//! HyperFrames import: turn a HyperFrames project (one `index.html` with a `data-composition-id` root and
//! `window.__timelines`) into a Mosio project, one scene per top-level clip boundary (one scene when there is none). The page runtime adapts `__timelines` and clip visibility.

use anyhow::{Context, Result};
use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

static HF_ROOT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"<[a-zA-Z0-9]+[^>]*data-composition-id="[^"]*"[^>]*>"#).unwrap());
static HF_ATTR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"data-(width|height|duration)="([0-9.]+)""#).unwrap());
static GSAP_SRC: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"src="(?:\./gsap(?:\.min)?\.js|https?://[^"]*gsap[^"]*/gsap(?:\.min)?\.js)""#).unwrap());

/// `mosio import-hyperframes`: turn a HyperFrames project (index.html with a `data-composition-id` root and
/// `window.__timelines`) into a Mosio project, one scene per shot (see `pieces`). GSAP is mapped to the pinned optional library.
pub fn import(src: &Path, dst: &Path, fps: u32) -> Result<serde_json::Value> {
    let mut index = String::new();
    {
        use std::io::Read;
        crate::safefs::open_nofollow(&src.join("index.html"))
            .with_context(|| {
                format!("E_IMPORT: cannot open {}/index.html (hint: SRC must be a HyperFrames project folder with an index.html at its top level)", src.display())
            })?
            .read_to_string(&mut index)
            .with_context(|| format!("{}/index.html", src.display()))?;
    }
    let root_match = HF_ROOT.find(&index).context(
        "E_IMPORT: index.html has no element with a data-composition-id attribute (hint: the root element of a HyperFrames composition looks like <div data-composition-id=\"main\" data-width=\"1080\" data-height=\"1920\" data-duration=\"5\">)",
    )?;
    let line = index[..root_match.start()].matches('\n').count() + 1;
    let root = root_match.as_str().to_string();
    let missing = |k: &str| {
        anyhow::anyhow!(
            "E_IMPORT: the composition root <{}> (index.html line {line}) has no usable data-{k} (hint: add data-{k}=\"{}\" as a plain number{}; width and height are pixels, duration is seconds)",
            root.trim_start_matches('<').split(|c: char| c.is_whitespace() || c == '>').next().unwrap_or("div"),
            match k {
                "width" => "1080",
                "height" => "1920",
                _ => "5",
            },
            if root.contains(&format!("data-{k}=")) { ", not a unit like 5s or an expression" } else { "" },
        )
    };
    let attr = |k: &str| HF_ATTR.captures_iter(&root).find(|c| &c[1] == k).and_then(|c| c[2].parse::<f64>().ok());
    let (w, h, dur) = (
        attr("width").ok_or_else(|| missing("width"))?,
        attr("height").ok_or_else(|| missing("height"))?,
        attr("duration").ok_or_else(|| missing("duration"))?,
    );
    if dst.exists() {
        anyhow::bail!("E_IMPORT: {} already exists (hint: choose a DST that does not exist yet, or remove it first)", dst.display());
    }
    std::fs::create_dir_all(dst)?;
    let mut assets = Vec::new();
    // links in the source project are never followed (they could point at files outside it): skipped and reported
    let mut skipped_links: Vec<String> = Vec::new();
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        for e in std::fs::read_dir(src.join(&rel))? {
            let e = e?;
            let name = e.file_name().to_string_lossy().into_owned();
            if ["node_modules", "renders", "out"].contains(&name.as_str()) || crate::safefs::vcs_name(&name) {
                continue;
            }
            let r = rel.join(&name);
            if e.file_type()?.is_symlink() {
                skipped_links.push(r.to_string_lossy().replace('\\', "/"));
            } else if e.file_type()?.is_dir() {
                std::fs::create_dir_all(dst.join(&r))?;
                stack.push(r);
            } else if r != Path::new("index.html") {
                let mut from = crate::safefs::open_nofollow(&e.path())?;
                std::io::copy(&mut from, &mut std::fs::File::create(dst.join(&r))?)?;
                assets.push(r.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut libraries = Vec::new();
    let mut html = index;
    let vendored = assets.iter().any(|a| a.ends_with("gsap.min.js") || a.ends_with("gsap.js"));
    if !vendored && GSAP_SRC.is_match(&html) {
        html = GSAP_SRC.replace_all(&html, r#"src="/_lib/gsap@3.15.1/gsap.min.js""#).into_owned();
        libraries.push("gsap@3.15.1");
    }
    // sound clips go to mosio.json audio tracks (a page's own media never reaches the render's sound track)
    let carried = crate::scene_audio::carry(&html, dur, fps, &assets);
    html = carried.html;
    let split = HF_ROOT.find(&html).and_then(|m| split_scenes(&html, (m.start(), m.end()), dur, fps, &assets));
    // a composition with no boundary is still a normal scene in scenes/, where the Studio can edit it (#39)
    // (a file of that name copied from SRC is an asset and stays as it is)
    let single = crate::scene_layout::free_file(1, "main", |f| dst.join(f).exists());
    if split.is_none() {
        std::fs::create_dir_all(dst.join(crate::scene_layout::DIR))?;
        std::fs::write(dst.join(&single), crate::scene_layout::root_absolute(&html, &assets))?;
    }
    assets.sort();
    let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "imported".into());
    let frames = (dur * fps as f64).round() as u32;
    let manifest = serde_json::json!({
        "mosio": 1, "name": name,
        "description": format!("Imported from HyperFrames project {}", src.display()),
        "width": w as u32, "height": h as u32, "fps": fps, "seed": 1, "background": "#000000",
        "libraries": libraries, "shared": [], "assets": assets,
        "scenes": [ { "id": "main", "src": single, "frames": frames } ],
        "transitions": [], "audio": []
    });
    let mut manifest = manifest;
    let mut scene_ids: Vec<String> = vec!["main".into()];
    if let Some(parts) = split {
        std::fs::create_dir_all(dst.join("scenes"))?;
        let mut list = Vec::new();
        scene_ids.clear();
        for (i, (id, doc, frames)) in parts.iter().enumerate() {
            let file = format!("scenes/{:02}-{id}.html", i + 1);
            std::fs::write(dst.join(&file), doc)?;
            list.push(serde_json::json!({ "id": id, "src": file, "frames": frames }));
            scene_ids.push(id.clone());
        }
        manifest["scenes"] = serde_json::Value::Array(list);
    }
    if !carried.tracks.is_empty() {
        manifest["tracks"] = serde_json::Value::Array(carried.tracks);
    }
    std::fs::write(dst.join("mosio.json"), serde_json::to_string_pretty(&manifest)?)?;
    // text elements get ids like every other scene's, so an inline text edit can address them
    if let Ok(project) = crate::project::Project::load(dst) {
        crate::compile::ids(&project, dst, true)?;
    }
    let mut notes = vec![
        "fonts not declared with @font-face fall back to system fonts (pinned via toolchain.lock fonts); run `mosio inspect` to see E_FONT_FALLBACK".to_string(),
        "HyperFrames runtime features beyond __timelines and data-start/data-duration clips are not emulated".into(),
    ];
    notes.extend(carried.notes);
    Ok(serde_json::json!({
        "ok": true, "project": dst, "frames": frames, "scenes": scene_ids, "libraries": libraries, "skipped_symlinks": skipped_links,
        "audio": carried.clips, "notes": notes,
        "next": "mosio check"
    }))
}

// ---------------------------------------------------------------- splitting a composition into scenes

static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?s)<(/?)([a-zA-Z][a-zA-Z0-9-]*)((?:"[^"]*"|'[^']*'|[^>"'])*)>"#).unwrap());
static DATA_START: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\bdata-start="([0-9.]+)""#).unwrap());
static DATA_DURATION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\bdata-duration="([0-9.]+)""#).unwrap());
static ID_ATTR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\bid="([^"]+)""#).unwrap());
static LABEL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\.addLabel\(\s*["']([^"']+)["']\s*,\s*([0-9]+(?:\.[0-9]+)?)\s*\)"#).unwrap());
const VOID: [&str; 14] = ["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];

/// A direct child element of a container: its byte span, opening tag span and timing.
struct Child {
    start: usize,
    end: usize,
    open_end: usize,
    id: Option<String>,
    timing: Option<(f64, f64)>,
}

/// The direct child elements of the element whose opening tag ends at `from`, and where its closing tag starts.
fn children_of(html: &str, from: usize) -> Option<(Vec<Child>, usize)> {
    let mut out = Vec::new();
    let mut pos = from;
    let mut open: Option<(usize, usize, String)> = None; // (start, open_end, tag) of the child being read
    let mut depth = 0usize;
    while let Some(m) = TAG.find_at(html, pos) {
        let c = TAG.captures_at(html, m.start()).unwrap();
        let (closing, name) = (&c[1] == "/", c[2].to_ascii_lowercase());
        // comments and raw-text elements hide tags inside them
        if let Some(i) = html[pos..m.start()].rfind("<!--")
            && let Some(e) = html[pos + i..].find("-->")
            && pos + i + e + 3 > m.start()
        {
            pos = pos + i + e + 3;
            continue;
        }
        pos = m.end();
        if !closing && (name == "script" || name == "style") {
            let end = html[pos..].to_ascii_lowercase().find(&format!("</{name}")).map(|i| pos + i)?;
            let close_end = html[end..].find('>').map(|i| end + i + 1)?;
            if depth == 0 {
                out.push(Child { start: m.start(), end: close_end, open_end: m.end(), id: None, timing: None });
            }
            pos = close_end;
            continue;
        }
        let self_closed = c[3].ends_with('/') || VOID.contains(&name.as_str());
        if closing {
            if depth == 0 {
                return Some((out, m.start()));
            }
            depth -= 1;
            if depth == 0 {
                let (start, open_end, _) = open.take()?;
                let tag = &html[start..open_end];
                let timing = match (DATA_START.captures(tag), DATA_DURATION.captures(tag)) {
                    (Some(a), Some(b)) => Some((a[1].parse().ok()?, b[1].parse().ok()?)),
                    _ => None,
                };
                out.push(Child { start, end: m.end(), open_end, id: ID_ATTR.captures(tag).map(|i| i[1].to_string()), timing });
            }
        } else if depth == 0 {
            if self_closed {
                let tag = &html[m.start()..m.end()];
                out.push(Child {
                    start: m.start(),
                    end: m.end(),
                    open_end: m.end(),
                    id: ID_ATTR.captures(tag).map(|i| i[1].to_string()),
                    timing: None,
                });
            } else {
                open = Some((m.start(), m.end(), name));
                depth = 1;
            }
        } else if !self_closed {
            depth += 1;
        }
    }
    None
}

/// One scene of a split composition: its start and end in composition seconds, and its id.
struct Piece {
    id: String,
    start: f64,
    end: f64,
}

pub(crate) fn scene_id(raw: &str) -> String {
    let s: String =
        raw.to_ascii_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    let s = s.trim_matches(|c| c == '-' || c == '_').to_string();
    if s.is_empty() || !s.starts_with(|c: char| c.is_ascii_alphanumeric()) { String::new() } else { s }
}

/// Cut points to scenes. A cut sits where a timed top-level clip (a clip or `data-composition-src` sub-composition that
/// does not span the whole composition) starts; with none of those, at a numeric GSAP label (`tl.addLabel("name", 3)`).
/// Scenes are named after the clip's id or the label. `None` when there is no boundary: the composition stays one scene.
fn pieces(html: &str, kids: &[Child], dur: f64) -> Option<Vec<Piece>> {
    const EPS: f64 = 0.01;
    let mut cuts: Vec<(f64, String)> = Vec::new();
    for k in kids {
        let Some((st, du)) = k.timing else { continue };
        if st <= EPS && st + du >= dur - EPS {
            continue; // lasts the whole video: in every scene
        }
        if st > EPS && st < dur - EPS {
            cuts.push((st, k.id.clone().unwrap_or_default()));
        } else if st <= EPS {
            cuts.push((0.0, k.id.clone().unwrap_or_default()));
        }
    }
    if cuts.is_empty() {
        for m in LABEL.captures_iter(html) {
            if let Ok(t) = m[2].parse::<f64>()
                && t < dur - EPS
            {
                cuts.push((t, m[1].to_string()));
            }
        }
    }
    cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
    cuts.dedup_by(|b, a| (a.0 - b.0).abs() <= EPS);
    // the first scene starts at 0 even if its first clip starts later
    match cuts.first_mut() {
        Some(first) if first.0 > EPS => cuts.insert(0, (0.0, String::new())),
        Some(first) => first.0 = 0.0,
        None => return None,
    }
    if cuts.len() < 2 {
        return None;
    }
    let mut used: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for (i, (st, raw)) in cuts.iter().enumerate() {
        let mut id = scene_id(raw);
        if id.is_empty() {
            id = format!("scene-{}", i + 1);
        }
        let base = id.clone();
        let mut n = 2;
        while used.contains(&id) {
            id = format!("{base}-{n}");
            n += 1;
        }
        used.push(id.clone());
        out.push(Piece { id, start: *st, end: cuts.get(i + 1).map_or(dur, |c| c.0) });
    }
    Some(out)
}

/// A scene's document: the composition without the top-level clips that are not on screen in `[start, end)`, clip
/// starts and the root duration made scene-local, and a script that shifts the timelines to the scene's start.
fn scene_doc(html: &str, root_open: (usize, usize), kids: &[Child], p: &Piece, assets: &[String]) -> String {
    const EPS: f64 = 0.01;
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for k in kids {
        let Some((st, du)) = k.timing else { continue };
        let on_screen = st < p.end - EPS && st + du > p.start + EPS;
        if !on_screen {
            edits.push((k.start, k.end, String::new()));
        } else if p.start > 0.0 {
            let tag = &html[k.start..k.open_end];
            edits.push((k.start, k.open_end, DATA_START.replace(tag, format!("data-start=\"{}\"", fmt_s(st - p.start))).into_owned()));
        }
    }
    let root_tag = &html[root_open.0..root_open.1];
    let new_root = DATA_DURATION.replace(root_tag, format!("data-duration=\"{}\"", fmt_s(p.end - p.start))).into_owned();
    edits.push((root_open.0, root_open.1, new_root));
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut doc = html.to_string();
    for (a, b, r) in edits {
        doc.replace_range(a..b, &r);
    }
    // the scene sits in scenes/, the source's relative paths were relative to its root
    doc = crate::scene_layout::root_absolute(&doc, assets);
    if p.start > 0.0 {
        let shift = format!(
            "<script>(function(){{var O={};var s=window.__timelines;if(!s)return;Object.keys(s).forEach(function(k){{var tl=s[k];if(!tl||typeof tl.totalTime!==\"function\"||tl.__mosioOff)return;tl.__mosioOff=1;var f=tl.totalTime;tl.totalTime=function(t){{return arguments.length&&t!==undefined?f.apply(this,[t+O].concat([].slice.call(arguments,1))):f.apply(this,arguments)}}}})}})();</script>\n",
            fmt_s(p.start)
        );
        match doc.to_ascii_lowercase().rfind("</body>") {
            Some(i) => doc.insert_str(i, &shift),
            None => doc.push_str(&shift),
        }
    }
    doc
}

fn fmt_s(x: f64) -> String {
    let s = format!("{:.3}", x);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The scenes of an imported composition: `(id, document, frames)` per scene, or `None` for a composition with no
/// boundary. `root` is the span of the root element's opening tag.
fn split_scenes(html: &str, root: (usize, usize), dur: f64, fps: u32, assets: &[String]) -> Option<Vec<(String, String, u32)>> {
    let (kids, _) = children_of(html, root.1)?;
    let is_code = |k: &Child| html[k.start..k.open_end].starts_with("<script") || html[k.start..k.open_end].starts_with("<style");
    let timed = kids.iter().filter(|k| k.timing.is_some_and(|(s, d)| !(s <= 0.01 && s + d >= dur - 0.01))).count();
    let mut elements = kids.iter().filter(|k| !is_code(k));
    // a single wrapper around the beats (`<div id="stage">`): split inside it
    let kids = match (timed, elements.next(), elements.next()) {
        (0, Some(w), None) => children_of(html, w.open_end)?.0,
        _ => kids,
    };
    let ps = pieces(html, &kids, dur)?;
    let frame = |t: f64| (t * fps as f64).round() as i64;
    Some(
        ps.iter()
            .map(|p| {
                let frames = (frame(p.end) - frame(p.start)).max(1) as u32;
                (p.id.clone(), scene_doc(html, root, &kids, p, assets), frames)
            })
            .collect(),
    )
}

// ---------------------------------------------------------------- registry items (sub-compositions)

static HF_TEMPLATE_OPEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<template[\s>]").unwrap());
static HF_LEAD_COMMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)^\s*(?:<!doctype html>\s*)?(<!--.*?-->)").unwrap());
static HF_LINK_EXTERNAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?s)<link\b[^>]*(?:fonts\.googleapis\.com|fonts\.gstatic\.com)[^>]*>\s*"#).unwrap());
static HF_FONT_FAMILY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"family=([^&:;:\x22]+)").unwrap());
static HF_SCRIPT_SRC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?s)<script\b[^>]*\bsrc="([^"]+)"[^>]*>\s*</script>\s*"#).unwrap());
static HF_GSAP_DIST: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^https://[^/]+/(?:npm/)?gsap@[0-9.]+/dist/([A-Za-z0-9]+)\.min\.js$").unwrap());
static HF_DURATION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"data-composition-duration="([0-9.]+)""#).unwrap());

/// Where a registry scene keeps the GSAP plugin files it needs (copied into the project, declared in `assets`).
pub const PLUGIN_DIR: &str = "assets/vendor/gsap";

/// A font file a project holds, for `@font-face`: family, root-absolute URL and CSS weight (`400` or `100 900`).
pub struct FontFace {
    pub family: String,
    pub url: String,
    pub weight: String,
}

static BACKGROUND: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:#[0-9a-fA-F]{3,8}|transparent|(?:rgba?|hsla?|(?:radial|linear|conic)-gradient)\([#a-zA-Z0-9(),.%\s-]{1,200}\))$")
        .unwrap()
});

/// A CSS background a scene may be given: a colour, `transparent` or a gradient; no quotes, braces, `url()` or `;`.
pub fn background_ok(s: &str) -> bool {
    BACKGROUND.is_match(s)
}

/// A registry item turned into a standalone scene document.
#[derive(Debug)]
pub struct RegistryScene {
    pub doc: String,
    /// GSAP plugin names the scene loads (`CustomEase`, ...): files to place under [`PLUGIN_DIR`]
    pub plugins: Vec<String>,
    /// font families the item asked for from a font service that the caller has no file for: pages have no network, so
    /// these fall back to the pinned fonts
    pub fonts: Vec<String>,
    /// families the item asked for that were declared with `@font-face` from the files the caller supplied
    pub fonts_declared: Vec<String>,
    pub duration: Option<f64>,
    /// the item uses Math.random: the page runtime seeds it per scene (the manifest `seed`), so frames stay stable
    pub uses_random: bool,
}

/// The CSS `format()` of a font file by its extension.
pub fn font_format(file: &str) -> &'static str {
    match file.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
        "ttf" => "truetype",
        "otf" => "opentype",
        _ => "woff2",
    }
}

/// Turn a registry item (a HyperFrames sub-composition: its markup sits in a `<template>`, its tunables in
/// `window.__hyperframes.getVariables()`) into a scene document: unwrap the template, hand the variables to the item
/// through the same call, map the GSAP script tags to the pinned library and the plugin copies in the project, and drop
/// font-service links. `vars` is the JSON object of variable overrides.
///
/// `faces` maps a font family to the root-absolute URL of a font file the project holds (variable fonts cover weights
/// 100 to 900); a requested family found there gets an `@font-face` rule instead of being reported as missing.
pub fn registry_scene(item: &str, vars: &serde_json::Value, background: &str, faces: &[FontFace]) -> Result<RegistryScene> {
    let open = HF_TEMPLATE_OPEN.find(item).context("E_REGISTRY_ITEM: the item has no <template> sub-composition")?;
    let tag_end = item[open.start()..].find('>').map(|i| open.start() + i + 1).context("E_REGISTRY_ITEM: unterminated <template>")?;
    let close = item.rfind("</template>").filter(|c| *c > tag_end).context("E_REGISTRY_ITEM: the <template> is not closed")?;
    let mut inner = item[tag_end..close].to_string();
    let header = HF_LEAD_COMMENT.captures(item).map(|c| c[1].to_string()).unwrap_or_default();
    let mut fonts: Vec<String> = Vec::new();
    for l in HF_LINK_EXTERNAL.find_iter(&inner) {
        for c in HF_FONT_FAMILY.captures_iter(&l.as_str().replace("&amp;", "&")) {
            let f = c[1].replace('+', " ");
            if !fonts.contains(&f) {
                fonts.push(f);
            }
        }
    }
    inner = HF_LINK_EXTERNAL.replace_all(&inner, "").into_owned();
    let (fonts_declared, fonts): (Vec<String>, Vec<String>) = fonts.into_iter().partition(|f| faces.iter().any(|x| x.family == *f));
    let font_css: String = faces
        .iter()
        .filter(|x| fonts_declared.contains(&x.family))
        .map(|FontFace { family, url, weight }| {
            format!(
                "  @font-face {{ font-family: \"{family}\"; src: url({url}) format(\"{}\"); font-weight: {weight}; font-display: block; }}\n",
                font_format(url)
            )
        })
        .collect();
    let (mut plugins, mut seen_gsap, mut external) = (Vec::<String>::new(), false, Vec::<String>::new());
    inner = HF_SCRIPT_SRC
        .replace_all(&inner, |c: &regex::Captures| {
            let src = &c[1];
            match HF_GSAP_DIST.captures(src).map(|m| m[1].to_string()) {
                Some(n) if n == "gsap" => {
                    if std::mem::replace(&mut seen_gsap, true) {
                        String::new()
                    } else {
                        "<script src=\"/_lib/gsap@3.15.1/gsap.min.js\"></script>\n".to_string()
                    }
                }
                Some(n) => {
                    if plugins.contains(&n) {
                        String::new()
                    } else {
                        let tag = format!("<script src=\"/{PLUGIN_DIR}/{n}.min.js\"></script>\n");
                        plugins.push(n);
                        tag
                    }
                }
                None => {
                    if src.starts_with("http") || src.starts_with("//") {
                        external.push(src.to_string());
                    }
                    c[0].to_string()
                }
            }
        })
        .into_owned();
    if !external.is_empty() {
        anyhow::bail!("E_REGISTRY_EXTERNAL: the item loads scripts from the network ({}); pages have no network", external.join(", "));
    }
    let uses_random = inner.contains("Math.random");
    let duration = HF_DURATION.captures(item).and_then(|c| c[1].parse::<f64>().ok());
    let vars_js = serde_json::to_string(vars)?.replace('<', "\\u003c");
    let bg = if background_ok(background) { background } else { "#000000" };
    let doc = format!(
        "<!doctype html>\n{header}\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<style>\n  html, body {{ margin: 0; width: 100%; height: 100%; overflow: hidden; background: {bg}; }}\n  body {{ position: relative; }}\n{font_css}</style>\n</head>\n<body>\n<script>window.__hyperframes = {{ getVariables: function () {{ return {vars_js}; }} }};</script>\n{inner}\n</body>\n</html>\n"
    );
    Ok(RegistryScene { doc, plugins, fonts, fonts_declared, duration, uses_random })
}

#[cfg(test)]
mod registry_tests {
    use super::*;

    const ITEM: &str = r#"<!doctype html>
<!-- Demo item. Licensed under MIT. -->
<html data-composition-id="demo" data-composition-duration="2.5"><head><title>x</title></head><body>
<template>
<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=Geist:wght@400&amp;family=Space+Mono&amp;display=block" />
<style>#root { position: absolute; inset: 0; }</style>
<div id="root" data-composition-id="demo" data-duration="2.5"><p class="t">Hi</p>
<script src="https://cdn.jsdelivr.net/npm/gsap@3.14.2/dist/gsap.min.js"></script>
<script src="https://cdn.jsdelivr.net/npm/gsap@3.14.2/dist/CustomEase.min.js"></script>
<script src="https://cdn.jsdelivr.net/npm/gsap@3.14.2/dist/gsap.min.js"></script>
<script>var v = window.__hyperframes.getVariables(); var r = Math.random(); window.__timelines = { demo: gsap.timeline({ paused: true }) };</script>
</div>
</template></body></html>"#;

    #[test]
    fn a_registry_item_becomes_a_standalone_scene() {
        let faces = vec![FontFace { family: "Geist".into(), url: "/assets/fonts/Geist-Variable.woff2".into(), weight: "100 900".into() }];
        let s = registry_scene(ITEM, &serde_json::json!({ "title": "A</script>" }), "#102030", &faces).unwrap();
        assert_eq!((s.plugins.as_slice(), s.fonts.as_slice()), (&["CustomEase".to_string()][..], &["Space Mono".to_string()][..]));
        assert_eq!(s.fonts_declared, ["Geist".to_string()]);
        assert!(s.doc.contains("font-family: \"Geist\"; src: url(/assets/fonts/Geist-Variable.woff2)"));
        assert_eq!((s.duration, s.uses_random), (Some(2.5), true));
        assert!(!s.doc.contains("googleapis") && !s.doc.contains("jsdelivr") && !s.doc.contains("<template"));
        assert_eq!(s.doc.matches("/_lib/gsap@3.15.1/gsap.min.js").count(), 1, "gsap is loaded once");
        assert!(s.doc.contains("/assets/vendor/gsap/CustomEase.min.js") && s.doc.contains("background: #102030"));
        assert!(s.doc.contains("Demo item. Licensed under MIT."), "the upstream notice stays in the scene");
        assert!(s.doc.contains(r"A\u003c/script>") && !s.doc.contains("A</script>"), "variables cannot close the script tag");
    }

    #[test]
    fn backgrounds_are_colours_or_gradients_only() {
        for ok in ["#fff", "#0a0a0a", "transparent", "linear-gradient(160deg,#0a0a0a 0%,#262626 100%)", "rgba(0, 0, 0, 0.5)"] {
            assert!(background_ok(ok), "{ok}");
        }
        for bad in ["red", "url(x.png)", "#fff; } body { display: none", "linear-gradient(red}", ""] {
            assert!(!background_ok(bad), "{bad}");
        }
    }

    #[test]
    fn items_that_load_network_scripts_or_have_no_template_are_refused() {
        let ext = ITEM.replace("jsdelivr.net/npm/gsap@3.14.2/dist/CustomEase.min.js", "evil.example/x.js");
        assert!(registry_scene(&ext, &serde_json::json!({}), "#000", &[]).unwrap_err().to_string().contains("E_REGISTRY_EXTERNAL"));
        assert!(registry_scene("<html></html>", &serde_json::json!({}), "#000", &[]).unwrap_err().to_string().contains("E_REGISTRY_ITEM"));
    }
}

#[cfg(test)]
mod split_tests {
    use super::*;

    const THREE: &str = r##"<!doctype html><html><head><script src="./gsap.min.js"></script><style>.t{position:absolute}</style></head><body>
<div id="root" data-composition-id="main" data-start="0" data-duration="9" data-width="1080" data-height="1920">
  <div id="bg" class="clip" data-start="0" data-duration="9" data-track-index="0"></div>
  <div id="hook" class="clip" data-start="0" data-duration="3" data-track-index="1"><p class="t" id="h1">Hook</p></div>
  <section id="Problem Beat" class="clip" data-start="3" data-duration="3" data-track-index="1"><p class="t" id="p1">Problem</p><img src="./a.png"></section>
  <div id="cta" class="clip" data-start="6" data-duration="3" data-track-index="1"><p class="t" id="c1">Buy</p></div>
</div>
<script>
const tl = gsap.timeline({ paused: true });
tl.from("#h1", { opacity: 0, duration: 1 }, 0.2);
tl.from("#p1", { opacity: 0, duration: 1 }, 3.2);
tl.from("#c1", { opacity: 0, duration: 1 }, 6.2);
window.__timelines = { main: tl };
</script></body></html>"##;

    fn project(name: &str, html: &str) -> (std::path::PathBuf, serde_json::Value) {
        let root = std::env::temp_dir().join(format!("mosio-split-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let src = root.join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("index.html"), html).unwrap();
        let r = import(&src, &root.join("dst"), 30).unwrap();
        (root.join("dst"), r)
    }

    #[test]
    fn three_beats_become_three_scenes_named_after_their_clips() {
        let (dst, r) = project("three", THREE);
        assert_eq!(r["scenes"], serde_json::json!(["hook", "problem-beat", "cta"]));
        let m: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dst.join("mosio.json")).unwrap()).unwrap();
        let sc = m["scenes"].as_array().unwrap();
        assert_eq!(sc.iter().map(|s| s["frames"].as_u64().unwrap()).sum::<u64>(), 270);
        assert_eq!(sc[1]["src"], "scenes/02-problem-beat.html");
        assert!(!dst.join("index.html").exists());
        let mid = std::fs::read_to_string(dst.join("scenes/02-problem-beat.html")).unwrap();
        assert!(mid.contains("id=\"p1\"") && !mid.contains("id=\"h1\"") && !mid.contains("id=\"c1\""), "{mid}");
        assert!(mid.contains("id=\"bg\""), "a clip that lasts the whole video is in every scene");
        assert!(mid.contains("data-start=\"0\"") && mid.contains("data-duration=\"3\""), "{mid}");
        assert!(
            mid.contains("var O=3;") && mid.contains("src=\"/a.png\"") && mid.contains("src=\"/_lib/gsap@3.15.1/gsap.min.js\""),
            "{mid}"
        );
        let first = std::fs::read_to_string(dst.join("scenes/01-hook.html")).unwrap();
        assert!(!first.contains("var O="), "the first scene needs no shift");
        assert!(first.contains(r#"data-mosio-id="hook/p-1""#) && mid.contains(r#"data-mosio-id="problem-beat/p-1""#), "{first}");
        std::fs::remove_dir_all(dst.parent().unwrap()).ok();
    }

    #[test]
    fn a_composition_without_a_boundary_stays_one_scene() {
        let one = THREE
            .replace("data-duration=\"3\"", "data-duration=\"9\"")
            .replace("data-start=\"3\"", "data-start=\"0\"")
            .replace("data-start=\"6\"", "data-start=\"0\"");
        let (dst, r) = project("one", &one);
        assert_eq!(r["scenes"], serde_json::json!(["main"]));
        // a normal scene in scenes/, where the Studio can write it, not a document at the project root (#39)
        assert!(!dst.join("index.html").exists());
        let m: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dst.join("mosio.json")).unwrap()).unwrap();
        assert_eq!(m["scenes"], serde_json::json!([{ "id": "main", "src": "scenes/01-main.html", "frames": 270 }]));
        crate::editfile::check_path("scenes/01-main.html").unwrap();
        let doc = std::fs::read_to_string(dst.join("scenes/01-main.html")).unwrap();
        assert!(doc.contains("src=\"/a.png\"") && doc.contains("src=\"/_lib/gsap@3.15.1/gsap.min.js\""), "{doc}");
        // with ids, so an inline text edit can address its texts
        assert!(doc.contains(r#"<p data-mosio-id="main/p-1" class="t" id="h1">Hook</p>"#), "{doc}");
        assert!(doc.contains(r#"data-mosio-id="main/p-3""#), "{doc}");
        std::fs::remove_dir_all(dst.parent().unwrap()).ok();
    }

    #[test]
    fn timeline_labels_split_when_there_are_no_clip_boundaries() {
        let html = r#"<html><body><div data-composition-id="main" data-duration="6" data-width="640" data-height="360"><h1 id="t">x</h1></div>
<script>const tl = gsap.timeline({paused:true}); tl.addLabel("intro", 0); tl.addLabel("middle", 2.5); window.__timelines = {main: tl};</script></body></html>"#;
        let (dst, r) = project("labels", html);
        assert_eq!(r["scenes"], serde_json::json!(["intro", "middle"]));
        std::fs::remove_dir_all(dst.parent().unwrap()).ok();
    }

    #[test]
    fn beats_inside_one_stage_wrapper_split_too() {
        let html = THREE
            .replace("<div id=\"bg\"", "<div id=\"stage\" class=\"clip\" data-start=\"0\" data-duration=\"9\">\n<div id=\"bg\"")
            .replace("</div>\n<script>\nconst", "</div></div>\n<script>\nconst");
        let (dst, r) = project("stage", &html);
        assert_eq!(r["scenes"], serde_json::json!(["hook", "problem-beat", "cta"]));
        std::fs::remove_dir_all(dst.parent().unwrap()).ok();
    }
}
