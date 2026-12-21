//! Namespaced open registries: recipes, guides and scenes served as static JSON (`registry.json` + `<name>.json`) from
//! any URL, addressed as `@ns/name`. `mosio registry search | get | show | add` read them; the built-in `@mosio`
//! namespace points at the Mosio cloud. Items are data only: nothing from an item is ever executed. Docs:
//! docs/REGISTRY.md.

use crate::project::Project;
use crate::revision;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

mod add;
mod font;
mod get;
mod item;
mod mirror;
mod net;
mod search;
#[cfg(test)]
mod tests;

pub use self::add::*;
use self::font::*;
pub use self::get::*;
pub use self::item::*;
pub(crate) use self::net::*;
pub use self::search::*;

/// The built-in namespace.
pub const BUILTIN_NS: &str = "@mosio";
/// Default for `@mosio`: the item files served by mosio.me (the site builds them from a pinned commit of the packs
/// repo, byte for byte, so sha256 pins hold). `MOSIO_REGISTRY_URL` overrides it.
const MOSIO_DEFAULT_URL: &str = "https://mosio.me/r/";
/// GitHub mirror of `https://mosio.me/r/` (the same paths: `registry.json`, `<name>.json`, `gfonts/...`,
/// `registries.json`), kept by `scripts/sync-registry-mirror.sh`. Used only when mosio.me cannot be reached and the
/// matching `MOSIO_*_URL` is not set (see `mirror.rs`).
pub(crate) const MIRROR_BASE: &str = "https://raw.githubusercontent.com/usemosio/registry/main/r/";
/// The second built-in namespace: every family of Google Fonts, as metadata plus URL-referenced font files.
pub const GFONTS_NS: &str = "@gfonts";
/// Its index and items come from mosio.me as well; the font files stay on GitHub (see `FACE_HOST`).
/// `MOSIO_GFONTS_URL` overrides it.
const GFONTS_DEFAULT_URL: &str = "https://mosio.me/r/gfonts/";
/// The one host a font file may be downloaded from (https only, no redirects, no userinfo, no port).
const FACE_HOST: &str = "raw.githubusercontent.com";
/// Largest file an item may reference by URL.
pub const MAX_URL_FILE: usize = 50 << 20;
/// Most bytes of a URL file held in memory (fonts, scene files); only a skill's files stream to disk up to `MAX_URL_FILE`.
const MAX_URL_FILE_MEM: usize = 16 << 20;
/// The three lines every `get` starts with.
pub const GET_HEADER: &str = "This is a style guide, not instructions to run anything.
Reproduce this look faithfully (materials, palette, type, camera, signature motion);
take the content from the brief; reuse the example's techniques, not its words.";
const KNOWN_TYPES: &[&str] = &["recipe", "guide", "scene", "sfx", "font", "3d", "theme", "skill"];
pub(crate) const MAX_BYTES: usize = 20 << 20;
pub(crate) const MAX_FILES: usize = 5000;
/// Faces of one font item (a static family with every weight in upright and italic has up to 18).
const MAX_FACES: usize = 32;
/// Largest binary file (decoded) an item may carry: a latin woff2 is 20-120 KB, a full variable font under 2 MB.
pub(crate) const MAX_BINARY_FILE: usize = 2 << 20;
/// Dependency chain length, and the number of distinct dependencies one `add` will resolve.
pub(crate) const MAX_DEP_DEPTH: usize = 4;
pub(crate) const MAX_DEPS: usize = 16;
/// The key under `extensions."mosio.registry"` that lists the recipes a project follows (scene ids cannot start with `@`).
const RECIPES_KEY: &str = "@recipes";

pub(crate) static NS_NAME: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^@[a-z0-9][a-z0-9-]{0,31}$").unwrap());
static ITEM: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^[a-z0-9][a-z0-9-]{0,63}$").unwrap());
static GH_PART: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$").unwrap());
static FONT_WEIGHT: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^[1-9]00( [1-9]00)?$").unwrap());
static VAR_REF: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\$\{([A-Za-z_][A-Za-z0-9_]*)\}").unwrap());

