//! The community directory: a public list of namespaces (`{"registries": {"@ns": {"url", "homepage", "author", ...,
//! "revoked": null | {"reason", "date"}}}}`), so `mosio add @ns/x` works for a listed namespace without editing
//! `registries.json`. It is read only when a namespace is not already set up by the built-ins, the user or the project (or
//! by `mosio search`), so `@mosio`-only work never waits on the network. Docs: docs/REGISTRY.md (Community directory).

use super::*;
use std::time::{Duration, SystemTime};

/// Served by the platform (preferred) and, until it does, by the public repository.
pub const DEFAULT_URL: &str = "https://mosio.me/r/registries.json";
/// The same file on the GitHub mirror of mosio.me/r/.
fn mirror_url() -> String {
    format!("{MIRROR_BASE}registries.json")
}

pub const FALLBACK_URL: &str = "https://raw.githubusercontent.com/usemosio/mosio-packs/main/directory/registries.json";
/// How long a cached copy is used without asking the network.
const TTL: Duration = Duration::from_secs(24 * 3600);
const MAX_DIR_BYTES: usize = 2 << 20;
const MAX_ENTRIES: usize = 2000;
/// Namespaces the directory can never define.
const RESERVED: &[&str] =
    &["@mosio", "@gfonts", "@local", "@official", "@admin", "@root", "@system", "@registry", "@registries", "@support"];
/// Directory registries one search reads, and how many at a time.
pub const MAX_SEARCHED: usize = 40;
pub const PARALLEL: usize = 6;

pub struct Directory {
    pub entries: Vec<Ns>,
    /// the URL or file it was read from
    pub source: String,
    /// read from an old cache because the network failed
    pub stale: bool,
}

enum Source {
    Off,
    Local(PathBuf),
    Remote(Vec<String>),
}

fn source() -> Result<Source> {
    let Some(v) = std::env::var("MOSIO_REGISTRY_DIRECTORY").ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) else {
        let custom = std::env::var("MOSIO_REGISTRY_URL").is_ok_and(|u| !u.is_empty());
        let mut urls = vec![DEFAULT_URL.to_string()];
        urls.extend((!custom).then(mirror_url));
        urls.push(FALLBACK_URL.into());
        return Ok(Source::Remote(urls));
    };
    Ok(if v == "off" {
        Source::Off
    } else if v.starts_with("https://") {
        Source::Remote(vec![v])
    } else if v.contains("://") && !v.starts_with("file://") {
        bail!("E_REGISTRY_CONFIG: MOSIO_REGISTRY_DIRECTORY must be an https:// URL, a file path or \"off\"")
    } else {
        Source::Local(PathBuf::from(v.strip_prefix("file://").unwrap_or(&v)))
    })
}

fn cache_path(primary: &str) -> PathBuf {
    let h: String = Sha256::digest(primary.as_bytes()).iter().take(6).map(|b| format!("{b:02x}")).collect();
    registry_home().join(format!("directory-{h}.json"))
}

/// Entries of a directory document. A malformed entry, a reserved name, a non-https URL (a `file://` one only when the
/// directory itself is a local file) or a URL naming a local or private address is dropped; the rest are namespaces that
/// are vetted at fetch time like a project's.
fn parse(text: &str, local: bool, source: &str) -> Result<Directory> {
    let doc: Value = serde_json::from_str(text).context("E_REGISTRY_FORMAT: the community directory is not JSON")?;
    let map = doc["registries"].as_object().context("E_REGISTRY_FORMAT: the community directory has no \"registries\" object")?;
    let mut entries = Vec::new();
    for (name, spec) in map.iter().take(MAX_ENTRIES) {
        let Some(url) = spec["url"].as_str() else { continue };
        let file = local && url.starts_with("file://");
        if !NS_NAME.is_match(name) || RESERVED.contains(&name.as_str()) || !spec.is_object() {
            continue;
        }
        if !file && (!url.starts_with("https://") || internal_host(url)) {
            continue;
        }
        entries.push(Ns {
            name: name.clone(),
            template: template_of(url),
            allow_file: file,
            vet_dns: !file,
            origin: "directory",
            meta: Some(spec.clone()),
            ..Default::default()
        });
    }
    Ok(Directory { entries, source: source.to_string(), stale: false })
}

