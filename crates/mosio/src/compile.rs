//! Static dependency extraction. For each scene: which project files and optional libraries
//! it reads, which remote URLs it references, and whether it is `opaque` (its reads cannot be listed
//! statically: dynamic import, eval, computed fetch, ...). Opaque scenes are keyed on every project
//! input, so any edit invalidates them (safe over-invalidation).

use crate::project::{Issue, Project, Scene};
use anyhow::{Context, Result};
use regex::Regex;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

#[derive(Debug, Clone, Serialize)]
pub struct SceneDeps {
    pub scene: String,
    pub doc: String,
    /// project-relative files the scene reads (shared CSS, assets, data), transitively through CSS
    pub reads: BTreeSet<String>,
    /// optional libraries, e.g. "gsap@3.15.1"
    pub libraries: BTreeSet<String>,
    pub remote: BTreeSet<String>,
    pub opaque_reasons: Vec<String>,
    /// referenced but not declared in mosio.json (assets/shared)
    pub undeclared: BTreeSet<String>,
    /// the undeclared reads whose file is not in the project at all (`mosio fix` may be able to supply it)
    pub missing: BTreeSet<String>,
    /// external renderer artifacts the scene shows (`data-mosio-render="<id>"`, docs/3d/RENDER-ARTIFACTS.md)
    pub renders: BTreeSet<String>,
    /// why library code the scene loads (pinned or vendored, [`is_library_file`]) reads what the scan cannot list: the
    /// scene is opaque for caching and the render gate, but the author has nothing to change, so no warning names it
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub library_opaque: Vec<String>,
}

impl SceneDeps {
    pub fn opaque(&self) -> bool {
        !self.opaque_reasons.is_empty() || !self.library_opaque.is_empty()
    }
}

/// Largest script that is still read as the author's own code: anything bigger is a bundled library.
const LIBRARY_BYTES: usize = 256 * 1024;

/// Whether a script is library code the project carries rather than code the author wrote: a file `mosio fix`
/// downloaded and pinned (`assets/ext/`), a vendored copy (a `vendor`, `lib`, `libs`, `third_party` or `node_modules`
/// folder, a `.min.js`, `.umd.js` or `.bundle.js` name) or a script over 256 KiB. Its own strings are not file reads of
/// the project (PixiJS, p5 and Matter hold path-like text such as `assets/${a.src}`), so the scan follows only its
/// imports of files that exist; what it really loads at render time meets the render's gate, which names the URL.
pub fn is_library_file(path: &str, len: usize) -> bool {
    if !(path.ends_with(".js") || path.ends_with(".mjs") || path.ends_with(".cjs")) {
        return false;
    }
    let lower = path.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or_default();
    let dirs: Vec<&str> = lower.split('/').collect();
    let dirs = &dirs[..dirs.len().saturating_sub(1)];
    lower.starts_with("assets/ext/")
        || dirs.iter().any(|d| matches!(*d, "vendor" | "vendors" | "lib" | "libs" | "third_party" | "third-party" | "node_modules"))
        || [".min.js", ".min.mjs", ".umd.js", ".bundle.js", ".production.js"].iter().any(|e| name.ends_with(e))
        || len > LIBRARY_BYTES
}

static ATTR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)\b(?:src|href|poster|srcset)\s*=\s*["']([^"']+)["']"#).unwrap());
static CSS_URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"url\(\s*["']?([^"')\s]+)["']?\s*\)"#).unwrap());
static IMPORT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"@import\s+(?:url\()?\s*["']([^"']+)["']"#).unwrap());
static PATH_LIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"["'`](/(?:assets|data|shared|scenes)/[^"'`?#\s]+)["'`]"#).unwrap());
/// pinned library referenced anywhere (attributes, import maps, module imports): /_lib/three@0.187.0/...
static LIB_LIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"/_lib/([A-Za-z0-9_.-]+@[A-Za-z0-9_.+-]+)/"#).unwrap());
static RENDER_ATTR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"data-mosio-render\s*=\s*["']([A-Za-z0-9_-]+)["']"#).unwrap());
static REMOTE_LIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?:fetch|import)\s*\(\s*["'`]((?:https?:)?//[^"'`]+)["'`]"#).unwrap());
static OPAQUE: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        (r"\beval\s*\(", "eval()"),
        (r"\bnew\s+Function\b", "new Function()"),
        (r#"\bfetch\s*\(\s*[^"'`\s)]"#, "fetch() with a computed URL"),
        (r"\bXMLHttpRequest\b", "XMLHttpRequest"),
        (r"\bWebSocket\b", "WebSocket"),
        (r"\bnew\s+(?:Shared)?Worker\b", "Worker"),
    ]
    .into_iter()
    .map(|(r, why)| (Regex::new(r).unwrap(), why))
    .collect()
});