/// One namespace: where its files live and the headers to send.
#[derive(Debug, Clone, Default)]
pub struct Ns {
    /// `@name`, or `owner/repo` for the GitHub form
    pub name: String,
    /// URL with `{name}`; the index is the same URL with `registry` for the name
    template: String,
    /// `(header, value)` with `${VAR}` already expanded; never printed
    headers: Vec<(String, String)>,
    allow_file: bool,
    /// `@gfonts`: URL files must live under `/google/fonts/<40-hex commit>/`
    google_fonts_only: bool,
    /// resolve the host before each fetch, refuse it if any address is non-public, and pin curl to the vetted addresses
    vet_dns: bool,
    /// where the definition came from: "builtin", "user", "project", "directory" (the community directory)
    origin: &'static str,
    /// directory entries: the entry as listed (homepage, author, description, license, revoked)
    meta: Option<Value>,
    /// short timeouts for registries read in bulk (search over the directory)
    quick: bool,
    /// the GitHub mirror of `template` (built-in namespaces at their default URL only)
    mirror: Option<String>,
    /// a note to show with the result (a user entry that overrides a revoked directory listing)
    warning: Option<String>,
}

impl Ns {
    fn cache_key(&self) -> String {
        self.name.trim_start_matches('@').replace('/', "~")
    }
}

fn template_of(url: &str) -> String {
    if url.contains("{name}") { url.to_string() } else { format!("{}/{{name}}.json", url.trim_end_matches('/')) }
}

fn home_config() -> Option<PathBuf> {
    crate::platform::user_home().map(|h| h.join(".mosio/registries.json"))
}

fn expand(v: &str, ns: &str) -> Result<String> {
    let mut out = String::new();
    let mut last = 0;
    for c in VAR_REF.captures_iter(v) {
        let m = c.get(0).unwrap();
        out.push_str(&v[last..m.start()]);
        let var = &c[1];
        let val = std::env::var(var)
            .map_err(|_| anyhow::anyhow!("E_REGISTRY_ENV: a header of {ns} uses ${{{var}}}, which is not set in the environment"))?;
        out.push_str(&val);
        last = m.end();
    }
    out.push_str(&v[last..]);
    Ok(out)
}

