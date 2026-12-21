//! The static half of `mosio fix`: known libraries (gsap, three, lottie, d3) loaded from any URL become the pinned `/_lib/`
//! ones and are declared in `mosio.json`; a scene that calls GSAP or d3 without loading it gets the script tag; external
//! files (fetched first by `fetch`) are linked from `/assets/ext/…` and declared; a relative path that names a file of the
//! project becomes root-absolute. Pure text in, text out: no disk, no network. Whatever it cannot fix is left for `check`.

use regex::Regex;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::sync::LazyLock;

type Files = Vec<(String, Vec<u8>)>;

/// name, `libraries` entry, the pinned file
const LIBS: [(&str, &str, &str); 4] = [
    ("gsap", "gsap@3.15.1", "/_lib/gsap@3.15.1/gsap.min.js"),
    ("three", "three@0.187.0", "/_lib/three@0.187.0/build/three.module.js"),
    ("lottie", "lottie-web@5.13.0", "/_lib/lottie-web@5.13.0/build/player/lottie.min.js"),
    ("d3", "d3@7.9.0", "/_lib/d3@7.9.0/d3.min.js"),
];

/// What `mosio_fetch` brought in for the URLs of this save.
#[derive(Debug, Default, Clone)]
pub(super) struct Fetched {
    /// the external URL → its project path
    pub(super) paths: HashMap<String, String>,
    /// the files to store (path, bytes), the stylesheets already rewritten to project paths
    pub(super) files: Files,
    /// a font file name the project lacks (`Poppins-800.woff2`, lower case) → the Google Fonts copy of it
    pub(super) fonts: HashMap<String, String>,
    /// those font files (stored only when a scene ends up using one)
    pub(super) font_files: Files,
    /// the `assets/ext/` files the project already holds (they are not downloaded again)
    pub(super) stored: Vec<String>,
    /// what this run downloaded: the URL → (its project path, SHA-256 of the bytes stored, their length)
    pub(super) pins: std::collections::BTreeMap<String, (String, String, usize)>,
}

/// One URL in a text: where its value sits, and what kind of reference it is.
#[derive(Debug, Clone)]
pub(super) struct Ref {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) url: String,
    /// the value of a `<script src>`: the open tag spans `tag.0..tag.1`
    pub(super) script: Option<(usize, usize)>,
    /// loaded as an ES module (`<script type="module" src>`, an `import` in a module script, an import map value): what
    /// it imports is downloaded too
    pub(super) module: bool,
}