/// `import(` anywhere in code, and `import(` whose argument is one string literal (string text already blanked by
/// [`scan_js`], a template literal only when it has no `${`): the second kind names one file the scan follows
static DYN_IMPORT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bimport\s*\(").unwrap());
static DYN_IMPORT_LIT_CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\bimport\s*\(\s*(?:"\s*"|'\s*'|`\s*`)\s*[,)]"#).unwrap());
/// the URL of a literal `import("...")` in the raw text, followed like any other reference
static DYN_IMPORT_LIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\bimport\s*\(\s*["'`]([^"'`$\s]+)["'`]\s*[,)]"#).unwrap());
/// a static module import or re-export with a relative or root-absolute specifier: `import x from "./a.js"`,
/// `export { y } from "../b.js"`, `import "./side.js"`, `import j from "./d.json" with { type: "json" }`. Bare specifiers
/// (`"three"`) go through the import map, whose values are read separately.
static STATIC_IMPORT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\b(?:import|export)\b[^;'"`()]*?\bfrom\s*["']([./][^"']*)["']|\bimport\s*["']([./][^"']*)["']"#).unwrap()
});
/// `fetch("literal")`: relative to the page document, not to its module
static FETCH_LIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\bfetch\s*\(\s*["'`]([^"'`$\s]+)["'`]"#).unwrap());
static IMPORT_MAP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?is)<script\b[^>]*\btype\s*=\s*["']importmap["'][^>]*>(.*?)</script>"#).unwrap());

/// Every string value of an import map (`imports` and each `scopes` entry).
fn import_map_urls(html: &str) -> Vec<String> {
    fn walk(v: &serde_json::Value, out: &mut Vec<String>) {
        match v {
            serde_json::Value::String(s) => out.push(s.clone()),
            serde_json::Value::Object(m) => m.values().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for c in IMPORT_MAP.captures_iter(html) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&c[1]) {
            if let Some(i) = v.get("imports") {
                walk(i, &mut out);
            }
            if let Some(sc) = v.get("scopes") {
                walk(sc, &mut out);
            }
        }
    }
    out
}

/// `<receiver>.src = <not a literal>` (or `.href`); `==`/`===` comparisons are not assignments
static PROP_ASSIGN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"([A-Za-z_$][\w$]*)\s*\.\s*(?:src|href)\s*=\s*[^="'`\s]"#).unwrap());
/// an element made or looked up inline and assigned at once: `document.querySelector("img").src = u`, `new Image().src = u`
static PROP_ASSIGN_CHAINED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?:\b(?:createElement(?:NS)?|querySelector|getElementById|closest)\s*\([^()]*\)|\bnew\s+(?:Image|Audio)\s*\([^()]*\))\s*\.\s*(?:src|href)\s*=\s*[^="'`\s]"#,
    )
    .unwrap()
});
/// a variable that holds a DOM element: `const img = document.createElement("img")`, `x = root.querySelector(...)`,
/// `let a = new Image()`
static DOM_VAR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b([A-Za-z_$][\w$]*)\s*=\s*(?:(?:[\w$]+\s*\.\s*)*(?:createElement(?:NS)?|querySelector|getElementById|getElementsBy\w+|closest)\s*\(|new\s+(?:Image|Audio)\b)",
    )
    .unwrap()
});
/// `setAttribute("src", <not a literal>)` (also href, poster, srcset), on code with comments removed but strings kept
static SET_ATTR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\bsetAttribute\s*\(\s*["'](?:src|href|poster|srcset)["']\s*,\s*[^"'`\s]"#).unwrap());

/// A receiver name that reads as a DOM element (`img`, `el`, `heroImage`, `linkEl`, ...): a data object's `.src`
/// field (`item.src = s.src()`) is not a read the page makes, so it does not make the scene opaque.
fn dom_like(name: &str) -> bool {
    const NAMES: &[&str] = &[
        "a", "anchor", "audio", "el", "elem", "element", "embed", "frame", "iframe", "image", "img", "link", "media", "node", "picture",
        "script", "source", "track", "video",
    ];
    const SUFFIXES: &[&str] = &["El", "Elem", "Element", "Img", "Image", "Video", "Audio", "Link", "Node", "Iframe", "Source"];
    NAMES.contains(&name.to_ascii_lowercase().as_str()) || SUFFIXES.iter().any(|s| name.len() > s.len() && name.ends_with(s))
}

/// Reasons a file's code reads something the scan cannot list, beyond the plain patterns in [`OPAQUE`]: a dynamic
/// `import()` whose argument is not one string literal, a computed `src`/`href` assigned to a DOM element (by property
/// or `setAttribute`). `code` has comments and string text blanked, `code_strings` only comments.
fn opaque_dom_and_import(code: &str, code_strings: &str) -> Vec<&'static str> {
    let mut why = Vec::new();
    if DYN_IMPORT.find_iter(code).count() > DYN_IMPORT_LIT_CODE.find_iter(code).count() {
        why.push("dynamic import() with a computed URL");
    }
    let dom_vars: BTreeSet<&str> = DOM_VAR.captures_iter(code).map(|c| c.get(1).unwrap().as_str()).collect();
    let prop = PROP_ASSIGN.captures_iter(code).any(|c| {
        let r = c.get(1).unwrap().as_str();
        dom_vars.contains(r) || dom_like(r)
    });
    if prop || PROP_ASSIGN_CHAINED.is_match(code) || SET_ATTR.is_match(code_strings) {
        why.push("computed src/href assigned to an element");
    }
    why
}

/// Resolve a URL found in `from` (project-relative file) to a project-relative path.
fn resolve(url: &str, from: &str) -> Option<String> {
    let u = url.split(['?', '#']).next().unwrap_or("");
    // `%23id` is `#id` percent-encoded (inside an SVG data URL): a reference within the same document, not a file
    let fragment = url.starts_with('#') || url.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("%23"));
    if u.is_empty() || fragment || u.starts_with("data:") || u.starts_with("blob:") || u.starts_with("about:") {
        return None;
    }
    let joined =
        if let Some(abs) = u.strip_prefix('/') { PathBuf::from(abs) } else { Path::new(from).parent().unwrap_or(Path::new("")).join(u) };
    let mut out: Vec<String> = Vec::new();
    for c in joined.components() {
        match c {
            std::path::Component::Normal(s) => out.push(s.to_string_lossy().into_owned()),
            std::path::Component::ParentDir => {
                out.pop()?;
            }
            _ => {}
        }
    }
    Some(out.join("/"))
}