/// Reads the directory: a local file or the cache when it is fresh, else the network (primary URL, then the fallback),
/// else an older cache (`stale`), else an error. `cache_only` never touches the network. `Ok(None)` when switched off or
/// when `cache_only` finds nothing.
pub fn load(cache_only: bool) -> Result<Option<Directory>> {
    let urls = match source()? {
        Source::Off => return Ok(None),
        Source::Local(p) => {
            let b = std::fs::read(&p).with_context(|| format!("E_REGISTRY_OFFLINE: reading the community directory {}", p.display()))?;
            ensure!(b.len() <= MAX_DIR_BYTES, "E_REGISTRY_FORMAT: the community directory is larger than {MAX_DIR_BYTES} bytes");
            let t = String::from_utf8(b).context("E_REGISTRY_FORMAT: the community directory is not UTF-8")?;
            return parse(&t, true, &p.display().to_string()).map(Some);
        }
        Source::Remote(u) => u,
    };
    let cache = cache_path(&urls[0]);
    let cached = std::fs::read_to_string(&cache).ok();
    let age = std::fs::metadata(&cache).and_then(|m| m.modified()).ok().and_then(|t| SystemTime::now().duration_since(t).ok());
    let from_cache = |t: &str, stale: bool| {
        parse(t, false, &urls[0]).map(|mut d| {
            d.stale = stale;
            d
        })
    };
    if let Some(t) = &cached
        && (cache_only || age.is_some_and(|a| a < TTL))
        && let Ok(d) = from_cache(t, cache_only && !age.is_some_and(|a| a < TTL))
    {
        return Ok(Some(d));
    }
    if cache_only {
        return Ok(None);
    }
    let mut last = None;
    for u in &urls {
        // mosio.me is the first of the default list; once it is known to be unreachable the mirror takes over
        let primary = u == DEFAULT_URL && urls.len() > 1;
        if primary && mirror::STATE.on() {
            continue;
        }
        match curl_get(u, "=https", MAX_DIR_BYTES).and_then(|b| String::from_utf8(b).context("E_REGISTRY_FORMAT: not UTF-8")).and_then(
            |t| {
                let mut d = parse(&t, false, u)?;
                d.stale = false;
                Ok((d, t))
            },
        ) {
            Ok((d, t)) => {
                if std::fs::create_dir_all(registry_home()).is_ok()
                    && let Ok(mut f) = tempfile::NamedTempFile::new_in(registry_home())
                {
                    use std::io::Write;
                    if f.write_all(t.as_bytes()).is_ok() {
                        let _ = f.persist(&cache);
                    }
                }
                return Ok(Some(d));
            }
            Err(e) => {
                if primary {
                    match e.downcast_ref::<mirror::Unreachable>() {
                        Some(r) => mirror::STATE.mark(&r.0),
                        None => mirror::STATE.say(&e.to_string()),
                    }
                }
                last = Some(e)
            }
        }
    }
    if let Some(t) = &cached
        && let Ok(d) = from_cache(t, true)
    {
        return Ok(Some(d));
    }
    bail!(
        "E_REGISTRY_OFFLINE: the community directory could not be read and there is no cached copy ({})",
        last.map_or_else(String::new, |e| format!("{e:#}"))
    )
}

/// `Some((reason, date))` when the entry is revoked.
pub fn revoked(ns: &Ns) -> Option<(String, String)> {
    let r = ns.meta.as_ref()?.get("revoked")?;
    r.is_object().then(|| (r["reason"].as_str().unwrap_or("no reason given").to_string(), r["date"].as_str().unwrap_or("").to_string()))
}

/// The listed namespace `name`, reading the directory (network allowed).
pub fn find(name: &str) -> Result<Option<Ns>> {
    Ok(load(false)?.and_then(|d| d.entries.into_iter().find(|n| n.name == name)))
}

/// The directory entry for `name` when it is revoked, from the cached copy only (no network).
pub fn cached_revoked(name: &str) -> Option<Ns> {
    load(true).ok().flatten()?.entries.into_iter().find(|n| n.name == name && revoked(n).is_some())
}

pub fn revoked_error(n: &Ns) -> anyhow::Error {
    let (reason, date) = revoked(n).unwrap_or_default();
    let url = n.template.replace("/{name}.json", "");
    anyhow::anyhow!(
        "E_REGISTRY_REVOKED: {} was revoked in the community directory{} ({reason}). Do not add its items. If you trust it anyway, \
         add it yourself to ~/.mosio/registries.json: {{\"registries\": {{\"{}\": \"{url}\"}}}}",
        n.name,
        if date.is_empty() { String::new() } else { format!(" on {date}") },
        n.name
    )
}

/// What a result says about where its namespace came from.
pub fn annotate(ns: &Ns, v: &mut Value) {
    v["source"] = json!(ns.origin);
    if let Some(m) = &ns.meta {
        v["registry"] = json!({ "namespace": ns.name, "homepage": m["homepage"], "author": m["author"], "description": m["description"],
                                "license": m["license"] });
    }
    if let Some(w) = &ns.warning {
        v["warnings"] = json!([w]);
    }
}