#[expect(clippy::expect_used, reason = "constant patterns, proven by the tests")]
static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)<([a-z][a-z0-9]*)\b([^>]*)>"#).expect("tag pattern"));
#[expect(clippy::expect_used, reason = "constant patterns, proven by the tests")]
static ATTR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?is)\b(?:src|href|poster)\s*=\s*(?:"([^"]*)"|'([^']*)')"#).expect("attr pattern"));
#[expect(clippy::expect_used, reason = "constant patterns, proven by the tests")]
static CSS_URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)url\(\s*(?:"([^"]*)"|'([^']*)'|([^)\s"']+))\s*\)|@import\s+(?:"([^"]*)"|'([^']*)')"#).expect("css pattern")
});
#[expect(clippy::expect_used, reason = "constant patterns, proven by the tests")]
static USES_GSAP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bgsap\s*[.(]").expect("gsap pattern"));
#[expect(clippy::expect_used, reason = "constant patterns, proven by the tests")]
static USES_D3: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bd3\s*\.").expect("d3 pattern"));
#[expect(clippy::expect_used, reason = "constant patterns, proven by the tests")]
static USES_LOTTIE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\blottie\s*\.").expect("lottie pattern"));

#[expect(clippy::expect_used, reason = "constant patterns, proven by the tests")]
static SCRIPT_ELEMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)<script\b([^>]*)>(.*?)</script>"#).expect("script pattern"));
/// A module specifier: `import x from "…"`, `import{a as b}from"…"`, `export * from "…"`, `import "…"`, `import("…")`.
#[expect(clippy::expect_used, reason = "constant patterns, proven by the tests")]
pub(super) static MODULE_SPEC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\b(?:import|export)\s*(?:[\w$*{}\s,]*?\bfrom\s*)?["']([^"'\s]+)["']|\bimport\s*\(\s*["']([^"'\s]+)["']\s*\)"#)
        .expect("module specifier pattern")
});
#[expect(clippy::expect_used, reason = "constant patterns, proven by the tests")]
static JSON_URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""((?:https?:)?//[^"\s]+)""#).expect("json url pattern"));

/// The `type` of a tag's attributes, lower case (empty when there is none).
fn type_of(attrs: &str) -> String {
    TYPE_ATTR.captures(attrs).and_then(|t| (1..=3).find_map(|i| t.get(i))).map(|t| t.as_str().to_ascii_lowercase()).unwrap_or_default()
}

/// The external specifiers of a module's code, with where each sits in `code` (relative and root ones only when `all`).
pub(super) fn module_specifiers(code: &str, all: bool) -> Vec<(usize, usize, String)> {
    MODULE_SPEC
        .captures_iter(code)
        .filter_map(|c| c.get(1).or_else(|| c.get(2)))
        .filter(|m| is_external(m.as_str()) || (all && m.as_str().starts_with(['.', '/'])))
        .map(|m| (m.start(), m.end(), m.as_str().to_string()))
        .collect()
}

/// Every file reference in `text`: `src`/`href`/`poster` of any tag but `<a>`, CSS `url()` and `@import`, and the
/// external URLs an inline module script imports or an import map names.
pub(super) fn scan(text: &str) -> Vec<Ref> {
    let mut out = Vec::new();
    for tag in TAG.captures_iter(text) {
        let (Some(whole), Some(name), Some(attrs)) = (tag.get(0), tag.get(1), tag.get(2)) else { continue };
        let name = name.as_str().to_ascii_lowercase();
        if name == "a" {
            continue;
        }
        let module = name == "script" && type_of(attrs.as_str()) == "module";
        for a in ATTR.captures_iter(attrs.as_str()) {
            let Some(v) = a.get(1).or_else(|| a.get(2)) else { continue };
            let start = attrs.start() + v.start();
            let script = (name == "script").then_some((whole.start(), whole.end()));
            out.push(Ref { start, end: attrs.start() + v.end(), url: v.as_str().to_string(), script, module });
        }
    }
    for c in CSS_URL.captures_iter(text) {
        if let Some(v) = (1..=5).find_map(|i| c.get(i)) {
            out.push(Ref { start: v.start(), end: v.end(), url: v.as_str().to_string(), script: None, module: false });
        }
    }
    for c in SCRIPT_ELEMENT.captures_iter(text) {
        let (Some(attrs), Some(body)) = (c.get(1), c.get(2)) else { continue };
        let found = match type_of(attrs.as_str()).as_str() {
            "module" => module_specifiers(body.as_str(), false),
            // an import map's values; a prefix mapping (ending in `/`) names a folder, not a file
            "importmap" => JSON_URL
                .captures_iter(body.as_str())
                .filter_map(|j| j.get(1))
                .filter(|m| !m.as_str().ends_with('/'))
                .map(|m| (m.start(), m.end(), m.as_str().to_string()))
                .collect(),
            _ => Vec::new(),
        };
        for (start, end, url) in found {
            out.push(Ref { start: body.start() + start, end: body.start() + end, url, script: None, module: true });
        }
    }
    out.sort_by_key(|r| r.start);
    // a url() inside a tag's attribute (style="…") is seen twice only if a pattern overlaps: keep the first
    out.dedup_by_key(|r| r.start);
    out
}

/// Whether a project file is JavaScript a scene loads as an ES module (`shared/*.js`, `shared/*.mjs`): its `import`s are
/// fixed like an inline module script's, so `import * as THREE from "https://esm.sh/three"` in a shared helper is pinned at
/// save instead of failing the stills with `E_UNDECLARED_READ` (Gemini CLI feedback, 2026-12-20).
pub(super) fn is_module_file(path: &str) -> bool {
    path.starts_with("shared/") && (path.ends_with(".js") || path.ends_with(".mjs"))
}

/// The references of a file: a module file's external imports, or every reference of a scene or stylesheet ([`scan`]).
pub(super) fn scan_file(path: &str, text: &str) -> Vec<Ref> {
    if !is_module_file(path) {
        return scan(text);
    }
    module_specifiers(&blank_comments(text), false)
        .into_iter()
        .map(|(start, end, url)| Ref { start, end, url, script: None, module: true })
        .collect()
}

/// JavaScript with its `//` and `/* */` comments turned into spaces, byte for byte (offsets stay valid): an import
/// commented out is neither fetched nor rewritten. Quotes and template literals are skipped over, so `"http://x"`
/// stays; a regex literal holding `//` can blank the rest of its line, which only hides imports on that line.
fn blank_comments(code: &str) -> String {
    let mut b = code.as_bytes().to_vec();
    let mut i = 0;
    let mut quote: Option<u8> = None;
    while i < b.len() {
        let c = b[i];
        if let Some(q) = quote {
            if c == b'\\' {
                i += 2;
                continue;
            }
            if c == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match (c, b.get(i + 1).copied()) {
            (b'"' | b'\'' | b'`', _) => quote = Some(c),
            (b'/', Some(b'/')) => {
                while i < b.len() && b[i] != b'\n' {
                    b[i] = b' ';
                    i += 1;
                }
                continue;
            }
            (b'/', Some(b'*')) => {
                let end = code[i + 2..].find("*/").map_or(b.len(), |e| i + 2 + e + 2);
                for x in &mut b[i..end] {
                    if *x != b'\n' {
                        *x = b' ';
                    }
                }
                i = end;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    String::from_utf8(b).unwrap_or_else(|_| code.to_string())
}

/// Whether the URL is on the network (`http:`, `https:` or protocol-relative).
pub(super) fn is_external(url: &str) -> bool {
    let u = url.trim();
    u.starts_with("http://") || u.starts_with("https://") || u.starts_with("//")
}

/// The URL as one to fetch (a protocol-relative one is https).
pub(super) fn absolute(url: &str) -> String {
    let u = url.trim();
    if u.starts_with("//") { format!("https:{u}") } else { u.to_string() }
}

/// The pinned library a script URL names, by its file name.
fn library_of(url: &str) -> Option<usize> {
    let path = url.split(['?', '#']).next().unwrap_or_default().to_ascii_lowercase();
    let name = path.rsplit('/').next().unwrap_or_default();
    let is = |names: &[&str]| names.contains(&name);
    if is(&["gsap.min.js", "gsap.js", "gsap.umd.js", "gsap.umd.min.js"]) {
        Some(0)
    } else if name.starts_with("three") && name.ends_with(".js") {
        Some(1)
    } else if name.starts_with("lottie") && name.ends_with(".js") {
        Some(2)
    } else if is(&["d3.min.js", "d3.js", "d3.v7.min.js", "d3.v7.js"]) {
        Some(3)
    } else {
        None
    }
}

/// The pinned library a file path or URL names by its file name: (`libraries` entry, the `/_lib/` file).
pub(crate) fn pinned_library(path: &str) -> Option<(&'static str, &'static str)> {
    library_of(path).map(|i| (LIBS[i].1, LIBS[i].2))
}

/// Whether a script URL is one the pinned libraries replace (these are never downloaded).
pub(super) fn is_library_script(url: &str) -> bool {
    library_of(url).is_some()
}

/// Whether a module import names three.js, which the pinned module build replaces (it is never downloaded).
pub(super) fn is_library_module(url: &str) -> bool {
    if library_of(url) == Some(1) {
        return true;
    }
    // the bare package on a CDN: `https://esm.sh/three`, `https://unpkg.com/three@0.170.0`,
    // `https://cdn.jsdelivr.net/npm/three@0.170.0/+esm` (a file under it, as an addon, is not three itself)
    if !is_external(url) {
        return false;
    }
    let path = url.split(['?', '#']).next().unwrap_or_default().to_ascii_lowercase();
    let mut segments = path.trim_end_matches('/').rsplit('/');
    let last = match segments.next().unwrap_or_default() {
        "+esm" => segments.next().unwrap_or_default(),
        s => s,
    };
    last == "three" || last.strip_prefix("three@").is_some_and(|v| !v.is_empty())
}

/// `dir/rel` with `.` and `..` resolved, or none when it leaves the project.
fn join(dir: &str, rel: &str) -> Option<String> {
    let mut parts: Vec<&str> = if dir.is_empty() { Vec::new() } else { dir.split('/').collect() };
    for seg in rel.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    Some(parts.join("/"))
}

/// What one save's normalizing did, for the reply.
#[derive(Debug, Default)]
pub(super) struct Done {
    libraries: BTreeSet<&'static str>,
    scenes_with_libraries: BTreeSet<String>,
    /// declared libraries removed: another version of a known library that no file loads
    dropped: BTreeSet<String>,
    external: BTreeSet<String>,
    relative: usize,
    fonts: BTreeSet<String>,
}

impl Done {
    /// One note per kind of change (none when nothing was changed).
    pub(super) fn notes(&self) -> Vec<super::Note> {
        use super::Note;
        let mut out = Vec::new();
        if !self.libraries.is_empty() {
            out.push(Note {
                code: "W_NORMALIZED_LIBRARIES",
                message: format!(
                    "libraries {} loaded from /_lib/ and declared in mosio.json ({} scene(s))",
                    self.libraries.iter().copied().collect::<Vec<_>>().join(", "),
                    self.scenes_with_libraries.len()
                ),
                fix: "nothing to do: scenes load the pinned copy of a known library; keep the changed files",
            });
        }
        if !self.dropped.is_empty() {
            out.push(Note {
                code: "W_NORMALIZED_LIBRARIES",
                message: format!(
                    "removed {} from mosio.json libraries: no scene loads that version, and only the pinned one is installed",
                    self.dropped.iter().cloned().collect::<Vec<_>>().join(", ")
                ),
                fix: "nothing to do: scenes load the pinned copy from /_lib/",
            });
        }
        if !self.external.is_empty() {
            out.push(Note {
                code: "W_NORMALIZED_DOWNLOADED",
                message: format!(
                    "{} external file(s) (scripts, ES modules and what they import, stylesheets, fonts, images) downloaded into assets/ext/, pinned by SHA-256 in {} and declared; scenes load the local copy",
                    self.external.len(),
                    super::PINS
                ),
                fix: "nothing to do: any library from any CDN works this way; a render has no network, so the files are kept in the project (keep assets/ext)",
            });
        }
        if !self.fonts.is_empty() {
            out.push(Note {
                code: "W_NORMALIZED_FONTS",
                message: format!("{} font file(s) the video named but did not have fetched from Google Fonts", self.fonts.len()),
                fix: "put the real font files under assets/ if these are not the fonts you meant",
            });
        }
        if self.relative > 0 {
            out.push(Note {
                code: "W_NORMALIZED_PATHS",
                message: format!("{} relative path(s) made root-absolute", self.relative),
                fix: "nothing to do: pages are served from the project root, so /assets/x.png is the stable spelling",
            });
        }
        out
    }
}

/// Fixes one scene or stylesheet text; `dir` is its folder, `exists` tells whether a project file is there.
fn fix_text(text: &str, dir: &str, exists: &dyn Fn(&str) -> bool, fetched: &Fetched, scene: bool, done: &mut Done, path: &str) -> String {
    let mut out = text.to_string();
    let refs = scan_file(path, text);
    // the first tag of each library stays; later ones are dropped
    let mut first: HashMap<usize, usize> = HashMap::new();
    for r in refs.iter().filter(|r| r.script.is_some()) {
        if let Some(lib) = library_of(r.url.trim()) {
            first.entry(lib).or_insert(r.start);
        }
    }
    // from the end, so the offsets of the earlier references stay valid
    for r in refs.into_iter().rev() {
        let url = r.url.trim();
        if let Some((tag_start, tag_end)) = r.script
            && let Some(lib) = library_of(url)
        {
            let (_, entry, file) = LIBS[lib];
            done.libraries.insert(entry);
            done.scenes_with_libraries.insert(path.to_string());
            if first.get(&lib) != Some(&r.start) {
                let after = &out[tag_end..];
                if let Some(close) = after.find("</script>")
                    && after[..close].trim().is_empty()
                {
                    out.replace_range(tag_start..tag_end + close + "</script>".len(), "");
                    continue;
                }
            }
            if url != file {
                out.replace_range(r.start..r.end, file);
            }
            continue;
        }
        if r.module && r.script.is_none() && is_library_module(url) {
            let (_, entry, file) = LIBS[1];
            done.libraries.insert(entry);
            done.scenes_with_libraries.insert(path.to_string());
            out.replace_range(r.start..r.end, file);
            continue;
        }
        let new = if is_external(url) {
            fetched.paths.get(&absolute(url)).map(|p| format!("/{p}"))
        } else if url.is_empty() || url.starts_with(['/', '#']) || url.contains(':') {
            None
        } else {
            let bare = url.split(['?', '#']).next().unwrap_or_default();
            let hit = join(dir, bare).filter(|p| exists(p)).or_else(|| join("", bare).filter(|p| exists(p)));
            match hit {
                Some(p) => {
                    done.relative += 1;
                    Some(format!("/{p}"))
                }
                // a font file the video names but lacks: the copy fetched from Google Fonts, when there is one
                None => bare.rsplit('/').next().and_then(|n| fetched.fonts.get(&n.to_ascii_lowercase())).map(|p| {
                    done.fonts.insert(p.clone());
                    format!("/{p}")
                }),
            }
        };
        if let Some(new) = new {
            if is_external(url) {
                done.external.insert(new.clone());
            }
            out.replace_range(r.start..r.end, &new);
        }
    }
    if is_module_file(path) {
        return out;
    }
    if scene {
        out = load_missing(out, done, path);
    }
    three_as_module(out)
}

/// The type later inline scripts get while they wait for three.js (a type the browser does not run).
const AFTER_THREE: &str = "text/x-mosio-after-three";

#[expect(clippy::expect_used, reason = "constant patterns, proven by the tests")]
static CLASSIC_THREE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<script\b([^>]*)\bsrc\s*=\s*["']/_lib/three@0\.187\.0/build/three\.module\.js["']([^>]*)>\s*</script>"#)
        .expect("three pattern")
});
#[expect(clippy::expect_used, reason = "constant patterns, proven by the tests")]
static SCRIPT_OPEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)<script\b([^>]*)>"#).expect("script pattern"));
#[expect(clippy::expect_used, reason = "constant patterns, proven by the tests")]
static TYPE_ATTR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?is)\btype\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#).expect("type pattern"));

/// three.js r160+ ships only an ES module, so a classic `<script src=".../three.module.js">` (the old `three.min.js`
/// habit, rewritten to the pinned file) stops the scene with `SyntaxError: Cannot use import statement outside a
/// module`. The tag becomes a module that imports it and sets the global `THREE` the scene's code expects; the scene's
/// later inline classic scripts wait for it (they would run before any module) and then run in order, still classic
/// (globals shared between them, as written). A scene that already imports three as a module is left alone.
fn three_as_module(text: String) -> String {
    let Some(tag) = CLASSIC_THREE.captures(&text) else { return text };
    let attrs = format!("{} {}", tag.get(1).map_or("", |m| m.as_str()), tag.get(2).map_or("", |m| m.as_str()));
    if TYPE_ATTR.captures(&attrs).and_then(|t| (1..=3).find_map(|i| t.get(i))).is_some_and(|t| t.as_str().eq_ignore_ascii_case("module")) {
        return text;
    }
    let Some(whole) = tag.get(0) else { return text };
    let (start, end) = (whole.start(), whole.end());
    let shim = format!(
        "<script type=\"module\">import * as THREE from \"/_lib/three@0.187.0/build/three.module.js\";\nwindow.THREE = THREE;\nfor (const s of document.querySelectorAll('script[type=\"{AFTER_THREE}\"]')) {{ const n = document.createElement(\"script\"); n.text = s.text; s.replaceWith(n); }}</script>"
    );
    let mut rest = String::with_capacity(text.len() - end);
    let mut last = end;
    for open in SCRIPT_OPEN.captures_iter(&text[end..]) {
        let (Some(o), Some(a)) = (open.get(0), open.get(1)) else { continue };
        let a = a.as_str();
        let kind = TYPE_ATTR.captures(a).and_then(|t| (1..=3).find_map(|i| t.get(i))).map(|t| t.as_str().to_ascii_lowercase());
        let classic = kind.as_deref().is_none_or(|k| matches!(k, "" | "text/javascript" | "application/javascript"));
        if !classic || a.to_ascii_lowercase().contains("src") {
            continue;
        }
        let at = end + o.start();
        rest.push_str(&text[last..at]);
        let kept = TYPE_ATTR.replace(a, "");
        rest.push_str(&format!("<script type=\"{AFTER_THREE}\"{}>", kept.trim_end()));
        last = end + o.end();
    }
    rest.push_str(&text[last..]);
    format!("{}{shim}{rest}", &text[..start])
}

/// A scene that uses GSAP, d3 or lottie without loading it gets the script tag before its first script.
fn load_missing(mut text: String, done: &mut Done, path: &str) -> String {
    for (i, uses) in [(0usize, &*USES_GSAP), (3, &*USES_D3), (2, &*USES_LOTTIE)] {
        let (_, entry, file) = LIBS[i];
        if text.contains(file) || !uses.is_match(&text) {
            continue;
        }
        let tag = format!("<script src=\"{file}\"></script>\n");
        let at = text.to_ascii_lowercase().find("<script").or_else(|| text.to_ascii_lowercase().find("</body>")).unwrap_or(text.len());
        text.insert_str(at, &tag);
        done.libraries.insert(entry);
        done.scenes_with_libraries.insert(path.to_string());
    }
    text
}

/// A `libraries` entry of a known library at a version other than the pinned one (`three@0.160.0`), which this engine
/// does not carry.
fn other_version(entry: &str) -> bool {
    let name = entry.rsplit_once('@').map_or(entry, |(n, _)| n);
    LIBS.iter().any(|(_, pinned, _)| pinned.rsplit_once('@').is_some_and(|(n, _)| n == name) && *pinned != entry)
}

/// The manifest's `libraries` and `assets` brought up to what the files load and read. A known library declared at
/// another version that no file loads any more is dropped (`dropped`): a scene moved to the pinned copy and the old
/// entry stayed, and left there it failed every inspection and render with E_LIBRARY_MISSING (13 Dec 2026).
fn declare(
    manifest: &mut Value,
    libs: &BTreeSet<&'static str>,
    assets: &[String],
    shared: &[String],
    loaded: impl Fn(&str) -> bool,
    dropped: &mut BTreeSet<String>,
) -> bool {
    let before = manifest.clone();
    // `get_mut`, not `manifest["libraries"]`: indexing a missing key mutably would write `"libraries": null`
    if let Some(list) = manifest.get_mut("libraries").and_then(Value::as_array_mut) {
        list.retain(|x| {
            let stale = x.as_str().is_some_and(|e| other_version(e) && !loaded(e));
            if stale {
                dropped.extend(x.as_str().map(str::to_string));
            }
            !stale
        });
    }
    let list = |v: &mut Value, key: &str, add: Vec<String>| {
        let mut all: Vec<String> = v[key].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect();
        for a in add {
            if !all.contains(&a) {
                all.push(a);
            }
        }
        if !all.is_empty() {
            v[key] = json!(all);
        }
    };
    list(manifest, "libraries", libs.iter().map(|s| (*s).to_string()).collect());
    list(manifest, "assets", assets.to_vec());
    list(manifest, "shared", shared.to_vec());
    *manifest != before
}

/// A licence or readme kept beside the assets: nothing a scene reads, so it is not declared (and not listed as one).
fn is_document(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    path == super::PINS || name.ends_with(".txt") || name.ends_with(".md") || name.contains("license") || name.contains("licence")
}

/// Normalizes the project's files. Returns them, the fetched files added, and what was done.
pub(super) fn normalize(mut files: Files, fetched: &Fetched) -> (Files, Done) {
    let mut done = Done::default();
    let Some(mut manifest) =
        files.iter().find(|(p, _)| p == "mosio.json").and_then(|(_, d)| serde_json::from_slice::<Value>(d).ok()).filter(Value::is_object)
    else {
        return (files, done);
    };
    for (path, data) in &fetched.files {
        match files.iter_mut().find(|(p, _)| p == path) {
            Some(slot) => slot.1 = data.clone(),
            None => files.push((path.clone(), data.clone())),
        }
    }
    let names: BTreeSet<String> = files.iter().map(|(p, _)| p.clone()).collect();
    let exists = |p: &str| names.contains(p);
    let scenes: BTreeSet<String> =
        manifest["scenes"].as_array().into_iter().flatten().filter_map(|s| s["src"].as_str().map(str::to_string)).collect();
    for (path, data) in &mut files {
        let is_scene = scenes.contains(path.as_str());
        let is_shared = path.starts_with("shared/") && (path.ends_with(".css") || path.ends_with(".html") || is_module_file(path));
        if !is_scene && !is_shared {
            continue;
        }
        let Ok(text) = std::str::from_utf8(data) else { continue };
        let dir = path.rsplit_once('/').map_or("", |(d, _)| d);
        let fixed = fix_text(text, dir, &exists, fetched, is_scene, &mut done, path);
        if fixed != text {
            *data = fixed.into_bytes();
        }
    }
    for (path, data) in &fetched.font_files {
        if done.fonts.contains(path) && !files.iter().any(|(p, _)| p == path) {
            files.push((path.clone(), data.clone()));
        }
    }
    // every file under assets/ and data/ the project holds is declared in "assets", and every file under shared/ in "shared",
    // so the check, the preview and the render agree on what a scene may read (sorted: the same files, the same manifest)
    let under = |dirs: &[&str]| -> Vec<String> {
        files
            .iter()
            .map(|(p, _)| p.clone())
            .filter(|p| dirs.iter().any(|d| p.starts_with(d)) && !is_document(p))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    };
    let (ext, shared) = (under(&["assets/", "data/"]), under(&["shared/"]));
    let loaded = |entry: &str| {
        let at = format!("/_lib/{entry}/");
        files.iter().any(|(_, d)| std::str::from_utf8(d).is_ok_and(|t| t.contains(&at)))
    };
    let mut dropped = BTreeSet::new();
    let changed = declare(&mut manifest, &done.libraries, &ext, &shared, loaded, &mut dropped);
    done.dropped = dropped;
    if changed
        && let Ok(mut text) = serde_json::to_string_pretty(&manifest)
        && let Some(slot) = files.iter_mut().find(|(p, _)| p == "mosio.json")
    {
        text.push('\n');
        slot.1 = text.into_bytes();
    }
    (files, done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_version_of_a_known_library_that_no_scene_loads_is_dropped() {
        let manifest = r#"{"mosio":1,"libraries":["gsap@3.15.1","three@0.160.0","three@0.187.0","mosio-three@0.1.0"],"scenes":[{"id":"a","src":"scenes/a.html","frames":30}]}"#;
        let scene = r#"<script src="/_lib/gsap@3.15.1/gsap.min.js"></script><script type="module">import * as T from "/_lib/three@0.187.0/build/three.module.js"</script>"#;
        let files: Files = vec![("mosio.json".into(), manifest.into()), ("scenes/a.html".into(), scene.into())];
        let (out, done) = normalize(files, &Fetched::default());
        let m: Value = serde_json::from_slice(&out.iter().find(|(p, _)| p == "mosio.json").unwrap().1).unwrap();
        assert_eq!(m["libraries"], json!(["gsap@3.15.1", "three@0.187.0", "mosio-three@0.1.0"]));
        assert!(done.notes().iter().any(|n| n.message.contains("removed three@0.160.0")));
        // a manifest without libraries gets none written
        let files: Files = vec![("mosio.json".into(), r#"{"mosio":1,"scenes":[]}"#.into())];
        let (out, _) = normalize(files, &Fetched::default());
        assert!(!String::from_utf8_lossy(&out[0].1).contains("libraries"));
    }

    #[test]
    fn a_vendor_gsap_and_a_cdn_gsap_become_the_pinned_one_once() {
        let html = r#"<script src="vendor/gsap.min.js"></script><script src="https://cdnjs.cloudflare.com/ajax/libs/gsap/3.12.5/gsap.min.js"></script><script>gsap.to("a",{})</script>"#;
        let mut done = Done::default();
        let out = fix_text(html, "scenes", &|_| false, &Fetched::default(), true, &mut done, "scenes/a.html");
        assert_eq!(out.matches("/_lib/gsap@3.15.1/gsap.min.js").count(), 1, "{out}");
        assert!(!out.contains("vendor/") && !out.contains("cdnjs"), "{out}");
    }

    #[test]
    fn a_scene_using_gsap_without_loading_it_gets_the_tag() {
        let mut done = Done::default();
        let out = fix_text("<div></div><script>gsap.timeline()</script>", "scenes", &|_| false, &Fetched::default(), true, &mut done, "s");
        assert!(out.starts_with("<div></div><script src=\"/_lib/gsap@3.15.1/gsap.min.js\"></script>"), "{out}");
    }

    #[test]
    fn a_relative_path_to_a_project_file_goes_absolute_and_a_missing_one_stays() {
        let mut done = Done::default();
        let exists = |p: &str| p == "assets/a.png" || p == "vendor/f.woff2";
        let css = r#"<img src="../assets/a.png"><style>@font-face{src:url("vendor/f.woff2")} b{background:url(nope.png)}</style>"#;
        let out = fix_text(css, "scenes", &exists, &Fetched::default(), true, &mut done, "s");
        assert!(
            out.contains(r#"src="/assets/a.png""#) && out.contains(r#"url("/vendor/f.woff2")"#) && out.contains("url(nope.png)"),
            "{out}"
        );
    }

    #[test]
    fn a_pinned_library_from_any_cdn_and_any_version_becomes_the_local_copy() {
        for url in [
            "https://cdn.jsdelivr.net/npm/gsap@3.12.5/dist/gsap.min.js",
            "https://cdn.jsdelivr.net/gh/greensock/GSAP@3.9.1/dist/gsap.js",
            "https://unpkg.com/gsap@3.11.0/dist/gsap.min.js",
            "https://unpkg.com/gsap",
            "https://cdnjs.cloudflare.com/ajax/libs/gsap/3.12.2/gsap.min.js?v=2",
            "//cdnjs.cloudflare.com/ajax/libs/gsap/3.10.4/gsap.min.js",
        ] {
            let html = format!(r#"<script src="{url}"></script><script>gsap.to("a",{{}})</script>"#);
            let mut done = Done::default();
            let out = fix_text(&html, "scenes", &|_| false, &Fetched::default(), true, &mut done, "scenes/a.html");
            // `unpkg.com/gsap` has no file name to recognise: it is the one case that stays a download
            if url == "https://unpkg.com/gsap" {
                continue;
            }
            assert!(
                out.contains(r#"src="/_lib/gsap@3.15.1/gsap.min.js""#) && !out.contains("http") && !out.contains("//cdn"),
                "{url}: {out}"
            );
        }
        let three = r#"<script type="module">import * as T from "https://unpkg.com/three@0.160.0/build/three.module.js"</script>"#;
        let mut done = Done::default();
        let _ = fix_text(three, "scenes", &|_| false, &Fetched::default(), true, &mut done, "s");
    }

    /// Gemini CLI feedback 2026-12-20: `import * as THREE from "https://esm.sh/three@0.170.0"` in `shared/cooker3d.js` saved with
    /// no error and failed the stills with E_UNDECLARED_READ. A shared module file is fixed like an inline module script.
    #[test]
    fn a_shared_module_file_imports_the_pinned_three_and_the_local_copy_of_other_modules() {
        let js = "import * as THREE from \"https://esm.sh/three@0.170.0\";\nimport confetti from \"https://esm.sh/canvas-confetti@1.9.3\";\nimport { a } from \"./util.js\";\nexport const s = new THREE.Scene();\n";
        let mut fetched = Fetched::default();
        fetched.paths.insert(absolute("https://esm.sh/canvas-confetti@1.9.3"), "assets/ext/canvas-confetti-1a2b.js".into());
        let mut done = Done::default();
        let out = fix_text(js, "shared", &|_| false, &fetched, false, &mut done, "shared/cooker3d.js");
        assert!(out.contains("from \"/_lib/three@0.187.0/build/three.module.js\""), "{out}");
        assert!(out.contains("from \"/assets/ext/canvas-confetti-1a2b.js\"") && out.contains("from \"./util.js\""), "{out}");
        assert!(!out.contains("esm.sh/three") && !out.contains("esm.sh/canvas"), "{out}");
        assert!(done.libraries.contains("three@0.187.0"), "{:?}", done.libraries);
        // nothing of a scene's treatment: no script tags added, no three-as-module wrapper
        assert!(!out.contains("<script"), "{out}");
        // the same text as a scene stylesheet path is not read as a module
        assert!(scan_file("shared/base.css", js).iter().all(|r| !r.module));
        assert!(is_module_file("shared/world.mjs") && !is_module_file("scenes/a.js") && !is_module_file("shared/base.css"));
        // a commented-out import is neither fetched nor rewritten; a URL inside a string is not a comment
        let commented = "// import x from \"https://esm.sh/dead@1\";\n/* import y from \"https://esm.sh/gone@2\"; */\nconst u = \"https://a.test/x\";\nimport z from \"https://esm.sh/live@3\";\n";
        let urls: Vec<String> = scan_file("shared/c.js", commented).into_iter().map(|r| r.url).collect();
        assert_eq!(urls, ["https://esm.sh/live@3"]);
        assert_eq!(blank_comments(commented).len(), commented.len());
        // three as a bare package on any CDN is the pinned copy; an addon file under it is not three itself
        for three in ["https://esm.sh/three", "https://unpkg.com/three@0.170.0", "https://cdn.jsdelivr.net/npm/three@0.170.0/+esm"] {
            assert!(is_library_module(three), "{three}");
        }
        assert!(!is_library_module("https://esm.sh/three@0.170.0/examples/jsm/controls/OrbitControls.js"));
        assert!(!is_library_module("https://esm.sh/three-globe") && !is_library_module("./three"));
    }

    #[test]
    fn three_loaded_by_a_classic_script_becomes_a_module_and_the_scene_code_waits_for_it() {
        let html = r#"<script src="https://cdnjs.cloudflare.com/ajax/libs/three.js/r128/three.min.js"></script>
<script src="/_lib/gsap@3.15.1/gsap.min.js"></script>
<script>const scene = new THREE.Scene();</script>
<script type="module">import x from "/a.js";</script>
<script type='text/javascript'>gsap.to(scene, {})</script>"#;
        let mut done = Done::default();
        let out = fix_text(html, "scenes", &|_| false, &Fetched::default(), true, &mut done, "scenes/a.html");
        assert!(out.starts_with(r#"<script type="module">import * as THREE from "/_lib/three@0.187.0/build/three.module.js";"#), "{out}");
        assert!(out.contains("window.THREE = THREE;"), "{out}");
        assert!(out.contains(r#"<script src="/_lib/gsap@3.15.1/gsap.min.js"></script>"#), "an external script is left: {out}");
        assert!(out.contains(r#"<script type="text/x-mosio-after-three">const scene"#), "{out}");
        assert!(out.contains(r#"<script type="text/x-mosio-after-three">gsap.to"#), "{out}");
        assert!(out.contains(r#"<script type="module">import x from "/a.js";</script>"#), "a module is left: {out}");
        assert!(done.libraries.contains("three@0.187.0"));
        // a second fix changes nothing, and a scene that already imports three as a module is left alone
        let mut again = Done::default();
        assert_eq!(fix_text(&out, "scenes", &|_| false, &Fetched::default(), true, &mut again, "scenes/a.html"), out);
        let module = r#"<script type="module" src="/_lib/three@0.187.0/build/three.module.js"></script><script>x()</script>"#;
        assert_eq!(fix_text(module, "scenes", &|_| false, &Fetched::default(), true, &mut again, "s"), module);
    }
}