fn is_remote(u: &str) -> bool {
    u.starts_with("http://") || u.starts_with("https://") || u.starts_with("//")
}

static SCRIPT_BODY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)(<script\b[^>]*>)(.*?)(</script>)").unwrap());

/// Blank JS comments and the text of string and template literals (quotes and `${}` code are kept), so
/// the opaque-scene scan only sees code. A small scanner, not a parser: regex literals are not tracked.
/// With `blank_strings` false the text of string literals is kept (comments are still blanked).
fn scan_js(src: &str, blank_strings: bool) -> String {
    let c: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    // each template literal being scanned remembers the brace depth of its open `${`
    let mut tpl: Vec<usize> = Vec::new();
    let mut depth = 0usize;
    let mut i = 0;
    let mut in_tpl = false;
    while i < c.len() {
        let ch = c[i];
        if in_tpl {
            if ch == '\\' {
                for &k in &c[i..(i + 2).min(c.len())] {
                    out.push(if blank_strings { ' ' } else { k });
                }
                i += 2;
            } else if ch == '`' {
                out.push('`');
                in_tpl = false;
                i += 1;
            } else if ch == '$' && c.get(i + 1) == Some(&'{') {
                out.push_str("${");
                tpl.push(depth);
                depth += 1;
                in_tpl = false;
                i += 2;
            } else {
                out.push(if ch == '\n' || !blank_strings { ch } else { ' ' });
                i += 1;
            }
            continue;
        }
        match ch {
            '/' if c.get(i + 1) == Some(&'/') => {
                while i < c.len() && c[i] != '\n' {
                    out.push(' ');
                    i += 1;
                }
            }
            '/' if c.get(i + 1) == Some(&'*') => {
                out.push_str("  ");
                i += 2;
                while i < c.len() && !(c[i] == '*' && c.get(i + 1) == Some(&'/')) {
                    out.push(if c[i] == '\n' { '\n' } else { ' ' });
                    i += 1;
                }
                if i < c.len() {
                    out.push_str("  ");
                    i += 2;
                }
            }
            '"' | '\'' => {
                out.push(ch);
                i += 1;
                while i < c.len() && c[i] != ch && c[i] != '\n' {
                    let n = if c[i] == '\\' { 2 } else { 1 };
                    for &k in &c[i..(i + n).min(c.len())] {
                        out.push(if blank_strings { ' ' } else { k });
                    }
                    i += n;
                }
                if i < c.len() && c[i] == ch {
                    out.push(ch);
                    i += 1;
                }
            }
            '`' => {
                out.push('`');
                in_tpl = true;
                i += 1;
            }
            '{' => {
                depth += 1;
                out.push('{');
                i += 1;
            }
            '}' => {
                depth = depth.saturating_sub(1);
                out.push('}');
                i += 1;
                if tpl.last() == Some(&depth) {
                    tpl.pop();
                    in_tpl = true;
                }
            }
            _ => {
                out.push(ch);
                i += 1;
            }
        }
    }
    out
}

