//! `mosio registry build` and `mosio registry validate`: the publisher side of namespaced registries. `build` turns a
//! source folder (`registry.source.json` plus `recipes/`, `scenes/`, `guides/`, `fonts/`) into the static files
//! `regns.rs` reads (`registry.json` and one `<name>.json` per item); `validate` checks a built registry (a folder or an
//! https URL) and reports every problem. Items are data only. Docs: docs/REGISTRY.md ("Publish your own registry").

use crate::regns;
use anyhow::{Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

mod build;
mod publish;
mod source;
#[cfg(test)]
mod tests;
mod validate;

pub use self::build::*;
pub(crate) use self::publish::*;
use self::source::*;
pub use self::validate::*;

const SOURCE_FILE: &str = "registry.source.json";
const INDEX_SCHEMA: &str = include_str!("../../../../schemas/registry.json");
const ITEM_SCHEMA: &str = include_str!("../../../../schemas/registry-item.json");
const INDEX_ID: &str = "https://mosio.me/schema/registry.json";
/// Source folder and item type.
const KINDS: &[(&str, &str)] =
    &[("recipes", "mosio:recipe"), ("scenes", "mosio:scene"), ("guides", "mosio:guide"), ("fonts", "mosio:font")];
/// Metadata keys copied from a sidecar or front matter into the item.
const META_KEYS: &[&str] = &[
    "title",
    "description",
    "tags",
    "ratios",
    "version",
    "author",
    "source",
    "registryDependencies",
    "family",
    "faces",
    "category",
    "subsets",
    "variable",
    "variables",
    "demo_values",
    "demo_background",
    "duration",
    "webgl",
    "plugins",
    "use_when",
    "avoid_when",
    "license",
];
const LIST_KEYS: &[&str] = &["tags", "ratios", "registryDependencies", "subsets", "plugins"];
/// In the `registry.json` entry as well (what search reads without opening the item).
const ENTRY_KEYS: &[&str] = &["title", "description", "tags", "ratios", "version", "family", "category", "subsets", "variable"];
const LICENSES: &[&str] = &[
    "MIT",
    "Apache-2.0",
    "ISC",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "0BSD",
    "Unlicense",
    "Zlib",
    "MPL-2.0",
    "BSL-1.0",
    "EPL-2.0",
    "GPL-2.0-only",
    "GPL-2.0-or-later",
    "GPL-3.0-only",
    "GPL-3.0-or-later",
    "LGPL-2.1-only",
    "LGPL-2.1-or-later",
    "LGPL-3.0-only",
    "LGPL-3.0-or-later",
    "AGPL-3.0-only",
    "AGPL-3.0-or-later",
    "CC0-1.0",
    "CC0",
    "CC-BY-3.0",
    "CC-BY-4.0",
    "CC-BY-SA-3.0",
    "CC-BY-SA-4.0",
];
const FONT_LICENSES: &[&str] = &["OFL-1.1"];
const LICENSE_FIX: &str = "set `license` to an SPDX id: an OSI licence (MIT, Apache-2.0, ...), CC0-1.0, CC-BY-4.0 or CC-BY-SA-4.0; a font may use OFL-1.1; NC and ND licences are not accepted";
const BINARY_EXTS: &[&str] =
    &["woff2", "woff", "ttf", "otf", "png", "jpg", "jpeg", "gif", "webp", "mp3", "wav", "ogg", "mp4", "webm", "glb", "bin"];
const CODE_EXTS: &[&str] = &["html", "htm", "js", "mjs", "css", "svg"];

static KEBAB: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^[a-z0-9]+(-[a-z0-9]+)*$").unwrap());
static VERSION: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^[0-9A-Za-z][0-9A-Za-z.+_-]{0,31}$").unwrap());
static NET: LazyLock<Vec<regex::Regex>> = LazyLock::new(|| {
    [
        r#"(?is)<(?:link|image|use|script|iframe|embed|source|video|audio|img|track|object)\b[^>]*?\b(?:xlink:href|href|src|srcset|poster|data)\s*=\s*["']?\s*(?:https?:)?//"#,
        r#"(?i)url\(\s*["']?\s*(?:https?:)?//"#,
        r#"(?i)@import\s+(?:url\(\s*)?["']?\s*(?:https?:)?//"#,
        r#"(?i)\.(?:src|href)\s*=\s*["']\s*(?:https?:)?//"#,
        r#"\b(?:fetch|importScripts|sendBeacon)\s*\("#,
        r#"\bXMLHttpRequest\b|\bnew\s+(?:WebSocket|EventSource)\b|\bimport\s*\(|\bfrom\s+["']https?:"#,
    ]
    .iter()
    .map(|r| regex::Regex::new(r).unwrap())
    .collect()
});

/// One thing wrong with a source or a built registry.
#[derive(Debug, Clone)]
pub struct Problem {
    pub code: String,
    pub at: String,
    pub message: String,
    pub fix: String,
}

fn prob(code: &str, at: impl Into<String>, message: impl Into<String>, fix: &str) -> Problem {
    Problem { code: code.into(), at: at.into(), message: message.into(), fix: fix.into() }
}

impl Problem {
    fn json(&self) -> Value {
        json!({ "code": self.code, "at": self.at, "message": self.message, "fix": self.fix })
    }
}

pub(crate) fn fail(ps: &[Problem]) -> anyhow::Error {
    let first = &ps[0];
    let mut m = format!("{}: {}: {} (fix: {})", first.code, first.at, first.message, first.fix);
    if ps.len() > 1 {
        let rest: Vec<String> = ps[1..].iter().map(|p| format!("{} {}", p.code, p.at)).collect();
        m.push_str(&format!("; {} more: {}", ps.len() - 1, rest.join(", ")));
    }
    anyhow::anyhow!(m)
}

fn sha_hex(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

/// Is every part of an SPDX expression (`A OR B`, `A AND B`) allowed? `None` when it is, else the reason.
fn license_problem(l: &str, font: bool) -> Option<String> {
    for part in l.split(" OR ").flat_map(|x| x.split(" AND ")) {
        let part = part.trim().trim_matches(['(', ')']);
        if part.contains("-NC") || part.contains("-ND") {
            return Some(format!("licence {part:?} forbids commercial use or derivatives"));
        }
        if !LICENSES.contains(&part) && !(font && FONT_LICENSES.contains(&part)) {
            return Some(format!("licence {part:?} is not on the accepted list"));
        }
    }
    None
}

/// The first thing in a file that loads or fetches over the network (script, stylesheet, image, `fetch`, ...); `data:` is fine.
fn network_ref(text: &str) -> Option<String> {
    NET.iter().find_map(|r| r.find(text).map(|m| m.as_str().chars().take(80).collect::<String>().replace('\n', " ")))
}

/// Checks shared by `build` and `validate`: licence policy, author, network fetches and dependencies.
fn check_item_doc(v: &Value, own_ns: &str, names: &BTreeMap<String, String>, out: &mut Vec<Problem>) {
    let name = v["name"].as_str().unwrap_or("?");
    let font = v["type"] == "mosio:font";
    match v["license"].as_str().map(str::trim).filter(|l| !l.is_empty()) {
        None => out.push(prob("E_REGISTRY_BUILD_LICENSE", name, "the item declares no licence", LICENSE_FIX)),
        Some(l) => {
            if let Some(why) = license_problem(l, font) {
                out.push(prob("E_REGISTRY_BUILD_LICENSE", name, why, LICENSE_FIX));
            }
        }
    }
    if !v["author"].as_str().is_some_and(|a| !a.trim().is_empty()) {
        out.push(prob(
            "E_REGISTRY_BUILD_AUTHOR",
            name,
            "the item has no author",
            "set `author` in registry.source.json (the default for every item) or in the item's own metadata",
        ));
    }
    for f in v["files"].as_array().into_iter().flatten() {
        let p = f["path"].as_str().unwrap_or("");
        let ext = p.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        if f["encoding"] != "base64"
            && CODE_EXTS.contains(&ext.as_str())
            && let Some(hit) = f["content"].as_str().and_then(network_ref)
        {
            out.push(prob(
                "E_REGISTRY_BUILD_NETWORK",
                format!("{name}/{p}"),
                format!("the file loads or fetches over the network ({hit:?}); items are data only"),
                "inline the asset (data: URI) or ship it as a file of the item; remove fetch, XHR, remote scripts, styles, fonts and images",
            ));
        }
    }
    for d in v["registryDependencies"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        let Some((ns, dep)) = d.split_once('/') else {
            out.push(prob(
                "E_REGISTRY_BUILD_DEPENDENCY",
                name,
                format!("dependency {d:?} is not @namespace/name"),
                "write dependencies as @namespace/name",
            ));
            continue;
        };
        if ns != own_ns {
            continue; // another namespace: read when the item is added
        }
        match names.get(dep).map(String::as_str) {
            None => out.push(prob(
                "E_REGISTRY_BUILD_DEPENDENCY",
                name,
                format!("dependency {d} is not an item of this registry"),
                "add the item (for example a font under fonts/) or fix the name in registryDependencies",
            )),
            Some("mosio:font") => {}
            Some(t) => out.push(prob(
                "E_REGISTRY_BUILD_DEPENDENCY",
                name,
                format!("dependency {d} is a {t}; only mosio:font items can be dependencies"),
                "depend on a font item",
            )),
        }
    }
}