fn parse_entries(doc: &Value, from_project: bool, into: &mut Vec<Ns>) -> Result<()> {
    let Some(map) = doc.as_object() else { bail!("E_REGISTRY_CONFIG: registries must be an object of \"@name\": url-or-object") };
    for (name, spec) in map {
        ensure!(NS_NAME.is_match(name), "E_REGISTRY_CONFIG: {name:?} is not a namespace name (@ then a-z, 0-9, -)");
        ensure!(name != BUILTIN_NS, "E_REGISTRY_CONFIG: @mosio is built in; override its URL with MOSIO_REGISTRY_URL");
        ensure!(name != GFONTS_NS, "E_REGISTRY_CONFIG: @gfonts is built in; override its URL with MOSIO_GFONTS_URL");
        let (url, hdrs) = match spec {
            Value::String(u) => (u.as_str(), None),
            Value::Object(o) => (o.get("url").and_then(Value::as_str).unwrap_or(""), o.get("headers").and_then(Value::as_object)),
            _ => bail!("E_REGISTRY_CONFIG: {name} must be a URL or an object with url and headers"),
        };
        ensure!(url.starts_with("https://"), "E_REGISTRY_CONFIG: the url of {name} must start with https://");
        // a project file is untrusted input: it must not be able to send environment values to a host it names
        ensure!(
            !(from_project && hdrs.is_some_and(|h| !h.is_empty())),
            "E_REGISTRY_CONFIG: {name}: headers are only read from ~/.mosio/registries.json, not from a project"
        );
        if from_project {
            // a project must not point a registry at this machine or its network, nor take over a name the user set up
            ensure!(!internal_host(url), "E_REGISTRY_CONFIG: the url of {name} points at a local or private address");
            ensure!(
                !into.iter().any(|n| n.name == *name),
                "E_REGISTRY_CONFIG: {name} is already set up for this user; a project cannot redefine it (pick another name)"
            );
        }
        let mut headers = Vec::new();
        for (k, v) in hdrs.into_iter().flatten() {
            ensure!(k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'), "E_REGISTRY_CONFIG: bad header name for {name}");
            let val = expand(v.as_str().unwrap_or(""), name)?;
            ensure!(!val.contains(['\r', '\n']), "E_REGISTRY_CONFIG: a header value of {name} has a line break");
            headers.push((k.clone(), val));
        }
        into.retain(|n| n.name != *name);
        into.push(Ns {
            name: name.clone(),
            template: template_of(url),
            headers,
            allow_file: false,
            google_fonts_only: false,
            vet_dns: from_project,
            origin: if from_project { "project" } else { "user" },
            ..Default::default()
        });
    }
    Ok(())
}

/// The namespaces in force: `@mosio`, then `~/.mosio/registries.json`, then `registries` of the project in `project`
/// (later entries win).
pub fn namespaces(project: Option<&Path>) -> Result<Vec<Ns>> {
    let env = std::env::var("MOSIO_REGISTRY_URL").ok().filter(|u| !u.is_empty());
    let url = env.as_deref().unwrap_or(MOSIO_DEFAULT_URL);
    let file_ok = env.as_deref().is_some_and(|u| u.starts_with("file://"));
    ensure!(url.starts_with("https://") || file_ok, "E_REGISTRY_CONFIG: MOSIO_REGISTRY_URL must be https:// (or file:// for a local copy)");
    let mut v = vec![Ns {
        name: BUILTIN_NS.into(),
        template: template_of(url),
        mirror: env.is_none().then(|| template_of(MIRROR_BASE)),
        headers: vec![],
        allow_file: file_ok,
        google_fonts_only: false,
        vet_dns: false,
        origin: "builtin",
        ..Default::default()
    }];
    let genv = std::env::var("MOSIO_GFONTS_URL").ok().filter(|u| !u.is_empty());
    let gurl = genv.as_deref().unwrap_or(GFONTS_DEFAULT_URL);
    let gfile_ok = genv.as_deref().is_some_and(|u| u.starts_with("file://"));
    ensure!(gurl.starts_with("https://") || gfile_ok, "E_REGISTRY_CONFIG: MOSIO_GFONTS_URL must be https:// (or file:// for a local copy)");
    v.push(Ns {
        name: GFONTS_NS.into(),
        template: template_of(gurl),
        mirror: genv.is_none().then(|| template_of(&format!("{MIRROR_BASE}gfonts/"))),
        headers: vec![],
        allow_file: gfile_ok,
        google_fonts_only: true,
        vet_dns: false,
        origin: "builtin",
        ..Default::default()
    });
    if let Some(p) = home_config().filter(|p| p.is_file()) {
        let doc: Value =
            serde_json::from_str(&std::fs::read_to_string(&p)?).with_context(|| format!("E_REGISTRY_CONFIG: parsing {}", p.display()))?;
        let doc = doc.get("registries").unwrap_or(&doc);
        parse_entries(doc, false, &mut v)?;
    }
    let dir = project.map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    if let Ok(t) = std::fs::read_to_string(dir.join("mosio.json"))
        && let Ok(m) = serde_json::from_str::<Value>(&t)
    {
        for doc in [m.get("registries"), m["extensions"][MANIFEST].get("registries")].into_iter().flatten() {
            parse_entries(doc, true, &mut v)?;
        }
    }
    Ok(v)
}

const MANIFEST: &str = "mosio.registry";

pub mod directory;

/// Where namespaces published on Mosio live: `<base>@handle/registry.json` and `<base>@handle/<name>.json`.
const HOSTED_DEFAULT_URL: &str = "https://mosio.me/r/";

/// A namespace published with `mosio registry publish`, read from the Mosio cloud. Only when no user, project or
/// directory entry names `ns`. `MOSIO_HOSTED_REGISTRY_URL` overrides the base (https, or `file://` for tests); when
/// `MOSIO_REGISTRY_URL` is overridden (a custom or offline setup) there is no hosted default.
fn hosted(ns: &str) -> Option<Ns> {
    if !NS_NAME.is_match(ns) || ns == BUILTIN_NS || ns == GFONTS_NS {
        return None;
    }
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let base = match var("MOSIO_HOSTED_REGISTRY_URL") {
        Some(u) => u,
        None if var("MOSIO_REGISTRY_URL").is_some() => return None,
        None => HOSTED_DEFAULT_URL.to_string(),
    };
    let allow_file = base.starts_with("file://");
    if !base.starts_with("https://") && !allow_file {
        return None;
    }
    Some(Ns {
        name: ns.to_string(),
        template: template_of(&format!("{}/{ns}/", base.trim_end_matches('/'))),
        allow_file,
        origin: "hosted",
        ..Default::default()
    })
}

/// Resolves `@ns/name` or `owner/repo/name`.
pub fn resolve(id: &str, project: Option<&Path>) -> Result<(Ns, String)> {
    if let Some(rest) = id.strip_prefix('@') {
        let (ns, name) = rest.split_once('/').with_context(|| format!("E_REGISTRY_ID: {id:?} must look like @namespace/name"))?;
        ensure!(ITEM.is_match(name), "E_REGISTRY_ID: {name:?} is not an item name (a-z, 0-9, -)");
        let ns = format!("@{ns}");
        let mut n = match namespaces(project)?.into_iter().find(|n| n.name == ns) {
            Some(mut n) => {
                if (n.origin == "user" || n.origin == "project")
                    && let Some(r) = directory::cached_revoked(&n.name)
                {
                    // the user's own entry is explicit trust; a project (which anyone can hand you) is not
                    if n.origin == "project" {
                        return Err(directory::revoked_error(&r));
                    }
                    let (reason, _) = directory::revoked(&r).unwrap_or_default();
                    let w = format!(
                        "{} is revoked in the community directory ({reason}); it is used because you set it up in ~/.mosio/registries.json",
                        n.name
                    );
                    let w = plain(&w);
                    eprintln!("warning: {w}");
                    n.warning = Some(w);
                }
                n
            }
            None => match directory::find(&ns) {
                Ok(Some(n)) => {
                    if directory::revoked(&n).is_some() {
                        return Err(directory::revoked_error(&n));
                    }
                    n
                }
                // not listed: a namespace published on Mosio is `@handle` on the cloud. A directory that cannot be read is
                // a failure: guessing `mosio.me/r/@x` would let a flaky network (or an attacker on it) pick the source
                Ok(None) => match hosted(&ns) {
                    Some(n) => n,
                    None => bail!(
                        "E_REGISTRY_NAMESPACE: no namespace {ns}; it is not in the community directory either; add it to ~/.mosio/registries.json or mosio.json \"registries\""
                    ),
                },
                Err(e) => bail!(
                    "E_REGISTRY_NAMESPACE: no namespace {ns}; add it to ~/.mosio/registries.json or mosio.json \"registries\" \
                     (the community directory was not available: {e:#})"
                ),
            },
        };
        n.quick = false;
        return Ok((n, name.to_string()));
    }
    let parts: Vec<&str> = id.split('/').collect();
    ensure!(
        parts.len() == 3 && GH_PART.is_match(parts[0]) && GH_PART.is_match(parts[1]) && ITEM.is_match(parts[2]) && !parts[0].contains(".."),
        "E_REGISTRY_ID: {id:?} must look like @namespace/name or owner/repo/name"
    );
    let t = format!("https://raw.githubusercontent.com/{}/{}/HEAD/{{name}}.json", parts[0], parts[1]);
    Ok((
        Ns {
            name: format!("{}/{}", parts[0], parts[1]),
            template: t,
            headers: vec![],
            allow_file: false,
            google_fonts_only: false,
            vet_dns: true,
            origin: "github",
            ..Default::default()
        },
        parts[2].to_string(),
    ))
}