/// The text the opaque scan looks at: JS files and inline `<script>` bodies with comments and string
/// text blanked; other text unchanged.
fn code_only(file: &str, text: &str) -> String {
    code_view(file, text, true)
}

/// [`code_only`], keeping string text when `blank_strings` is false.
fn code_view(file: &str, text: &str, blank_strings: bool) -> String {
    if file.ends_with(".js") || file.ends_with(".mjs") {
        scan_js(text, blank_strings)
    } else if file.ends_with(".html") {
        SCRIPT_BODY.replace_all(text, |c: &regex::Captures| format!("{}{}{}", &c[1], scan_js(&c[2], blank_strings), &c[3])).into_owned()
    } else {
        text.to_string()
    }
}

pub fn scene_deps(p: &Project, dir: &Path, scene: &Scene) -> Result<SceneDeps> {
    let declared: BTreeSet<&str> = p.assets.iter().chain(p.shared.iter()).map(String::as_str).collect();
    let mut d = SceneDeps {
        scene: scene.id.clone(),
        doc: scene.src.clone(),
        reads: BTreeSet::new(),
        libraries: BTreeSet::new(),
        remote: BTreeSet::new(),
        opaque_reasons: Vec::new(),
        undeclared: BTreeSet::new(),
        missing: BTreeSet::new(),
        renders: BTreeSet::new(),
        library_opaque: Vec::new(),
    };
    let mut queue = vec![scene.src.clone()];
    let mut seen = BTreeSet::new();
    while let Some(file) = queue.pop() {
        if !seen.insert(file.clone()) {
            continue;
        }
        let text = std::fs::read_to_string(dir.join(&file)).with_context(|| format!("reading {file}"))?;
        if file != scene.src && is_library_file(&file, text.len()) {
            library_deps(&mut d, dir, &file, &text, &mut queue);
            continue;
        }
        let is_css = file.ends_with(".css");
        let mut urls: Vec<String> = Vec::new();
        if !is_css {
            urls.extend(
                ATTR.captures_iter(&text)
                    // an inline `data:` URL is the file itself: its base64 holds commas and slashes that are not paths
                    .filter(|c| !c[1].trim_start().get(..5).is_some_and(|p| p.eq_ignore_ascii_case("data:")))
                    .flat_map(|c| c[1].split(',').map(|s| s.trim().split(' ').next().unwrap_or("").to_string()).collect::<Vec<_>>()),
            );
            for c in PATH_LIT.captures_iter(&text) {
                // a template literal with `${...}` names a family of files, not one: it cannot be listed statically, so the
                // scene is opaque (any edit re-renders it) and the runtime gate checks the file actually read
                if c[1].contains("${") {
                    let why = "computed asset URL in a template literal";
                    if !d.opaque_reasons.iter().any(|r| r.ends_with(why)) {
                        d.opaque_reasons.push(format!("{file}: {why}"));
                    }
                } else {
                    urls.push(c[1].to_string());
                }
            }
            for c in LIB_LIT.captures_iter(&text) {
                d.libraries.insert(c[1].to_string());
            }
            for c in RENDER_ATTR.captures_iter(&text) {
                d.renders.insert(c[1].to_string());
            }
            for c in REMOTE_LIT.captures_iter(&text) {
                d.remote.insert(c[1].to_string());
            }
            let code = code_only(&file, &text);
            let found = OPAQUE.iter().filter(|(re, _)| re.is_match(&code)).map(|(_, why)| *why);
            let code_strings = code_view(&file, &text, false);
            let more = opaque_dom_and_import(&code, &code_strings);
            for why in found.chain(more) {
                if !d.opaque_reasons.iter().any(|r| r.ends_with(why)) {
                    d.opaque_reasons.push(format!("{file}: {why}"));
                }
            }
            urls.extend(DYN_IMPORT_LIT.captures_iter(&code_strings).map(|c| c[1].to_string()));
            urls.extend(STATIC_IMPORT.captures_iter(&code_strings).filter_map(|c| c.get(1).or(c.get(2))).map(|m| m.as_str().to_string()));
            let fetched = FETCH_LIT.captures_iter(&code_strings).filter(|c| !is_remote(&c[1]) && !c[1].starts_with("/_lib/"));
            urls.extend(fetched.filter_map(|c| resolve(&c[1], &scene.src)).map(|p| format!("/{p}")));
            urls.extend(import_map_urls(&text).into_iter().filter(|_| file.ends_with(".html")));
        }
        for c in CSS_URL.captures_iter(&text) {
            if computed_css_url(&c[1]) {
                // the file is only known at run time, like a computed fetch: the scene is opaque, not missing a file
                let why = "builds a CSS url() at run time";
                if !d.opaque_reasons.iter().any(|r| r.ends_with(why)) {
                    d.opaque_reasons.push(format!("{file}: {why}"));
                }
            } else {
                urls.push(c[1].to_string());
            }
        }
        urls.extend(IMPORT.captures_iter(&text).map(|c| c[1].to_string()));
        for u in urls {
            if is_remote(&u) {
                d.remote.insert(u);
                continue;
            }
            if let Some(lib) = u.strip_prefix("/_lib/") {
                let name = lib.split('/').next().unwrap_or("");
                if name != crate::server::BUILTIN_LIB {
                    d.libraries.insert(name.to_string());
                }
                continue;
            }
            let Some(path) = resolve(&u, &file) else { continue };
            if path == scene.src {
                continue;
            }
            if (path.ends_with(".css") || path.ends_with(".html") || path.ends_with(".js") || path.ends_with(".mjs"))
                && dir.join(&path).is_file()
            {
                queue.push(path.clone());
            }
            // a glTF/GLB reads its external buffers and images: they are dependencies of the scene too
            if (path.ends_with(".gltf") || path.ends_with(".glb"))
                && let Ok(bytes) = std::fs::read(dir.join(&path))
                && let Ok((json, _, _)) = crate::gltf::parse_container(&bytes)
            {
                for u in crate::gltf::external_uris(&json) {
                    if let Some(dep) = resolve(&u, &path) {
                        if !declared.contains(dep.as_str()) {
                            d.undeclared.insert(dep.clone());
                            if !dir.join(&dep).is_file() {
                                d.missing.insert(dep.clone());
                            }
                        }
                        d.reads.insert(dep);
                    }
                }
            }
            if !declared.contains(path.as_str()) {
                d.undeclared.insert(path.clone());
                if !dir.join(&path).is_file() {
                    d.missing.insert(path.clone());
                }
            }
            d.reads.insert(path);
        }
    }
    Ok(d)
}

