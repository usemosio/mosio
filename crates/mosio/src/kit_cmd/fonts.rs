//! The Kit's fonts, kept in the frozen copy so a local render needs no network (the families Mosio Cloud bundles too:
//! a local project has no copy of them): for each family `assets/kit/fonts/<slug>.css` (the `@font-face` rules, pointing at the files below by root-relative URLs) and
//! `assets/kit/fonts/<slug>/<weight>.woff2` (the latin subset). They come from Google Fonts through the same guarded
//! download `mosio fix` uses, and are recorded in the lock's `fonts` (path relative to `assets/kit`, SHA-256, size). A
//! family already held (its files match the lock) is not downloaded again; when the download fails, the theme keeps
//! importing the font from Google and `apply` warns.

use super::local::{DOC, FILES_DIR, Lock, LockFile, parse, read_doc, read_lock, sha256_hex, write_lock};
use crate::normalize::fetch;
use crate::safefs::Root;
use anyhow::{Result, bail};
use mosio_tools::{kit, tokens};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

/// Where the fonts are, below `assets/kit`.
const DIR: &str = "fonts";
/// Most font files taken for one family (weights 400-900 in the latin subset are at most six).
const MAX_FILES: usize = 12;
/// Most bytes downloaded for one family.
const BUDGET: usize = 8 << 20;
/// Largest stylesheet read back.
const MAX_CSS: u64 = 1 << 20;
/// The only host a font file may come from.
const FILE_HOST: &str = "https://fonts.gstatic.com/";

/// The fonts of a Kit that are in the project.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Local {
    /// family to the root-relative URL of its stylesheet (for [`kit::theme_css_with`])
    pub imports: BTreeMap<String, String>,
    /// the project files (`assets/kit/fonts/...`) of those families, to declare in `mosio.json`
    pub assets: Vec<String>,
}

/// What a download attempt did.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Report {
    /// families brought into the project
    pub downloaded: Vec<String>,
    /// families that could not be, with the reason
    pub failed: Vec<String>,
}

impl Report {
    pub(crate) fn to_json(&self) -> Value {
        json!({ "downloaded": self.downloaded, "failed": self.failed })
    }
}