/// `"url(" + t + ")"` or `` `url(${src})` `` in script text: a CSS url() put together at run time. What the scan
/// sees between the parentheses is the expression (`+t+`, `${src}`), not a file name.
fn computed_css_url(u: &str) -> bool {
    u.starts_with('+') || u.ends_with('+') || u.contains("${")
}

/// What a library file adds to its scene: the files of the project it imports (followed like the scene's own), and
/// whether it reads what the scan cannot list (the scene is then opaque, without a warning). Nothing it names is an
/// undeclared or missing read: a library's strings are not the author's references.
fn library_deps(d: &mut SceneDeps, dir: &Path, file: &str, text: &str, queue: &mut Vec<String>) {
    let code_strings = scan_js(text, false);
    let imports = STATIC_IMPORT
        .captures_iter(&code_strings)
        .filter_map(|c| c.get(1).or(c.get(2)))
        .map(|m| m.as_str().to_string())
        .chain(DYN_IMPORT_LIT.captures_iter(&code_strings).map(|c| c[1].to_string()));
    for u in imports {
        if let Some(lib) = u.strip_prefix("/_lib/") {
            let name = lib.split('/').next().unwrap_or("");
            if name != crate::server::BUILTIN_LIB {
                d.libraries.insert(name.to_string());
            }
            continue;
        }
        if is_remote(&u) {
            continue;
        }
        let Some(path) = resolve(&u, file) else { continue };
        if dir.join(&path).is_file() {
            queue.push(path.clone());
            d.reads.insert(path);
        }
    }
    let code = scan_js(text, true);
    let found = OPAQUE.iter().filter(|(re, _)| re.is_match(&code)).map(|(_, why)| *why);
    for why in found.chain(opaque_dom_and_import(&code, &code_strings)) {
        let reason = format!("{file}: {why}");
        if !d.library_opaque.contains(&reason) {
            d.library_opaque.push(reason);
        }
    }
}

pub fn all_deps(p: &Project, dir: &Path) -> Result<BTreeMap<String, SceneDeps>> {
    p.scenes.iter().map(|s| Ok((s.id.clone(), scene_deps(p, dir, s)?))).collect()
}

/// A read of a file the project does not have: the file name says what it was meant to be, so the fix says what supplies it.
fn missing_read(scene: &str, path: &str) -> Issue {
    let message = format!("scene '{scene}' reads {path}, which is not in the project (the file does not exist)");
    let name = path.rsplit('/').next().unwrap_or(path);
    let fix = if let Some((entry, file)) = crate::normalize::pinned_library(path) {
        format!(
            "run `mosio fix` (it loads the pinned copy), or list \"{entry}\" in mosio.json \"libraries\" and load {file} instead of {path} in scene '{scene}'"
        )
    } else if [".woff2", ".woff", ".ttf", ".otf"].iter().any(|e| name.to_ascii_lowercase().ends_with(e)) {
        format!(
            "put the font file at {path} and declare it in \"assets\", or run `mosio fix` to download it from Google Fonts (scene '{scene}')"
        )
    } else {
        format!("put the file at {path} and declare it in \"assets\", or remove the reference from scene '{scene}'")
    };
    Issue { code: "E_ASSET_MISSING", message, fix }
}