/// A family as a file name: lower case letters and digits, one `-` between words.
pub(crate) fn slug(family: &str) -> String {
    let mut out = String::new();
    for c in family.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

fn css_name(slug: &str) -> String {
    format!("{DIR}/{slug}.css")
}

fn project_path(rel: &str) -> String {
    format!("{FILES_DIR}/{rel}")
}

/// The theme's external families that the project already holds a stylesheet for.
pub(crate) fn local(root: &Root, core: &kit::Core) -> Result<Local> {
    let mut out = Local::default();
    for fam in kit::theme_fonts(core) {
        let s = slug(&fam);
        let css = project_path(&css_name(&s));
        if s.is_empty() || root.read(Path::new(&css), MAX_CSS)?.is_none() {
            continue;
        }
        out.imports.insert(fam, format!("/{css}"));
        out.assets.push(css);
        for n in root.list(Path::new(&project_path(&format!("{DIR}/{s}"))))? {
            if n.ends_with(".woff2") {
                out.assets.push(project_path(&format!("{DIR}/{s}/{n}")));
            }
        }
    }
    Ok(out)
}

/// Whether the family is in the project: its stylesheet is there, and so is every file the lock lists for it, intact.
fn held(root: &Root, lock: Option<&Lock>, slug: &str) -> Result<bool> {
    if root.read(Path::new(&project_path(&css_name(slug))), MAX_CSS)?.is_none() {
        return Ok(false);
    }
    let (sheet, dir) = (css_name(slug), format!("{DIR}/{slug}/"));
    for f in lock.map(|l| l.fonts.as_slice()).unwrap_or_default() {
        if (f.path == sheet || f.path.starts_with(&dir))
            && !root.read(Path::new(&project_path(&f.path)), f.bytes.saturating_add(1))?.is_some_and(|b| sha256_hex(&b) == f.sha256)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

/// One `@font-face` of Google's stylesheet.
#[derive(Debug, PartialEq, Eq)]
struct Face {
    weight: String,
    unicode_range: Option<String>,
    url: String,
}

fn prop<'a>(body: &'a str, name: &str) -> Option<&'a str> {
    let key = format!("{name}:");
    let (_, rest) = body.split_once(key.as_str())?;
    rest.split_once(';').map(|(v, _)| v.trim())
}

fn face(block: &str) -> Option<Face> {
    let (_, body) = block.split_once("@font-face")?;
    if prop(body, "font-style").is_some_and(|s| s != "normal") {
        return None;
    }
    let weight: String = prop(body, "font-weight").unwrap_or("400").chars().filter(|c| c.is_ascii_digit() || *c == ' ').collect();
    let (_, after) = prop(body, "src")?.split_once("url(")?;
    let (url, _) = after.split_once(')')?;
    let unicode_range = prop(body, "unicode-range")
        .map(|r| r.chars().filter(|c| c.is_ascii_alphanumeric() || " +-?,".contains(*c)).collect::<String>())
        .filter(|r| !r.is_empty());
    Some(Face {
        weight: if weight.trim().is_empty() { "400".into() } else { weight.trim().to_string() },
        unicode_range,
        url: url.trim().trim_matches(['"', '\'']).to_string(),
    })
}

/// The normal-style faces of a Google Fonts stylesheet: the latin subset (its blocks follow a `/* latin */` comment), or
/// every face when the sheet has no such comment.
fn faces_of(css: &str) -> Vec<Face> {
    let blocks: Vec<&str> = css.split("/*").collect();
    let latin: Vec<Face> = blocks.iter().filter(|b| b.trim_start().starts_with("latin */")).filter_map(|b| face(b)).collect();
    if latin.is_empty() { blocks.iter().filter_map(|b| face(b)).collect() } else { latin }
}

/// The files of a family (paths relative to `assets/kit`): its local stylesheet and the woff2 files it names.
fn download(agent: &ureq::Agent, family: &str, slug: &str) -> Result<Vec<(String, Vec<u8>)>> {
    if family.is_empty() || !family.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ') {
        bail!("E_KIT_FONT: {family:?} is not a Google Fonts family name");
    }
    let mut budget = BUDGET;
    let (sheet, _, _) = fetch::get(agent, &tokens::google_font_stylesheet(family), &mut budget)?;
    let faces = faces_of(&String::from_utf8_lossy(&sheet));
    if faces.is_empty() {
        bail!("E_KIT_FONT: Google Fonts has no usable {family} stylesheet");
    }
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    // a variable font names one file for every weight: it is downloaded and stored once
    let mut by_url: BTreeMap<String, String> = BTreeMap::new();
    let mut css = String::new();
    for (i, f) in faces.iter().take(MAX_FILES).enumerate() {
        if !f.url.starts_with(FILE_HOST) {
            bail!("E_KIT_FONT: Google Fonts named a font file outside {FILE_HOST}");
        }
        let name = match by_url.get(&f.url) {
            Some(n) => n.clone(),
            None => {
                let (bytes, _, _) = fetch::get(agent, &f.url, &mut budget)?;
                if !bytes.starts_with(b"wOF2") {
                    bail!("E_KIT_FONT: {} is not a woff2 file", f.url);
                }
                let mut name = format!("{DIR}/{slug}/{}.woff2", f.weight.replace(' ', "-"));
                if files.iter().any(|(p, _)| *p == name) {
                    name = format!("{DIR}/{slug}/{}-{i}.woff2", f.weight.replace(' ', "-"));
                }
                files.push((name.clone(), bytes));
                by_url.insert(f.url.clone(), name.clone());
                name
            }
        };
        let range = f.unicode_range.as_ref().map(|r| format!(" unicode-range: {r};")).unwrap_or_default();
        css.push_str(&format!(
            "@font-face {{ font-family: '{family}'; font-style: normal; font-weight: {}; font-display: swap; src: url(/{}) format('woff2');{range} }}\n",
            f.weight,
            project_path(&name),
        ));
    }
    files.push((css_name(slug), css.into_bytes()));
    Ok(files)
}