/// Issues for `mosio check`: undeclared reads, remote URLs, libraries, opaque scenes.
pub fn dep_issues(p: &Project, deps: &BTreeMap<String, SceneDeps>) -> (Vec<Issue>, Vec<Issue>) {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    for d in deps.values() {
        for u in &d.undeclared {
            if d.missing.contains(u) {
                errors.push(missing_read(&d.scene, u));
            } else {
                // the file is in the project: the render serves it (the scan found the read, so the gate allows it), so
                // a missing declaration does not stop the video; `mosio fix` declares it
                warnings.push(Issue {
                    code: "W_UNDECLARED_READ",
                    message: format!("scene '{}' reads {u}, which mosio.json does not declare; the render still serves it", d.scene),
                    fix: format!("run `mosio fix` (every save does) or add \"{u}\" to \"assets\" (\"shared\" for shared/ files)"),
                });
            }
        }
        for u in &d.remote {
            errors.push(Issue {
                code: "E_REMOTE_URL",
                message: format!("scene '{}' references the remote URL {u}; pages have no network", d.scene),
                fix: "download the file into assets/ and reference it as /assets/...".into(),
            });
        }
        for l in &d.libraries {
            if !p.libraries.contains(l) {
                errors.push(Issue {
                    code: "E_UNDECLARED_LIBRARY",
                    message: format!("scene '{}' loads /_lib/{l} but \"libraries\" does not list it", d.scene),
                    fix: format!("add \"{l}\" to \"libraries\""),
                });
            }
        }
        for r in &d.renders {
            if !p.renders.iter().any(|x| &x.id == r) {
                errors.push(Issue {
                    code: "E_UNKNOWN_RENDER",
                    message: format!("scene '{}' shows render '{r}', which \"renders\" does not define", d.scene),
                    fix: format!("add a render source with id \"{r}\" to \"renders\""),
                });
            } else if p.renders.iter().any(|x| &x.id == r && x.output == "exr") {
                errors.push(Issue {
                    code: "E_RENDER_FORMAT",
                    message: format!("scene '{}' shows render '{r}', whose output is EXR; scenes can only show PNG frames", d.scene),
                    fix: "use \"output\": \"png8\" or \"png16\" for renders shown by scenes (EXR is for external compositors)".into(),
                });
            }
        }
        if !d.opaque_reasons.is_empty() {
            warnings.push(Issue {
                code: "W_OPAQUE_SCENE",
                message: format!("scene '{}' is opaque ({}); any project edit re-renders it", d.scene, d.opaque_reasons.join("; ")),
                fix: "use literal URLs and declared assets so Mosio can track exactly what the scene reads".into(),
            });
        }
    }
    (errors, warnings)
}

#[cfg(test)]
mod tests;

/// `data-mosio-id` as an attribute of a real tag (not inside a JS/CSS selector string such as `'[data-mosio-id="x"]'`)
pub static ID_ATTR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"<[a-zA-Z][a-zA-Z0-9-]*\s[^<>]*?\bdata-mosio-id="([^"]+)""#).unwrap());
static TEXT_EL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"<(h1|h2|h3|h4|h5|h6|p|span|div|button|a|li|b|strong|em|label)(\s[^>]*)?>([^<]*[^<\s][^<]*)</"#).unwrap()
});

static RAW_TEXT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<script\b.*?</script\s*>|<style\b.*?</style\s*>|<!--.*?-->").unwrap());

/// `mosio ids`: list semantic IDs per scene, report duplicates and text elements without an ID;
/// with `write`, add `data-mosio-id="<scene>/<tag>-<n>"` to those elements in the source.
pub fn ids(p: &Project, dir: &Path, write: bool) -> Result<serde_json::Value> {
    let mut scenes = Vec::new();
    let mut errors = Vec::new();
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    for s in &p.scenes {
        let path = dir.join(&s.src);
        let mut html = std::fs::read_to_string(&path)?;
        let mut list: Vec<String> = ID_ATTR.captures_iter(&html).map(|c| c[1].to_string()).collect();
        for id in &list {
            if let Some(other) = seen.insert(id.clone(), s.id.clone()) {
                errors.push(serde_json::json!({ "code": "E_DUPLICATE_ID", "id": id, "scenes": [other, s.id] }));
            }
        }
        let mut missing = Vec::new();
        let mut n = 0;
        let mut out = String::new();
        let mut last = 0;
        // markup inside a script, a style or a comment (`el.innerHTML = "<span>x</span>"`) is not an element
        let raw: Vec<(usize, usize)> = RAW_TEXT.find_iter(&html).map(|m| (m.start(), m.end())).collect();
        for c in TEXT_EL.captures_iter(&html) {
            let at = c.get(0).map_or(0, |m| m.start());
            let attrs = c.get(2).map_or("", |m| m.as_str());
            if attrs.contains("data-mosio-id") || raw.iter().any(|&(a, b)| a <= at && at < b) {
                continue;
            }
            n += 1;
            let tag = &c[1];
            let mut id = format!("{}/{}-{}", s.id, tag, n);
            while seen.contains_key(&id) {
                n += 1;
                id = format!("{}/{}-{}", s.id, tag, n);
            }
            missing.push(serde_json::json!({ "tag": tag, "text": c[3].trim(), "suggested_id": id }));
            if write {
                let m = c.get(0).unwrap();
                let insert_at = m.start() + 1 + tag.len();
                out.push_str(&html[last..insert_at]);
                out.push_str(&format!(" data-mosio-id=\"{id}\""));
                last = insert_at;
                seen.insert(id.clone(), s.id.clone());
                list.push(id);
            }
        }
        if write && !missing.is_empty() {
            out.push_str(&html[last..]);
            html = out;
            crate::revision::atomic_write(dir, &path, html.as_bytes())?;
        }
        scenes.push(serde_json::json!({ "scene": s.id, "ids": list, "missing": missing, "written": write && !missing.is_empty() }));
    }
    Ok(serde_json::json!({ "ok": errors.is_empty(), "errors": errors, "scenes": scenes }))
}

#[cfg(test)]
mod fixture_tests {
    use super::*;

    fn w3() -> (Project, PathBuf) {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/w3-promo");
        (Project::load(&dir).unwrap(), dir)
    }

    #[test]
    fn w3_dependencies_are_exact() {
        let (p, dir) = w3();
        let d = all_deps(&p, &dir).unwrap();
        let hook: Vec<&str> = d["hook"].reads.iter().map(String::as_str).collect();
        assert_eq!(
            hook,
            [
                "assets/fonts/Inter-Bold.otf",
                "assets/fonts/Inter-ExtraBold.otf",
                "assets/fonts/Inter-Regular.otf",
                "assets/fonts/InterDisplay-Bold.otf",
                "assets/img/hook-bg.png",
                "shared/brand.css"
            ]
        );
        assert!(d["chart"].reads.contains("data/sales.json"));
        assert!(d["demo"].reads.contains("assets/video/demo.webm"));
        assert_eq!(d["features"].libraries.iter().collect::<Vec<_>>(), ["gsap@3.15.1"]);
        assert!(d.values().all(|s| !s.opaque() && s.undeclared.is_empty() && s.remote.is_empty()));
    }

    #[test]
    fn remote_and_undeclared_reads_are_reported() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/faults/f4-undeclared-fetch");
        let p = Project::load(&dir).unwrap();
        let d = all_deps(&p, &dir).unwrap();
        let (errors, warnings) = dep_issues(&p, &d);
        let codes: BTreeSet<&str> = errors.iter().map(|e| e.code).collect();
        // the remote URL stops the render; the data file is declared (as `mosio fix` does), so it raises nothing
        assert_eq!(codes, BTreeSet::from(["E_REMOTE_URL"]));
        assert!(!warnings.iter().any(|w| w.code == "W_UNDECLARED_READ"), "{warnings:?}");
    }
}