/// Brings every external family of the theme that the project does not hold yet into `assets/kit/fonts/`, recording the
/// files in the lock (written again when it changed). A download that fails is reported, not an error, and ends the run
/// (offline, the next family would fail the same way); only a failure to write is an error.
pub(crate) fn bring(root: &Root, core: &kit::Core, lock: &mut Option<Lock>) -> Result<Report> {
    let mut report = Report::default();
    let mut agent: Option<ureq::Agent> = None;
    let mut changed = false;
    for fam in kit::theme_fonts(core) {
        let s = slug(&fam);
        if s.is_empty() || held(root, lock.as_ref(), &s)? {
            continue;
        }
        let agent = agent.get_or_insert_with(fetch::agent);
        let files = match download(agent, &fam, &s) {
            Ok(f) => f,
            Err(e) => {
                report.failed.push(format!("{fam}: {e}"));
                break;
            }
        };
        let mut entries = Vec::new();
        for (path, bytes) in &files {
            root.write_atomic(Path::new(&project_path(path)), bytes, false)?;
            entries.push(LockFile { path: path.clone(), sha256: sha256_hex(bytes), bytes: bytes.len() as u64 });
        }
        if let Some(l) = lock.as_mut() {
            let (sheet, dir) = (css_name(&s), format!("{DIR}/{s}/"));
            l.fonts.retain(|f| f.path != sheet && !f.path.starts_with(&dir));
            l.fonts.extend(entries);
            changed = true;
        }
        report.downloaded.push(fam);
    }
    if changed && let Some(l) = lock.as_ref() {
        write_lock(root, l)?;
    }
    Ok(report)
}

/// [`bring`] for the document in the project and its lock (`mosio kit apply` while online).
pub(crate) fn bring_for_project(root: &Root) -> Result<Report> {
    let Some(text) = read_doc(root)? else { return Ok(Report::default()) };
    let core = parse(&text, DOC)?.core();
    let mut lock = read_lock(root)?;
    bring(root, &core, &mut lock)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHEET: &str = "/* cyrillic */\n@font-face {\n  font-family: 'Lora';\n  font-style: normal;\n  font-weight: 400;\n  src: url(https://fonts.gstatic.com/s/lora/cyr.woff2) format('woff2');\n  unicode-range: U+0301, U+0400-045F;\n}\n/* latin */\n@font-face {\n  font-family: 'Lora';\n  font-style: normal;\n  font-weight: 400;\n  src: url(https://fonts.gstatic.com/s/lora/a.woff2) format('woff2');\n  unicode-range: U+0000-00FF, U+0131;\n}\n/* latin */\n@font-face {\n  font-family: 'Lora';\n  font-style: italic;\n  font-weight: 400;\n  src: url(https://fonts.gstatic.com/s/lora/i.woff2) format('woff2');\n}\n/* latin */\n@font-face {\n  font-family: 'Lora';\n  font-style: normal;\n  font-weight: 700;\n  src: url(https://fonts.gstatic.com/s/lora/b.woff2) format('woff2');\n}\n";

    #[test]
    fn slugs_are_plain_file_names() {
        assert_eq!(slug("Open Sans"), "open-sans");
        assert_eq!(slug("Fira Code 2"), "fira-code-2");
        assert_eq!(slug("  "), "");
    }

    #[test]
    fn the_latin_normal_faces_are_taken() {
        let faces = faces_of(SHEET);
        let got: Vec<(&str, &str)> = faces.iter().map(|f| (f.weight.as_str(), f.url.as_str())).collect();
        assert_eq!(got, [("400", "https://fonts.gstatic.com/s/lora/a.woff2"), ("700", "https://fonts.gstatic.com/s/lora/b.woff2")]);
        assert_eq!(faces.first().and_then(|f| f.unicode_range.as_deref()), Some("U+0000-00FF, U+0131"));
        let plain = "@font-face { font-family: 'X'; font-weight: 300; src: url(https://fonts.gstatic.com/x.woff2); }";
        assert_eq!(faces_of(plain).len(), 1);
    }
}
