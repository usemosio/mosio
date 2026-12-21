//! `mosio registry`: the motion registry, searched and added from the CLI.
//!
//! The registry is a pinned, hash-verified pack of ready-made scenes (HTML + GSAP sub-compositions: text effects,
//! transitions, shader backdrops, UI, icons, ...) with a catalogue (id, name, category, tags, licence, source). It is
//! an optional download like the cutout models: `mosio registry fetch` installs it under `$MOSIO_HOME/registry`, pinned
//! by `toolchain.lock.json` (`registry`). `add` turns one item into a scene of a project through the HyperFrames import
//! path (`hyperframes::registry_scene`). Docs: docs/REGISTRY.md.

use crate::project::Project;
use crate::revision;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

const PAGE_SIZE: usize = 40;
const MAX_LIMIT: usize = 100;
/// Most members the pack may hold (the pack has about 1,100).
const MAX_MEMBERS: usize = 4000;
/// Most the item files may add up to once unpacked (about 22 MB today).
const MAX_UNPACKED: u64 = 256 << 20;
const MANIFEST_KEY: &str = "mosio.registry";

static ITEM_ID: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^[a-z0-9][a-z0-9-]{0,63}$").unwrap());
static SCENE_ID: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^[a-z0-9][a-z0-9_-]{0,63}$").unwrap());
static COLOR: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6})$").unwrap());
static PACK_MEMBER: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(
        r"^(?:catalogue\.json|items/[a-z0-9][a-z0-9-]{0,63}\.html|NOTICES/[A-Za-z_.-]{1,32}|fonts/[A-Za-z0-9-]{1,40}\.woff2)$",
    )
    .unwrap()
});

/// The pinned pack entry of toolchain.lock.json.
struct Pin {
    url: String,
    sha256: String,
    catalogue_sha256: String,
    bytes: u64,
    items: u64,
    gsap_plugins: Vec<String>,
    gsap_tarball: String,
    gsap_tarball_sha256: String,
    gsap_version: String,
}

fn sha256_hex(b: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn pin(lock: &Value) -> Result<Pin> {
    let r = &lock["registry"];
    ensure!(r.is_object(), "E_REGISTRY_LOCK: toolchain.lock.json has no registry block");
    let s = |v: &Value, k: &str| -> Result<String> {
        v[k].as_str().map(String::from).with_context(|| format!("E_REGISTRY_LOCK: toolchain.lock.json registry is missing {k:?}"))
    };
    let g = &lock["libraries"]["gsap"];
    let p = Pin {
        url: s(r, "url")?,
        sha256: s(r, "sha256")?,
        catalogue_sha256: s(r, "catalogue_sha256")?,
        bytes: r["bytes"].as_u64().context("E_REGISTRY_LOCK: registry.bytes")?,
        items: r["items"].as_u64().context("E_REGISTRY_LOCK: registry.items")?,
        gsap_plugins: r["gsap_plugins"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .unwrap_or_default(),
        gsap_tarball: s(g, "tarball")?,
        gsap_tarball_sha256: s(g, "tarball_sha256")?,
        gsap_version: s(g, "version")?,
    };
    ensure!(
        is_sha256(&p.sha256) && is_sha256(&p.catalogue_sha256) && is_sha256(&p.gsap_tarball_sha256),
        "E_REGISTRY_LOCK: the registry entry needs sha256 digests"
    );
    ensure!(p.url.starts_with("https://"), "E_REGISTRY_LOCK: the registry url must be https");
    ensure!(p.gsap_plugins.iter().all(|n| n.bytes().all(|b| b.is_ascii_alphanumeric())), "E_REGISTRY_LOCK: bad gsap plugin name");
    Ok(p)
}

fn read_lock(lock_path: &Path) -> Result<Value> {
    serde_json::from_str(&std::fs::read_to_string(lock_path).with_context(|| format!("reading {}", lock_path.display()))?)
        .context("parsing toolchain.lock.json")
}

fn pack_dir(home: &Path, p: &Pin) -> PathBuf {
    home.join("registry").join(&p.sha256[..16])
}

fn plugin_dir(home: &Path, p: &Pin) -> PathBuf {
    home.join("registry").join(format!("gsap@{}", p.gsap_version))
}

fn run_tool(cmd: &mut Command, what: &str) -> Result<std::process::Output> {
    crate::lifecycle::output(cmd, what, crate::lifecycle::global()).with_context(|| format!("E_REGISTRY_FETCH: cannot run {what}"))
}

fn download(url: &str, dest: &Path, max_bytes: u64) -> Result<()> {
    let mut cmd = Command::new("curl");
    cmd.args(["-fsSL", "--proto", "=https", "--tlsv1.2", "--retry", "2", "--connect-timeout", "20", "--max-time", "900"])
        .args(["--max-filesize", &max_bytes.to_string(), "-o"])
        .arg(dest)
        .arg(url);
    let o = run_tool(&mut cmd, "curl")?;
    ensure!(
        o.status.success(),
        "E_REGISTRY_OFFLINE: downloading {url} failed ({}); connect once, or pass --from FILE with the pack",
        String::from_utf8_lossy(&o.stderr).trim()
    );
    Ok(())
}

/// `mosio registry fetch [--from FILE]`: install the pinned pack (and the GSAP plugin files the items load, from the
/// pinned GSAP tarball). Idempotent; a file whose sha256 differs from the lock is never installed.
pub fn fetch(lock_path: &Path, from: Option<&Path>) -> Result<Value> {
    let lock = read_lock(lock_path)?;
    let p = pin(&lock)?;
    let home = crate::cutout::mosio_home(lock_path);
    let dest = pack_dir(&home, &p);
    let mut installed = Vec::new();
    if dest.join("catalogue.json").is_file() {
        // already there: the catalogue must be the pinned one (its hash is in the lock) with the pinned count
        let c = read_catalogue(&dest, &p.catalogue_sha256)?;
        ensure!(
            c["count"].as_u64() == Some(p.items),
            "E_REGISTRY_HASH: the installed pack does not match the lock; remove {} and fetch again",
            dest.display()
        );
    } else {
        let reg = home.join("registry");
        let unwritable = |e: std::io::Error| {
            anyhow::Error::new(e).context(format!("E_REGISTRY_FETCH: cannot write {} (is MOSIO_HOME owned by you?)", reg.display()))
        };
        std::fs::create_dir_all(&reg).map_err(unwritable)?;
        let work = tempfile::Builder::new().prefix(".fetch-").tempdir_in(&reg).map_err(unwritable)?;
        let archive = work.path().join("pack.tar.gz");
        match from {
            Some(f) => {
                std::fs::copy(f, &archive).with_context(|| format!("E_REGISTRY_FETCH: reading {}", f.display()))?;
            }
            None => download(&p.url, &archive, p.bytes.saturating_mul(2).max(1 << 20))?,
        }
        let got = crate::doctor::sha256_file(&archive)?;
        ensure!(got == p.sha256, "E_REGISTRY_HASH: the pack has sha256 {got}, the lock pins {}; nothing was installed", p.sha256);
        // list first: only the members the pack format has, regular files only. Names come from `tar -t` (one per
        // line, never split on whitespace); types from `tar -tv` (first column), which must list the same number.
        let mut ls = Command::new("tar");
        ls.arg("-tzf").arg(&archive);
        let names = run_tool(&mut ls, "tar")?;
        let mut lv = Command::new("tar");
        lv.arg("-tvzf").arg(&archive);
        let types = run_tool(&mut lv, "tar")?;
        ensure!(names.status.success() && types.status.success(), "E_REGISTRY_FETCH: the pack is not a readable archive");
        let (names, types) = (String::from_utf8_lossy(&names.stdout).into_owned(), String::from_utf8_lossy(&types.stdout).into_owned());
        let (n, t): (Vec<&str>, Vec<&str>) = (names.lines().collect(), types.lines().collect());
        ensure!(
            n.len() == t.len() && n.len() <= MAX_MEMBERS,
            "E_REGISTRY_FETCH: the pack has an unexpected member count; nothing was installed"
        );
        for (name, ty) in n.iter().zip(&t) {
            ensure!(
                ty.starts_with('-') && PACK_MEMBER.is_match(name),
                "E_REGISTRY_FETCH: unexpected entry {name:?} in the pack; nothing was installed"
            );
        }
        let out = work.path().join("x");
        std::fs::create_dir(&out)?;
        let mut x = Command::new("tar");
        x.arg("-xzf").arg(&archive).arg("-C").arg(&out).args(["--no-same-owner", "--no-same-permissions"]);
        let o = run_tool(&mut x, "tar")?;
        ensure!(o.status.success(), "E_REGISTRY_FETCH: unpacking failed: {}", String::from_utf8_lossy(&o.stderr).trim());
        let unpacked: u64 = std::fs::read_dir(out.join("items"))?.filter_map(|e| e.ok()?.metadata().ok()).map(|m| m.len()).sum();
        ensure!(unpacked <= MAX_UNPACKED, "E_REGISTRY_FETCH: the pack unpacks to {unpacked} bytes; nothing was installed");
        let c = read_catalogue(&out, &p.catalogue_sha256)?;
        ensure!(c["count"].as_u64() == Some(p.items), "E_REGISTRY_HASH: the pack lists {} items, the lock pins {}", c["count"], p.items);
        std::fs::rename(&out, &dest).context("installing the registry pack")?;
        installed.push("pack");
    }
    let pd = plugin_dir(&home, &p);
    if !p.gsap_plugins.is_empty() && !p.gsap_plugins.iter().all(|n| pd.join(format!("{n}.min.js")).is_file()) {
        let work = tempfile::Builder::new().prefix(".gsap-").tempdir_in(home.join("registry"))?;
        let tgz = work.path().join("gsap.tgz");
        download(&p.gsap_tarball, &tgz, 64 << 20)?;
        let got = crate::doctor::sha256_file(&tgz)?;
        ensure!(
            got == p.gsap_tarball_sha256,
            "E_REGISTRY_HASH: the GSAP tarball has sha256 {got}, the lock pins {}",
            p.gsap_tarball_sha256
        );
        let out = work.path().join("x");
        std::fs::create_dir(&out)?;
        let mut x = Command::new("tar");
        x.arg("-xzf").arg(&tgz).arg("-C").arg(&out);
        for n in &p.gsap_plugins {
            x.arg(format!("package/dist/{n}.min.js"));
        }
        let o = run_tool(&mut x, "tar")?;
        ensure!(
            o.status.success(),
            "E_REGISTRY_FETCH: a GSAP plugin is not in the pinned tarball: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        );
        std::fs::create_dir_all(&pd)?;
        for n in &p.gsap_plugins {
            std::fs::rename(out.join(format!("package/dist/{n}.min.js")), pd.join(format!("{n}.min.js")))?;
        }
        installed.push("gsap-plugins");
    }
    let c = read_catalogue(&dest, &p.catalogue_sha256)?;
    Ok(json!({ "ok": true, "installed": installed, "dir": dest, "items": c["count"], "platform_commit": c["platform_commit"],
               "next": "mosio registry search <words>, then mosio registry add <id> --to <project>" }))
}

fn read_catalogue(dir: &Path, want_sha256: &str) -> Result<Value> {
    let text = std::fs::read_to_string(dir.join("catalogue.json")).context("E_REGISTRY_FETCH: catalogue.json is missing")?;
    let got = sha256_hex(text.as_bytes());
    ensure!(
        got == want_sha256,
        "E_REGISTRY_HASH: catalogue.json has sha256 {got}, the lock pins {want_sha256}; remove {} and run `mosio registry fetch`",
        dir.display()
    );
    let c: Value = serde_json::from_str(&text).context("E_REGISTRY_FETCH: catalogue.json is not JSON")?;
    ensure!(c["schema"] == 1 && c["items"].is_array(), "E_REGISTRY_FETCH: unknown catalogue schema");
    Ok(c)
}

/// What the last automatic download installed, taken once by the command that reports it.
static AUTO_FETCHED: std::sync::Mutex<Option<Value>> = std::sync::Mutex::new(None);

/// `MOSIO_NO_FETCH=1`: no automatic downloads; a missing pack stays `E_REGISTRY_NOT_INSTALLED`.
fn no_fetch() -> bool {
    std::env::var("MOSIO_NO_FETCH").is_ok_and(|v| v == "1")
}

/// What `mosio add` reports when it had to fetch the pack first: `{ what, installed, bytes, items }`; `None` when
/// nothing was downloaded since the last call.
pub fn take_auto_fetched() -> Option<Value> {
    AUTO_FETCHED.lock().ok()?.take()
}

/// Make sure the pinned pack and its GSAP plugin files are installed, downloading them (the same verified,
/// hash-pinned download as `mosio registry fetch`) when they are not. `MOSIO_NO_FETCH=1` keeps the error instead.
pub fn ensure_installed(lock_path: &Path) -> Result<()> {
    ensure_installed_with(lock_path, no_fetch())
}

fn ensure_installed_with(lock_path: &Path, no_fetch: bool) -> Result<()> {
    let p = pin(&read_lock(lock_path)?)?;
    let home = crate::cutout::mosio_home(lock_path);
    let pd = plugin_dir(&home, &p);
    let pack_ok = pack_dir(&home, &p).join("catalogue.json").is_file();
    let plugins_ok = p.gsap_plugins.iter().all(|n| pd.join(format!("{n}.min.js")).is_file());
    if pack_ok && plugins_ok {
        return Ok(());
    }
    if no_fetch {
        if !pack_ok {
            bail!(
                "E_REGISTRY_NOT_INSTALLED: the registry pack is not installed and MOSIO_NO_FETCH=1 turns the automatic download off; run `mosio registry fetch` (one download, {} bytes)",
                p.bytes
            );
        }
        return Ok(()); // the plugin read reports its own missing file
    }
    eprintln!("mosio: the registry pack is not installed; downloading it once ({} bytes, sha256-pinned)...", p.bytes);
    let r = fetch(lock_path, None).map_err(|e| {
        let msg = format!("{e:#}");
        let code = crate::render::error_code(&e).unwrap_or_else(|| "E_REGISTRY_FETCH".into());
        e.context(format!("{code}: the automatic download of the registry pack failed ({msg}); connect and retry, or run `mosio registry fetch --from FILE`"))
    })?;
    eprintln!("mosio: registry pack installed ({} items)", r["items"]);
    if let Ok(mut g) = AUTO_FETCHED.lock() {
        *g = Some(json!({ "what": "registry pack", "installed": r["installed"], "bytes": p.bytes, "items": r["items"] }));
    }
    Ok(())
}

pub struct Pack {
    pub(crate) dir: PathBuf,
    pub(crate) plugins: PathBuf,
    pub(crate) cat: Value,
}

impl Pack {
    /// `open`, downloading the pack first when it is missing (see `ensure_installed`).
    pub fn open_or_fetch(lock_path: &Path) -> Result<Pack> {
        ensure_installed(lock_path)?;
        Pack::open(lock_path)
    }

    pub fn open(lock_path: &Path) -> Result<Pack> {
        let p = pin(&read_lock(lock_path)?)?;
        let home = crate::cutout::mosio_home(lock_path);
        let dir = pack_dir(&home, &p);
        if !dir.join("catalogue.json").is_file() {
            bail!(
                "E_REGISTRY_NOT_INSTALLED: the registry pack is not installed; run `mosio registry fetch` (one download, {} bytes)",
                p.bytes
            );
        }
        Ok(Pack { cat: read_catalogue(&dir, &p.catalogue_sha256)?, plugins: plugin_dir(&home, &p), dir })
    }

    pub(crate) fn items(&self) -> &[Value] {
        self.cat["items"].as_array().map_or(&[], Vec::as_slice)
    }

    pub(crate) fn find(&self, id: &str) -> Option<&Value> {
        self.items().iter().find(|i| i["id"] == id)
    }

    /// `{ category: count }` in a stable order.
    fn categories(&self) -> &Value {
        &self.cat["categories"]
    }
}

fn summary(i: &Value) -> Value {
    let tags: Vec<&Value> = i["tags"].as_array().map(|t| t.iter().take(10).collect()).unwrap_or_default();
    json!({ "id": i["id"], "name": i["name"], "category": i["category"], "tags": tags, "description": i["description"],
            "duration": i["duration"], "webgl": i["webgl"], "license": i["license"] })
}

pub(crate) fn words(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

pub(crate) fn score(i: &Value, w: &str) -> u32 {
    let id = i["id"].as_str().unwrap_or("");
    let name = i["name"].as_str().unwrap_or("").to_lowercase();
    let desc = i["description"].as_str().unwrap_or("").to_lowercase();
    let mut s = 0;
    if words(id).iter().any(|x| x == w) {
        s += 6;
    } else if id.contains(w) || name.contains(w) {
        s += 3;
    }
    if let Some(tags) = i["tags"].as_array() {
        for t in tags.iter().filter_map(Value::as_str) {
            if t == w {
                s += 4;
            } else if t.contains(w) {
                s += 1;
            }
        }
    }
    if i["category"].as_str() == Some(w) {
        s += 3;
    }
    if desc.contains(w) {
        s += 1;
    }
    s
}

fn check_category(pack: &Pack, category: Option<&str>) -> Result<()> {
    if let Some(c) = category {
        ensure!(
            pack.categories().get(c).is_some(),
            "E_REGISTRY_CATEGORY: no category {c:?}; categories: {}",
            pack.categories().as_object().map(|m| m.keys().cloned().collect::<Vec<_>>().join(", ")).unwrap_or_default()
        );
    }
    Ok(())
}

/// `mosio registry search`: items whose id, name, tags, category or description match every word (or, when none does,
/// any word), best first. `page` is 1-based.
pub fn search(pack: &Pack, query: &str, category: Option<&str>, limit: usize, page: usize) -> Result<Value> {
    check_category(pack, category)?;
    let limit = limit.clamp(1, MAX_LIMIT);
    let ws = words(query);
    ensure!(
        !ws.is_empty(),
        "E_REGISTRY_QUERY: give some words to search for (e.g. 'glitch text'); `registry list` pages the whole catalogue"
    );
    let pool: Vec<&Value> = pack.items().iter().filter(|i| category.is_none_or(|c| i["category"] == c)).collect();
    let rank = |all: bool| -> Vec<(u32, &Value)> {
        let mut v: Vec<(u32, &Value)> = pool
            .iter()
            .filter_map(|i| {
                let sc: Vec<u32> = ws.iter().map(|w| score(i, w)).collect();
                let ok = if all { sc.iter().all(|s| *s > 0) } else { sc.iter().any(|s| *s > 0) };
                ok.then(|| (sc.iter().sum(), *i))
            })
            .collect();
        v.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1["id"].as_str().cmp(&b.1["id"].as_str())));
        v
    };
    let mut hits = rank(true);
    let mut mode = "all words";
    if hits.is_empty() {
        hits = rank(false);
        mode = "any word";
    }
    let page = page.max(1);
    let shown: Vec<Value> = hits.iter().skip((page - 1).saturating_mul(limit)).take(limit).map(|(_, i)| summary(i)).collect();
    Ok(
        json!({ "ok": true, "query": query, "category": category, "matched": hits.len(), "match": mode, "page": page, "returned": shown.len(),
               "has_more": hits.len() > page.saturating_mul(limit), "total_items": pack.items().len(), "categories": pack.categories(), "items": shown,
               "next": "registry show <id> for variables and licence, registry add <id> --to <project> to use one" }),
    )
}

/// `mosio registry list`: the catalogue in pages of 40, optionally one category.
pub fn list(pack: &Pack, category: Option<&str>, page: usize) -> Result<Value> {
    check_category(pack, category)?;
    let all: Vec<&Value> = pack.items().iter().filter(|i| category.is_none_or(|c| i["category"] == c)).collect();
    let pages = all.len().div_ceil(PAGE_SIZE).max(1);
    let page = page.max(1);
    ensure!(page <= pages, "E_REGISTRY_PAGE: page {page} is past the last page ({pages})");
    let shown: Vec<Value> = all.iter().skip((page - 1).saturating_mul(PAGE_SIZE)).take(PAGE_SIZE).map(|i| summary(i)).collect();
    Ok(json!({ "ok": true, "category": category, "total": all.len(), "total_items": pack.items().len(), "page": page, "pages": pages,
               "categories": pack.categories(), "items": shown }))
}

/// `mosio registry show ID`: one item's catalogue entry (variables, licence, source).
pub fn show(pack: &Pack, id: &str) -> Result<Value> {
    let i = pack.find(id).ok_or_else(|| not_found(pack, id))?;
    Ok(json!({ "ok": true, "item": i }))
}

fn not_found(pack: &Pack, id: &str) -> anyhow::Error {
    let close: Vec<String> = search(pack, id, None, 5, 1)
        .ok()
        .and_then(|v| v["items"].as_array().map(|a| a.iter().filter_map(|i| i["id"].as_str().map(String::from)).collect()))
        .unwrap_or_default();
    anyhow::anyhow!(
        "E_REGISTRY_NOT_FOUND: no registry item {id:?}{}",
        if close.is_empty() { String::new() } else { format!("; close: {}", close.join(", ")) }
    )
}

pub struct AddArgs<'a> {
    pub id: &'a str,
    pub to: &'a Path,
    pub scene: Option<&'a str>,
    pub duration: Option<&'a str>,
    pub vars: &'a [String],
    /// scene background override; default: the item's demo background
    pub background: Option<&'a str>,
    /// project background and declared defaults only
    pub no_demo: bool,
    /// do not record a revision (a host that records its own)
    pub no_commit: bool,
    /// fonts only: report what would be written and write nothing
    pub dry_run: bool,
    /// fonts only: install the faces covering these weights (empty: all)
    pub weights: &'a [String],
    /// skills: install into the home directory instead of the project
    pub global: bool,
    /// skills: agents to install for (claude, codex, cursor, agents; comma list); default: Claude and the ones found
    pub agent: Option<&'a str>,
    /// skills: install scripts without asking (the skill named, not the ones it depends on)
    pub yes: bool,
    /// skills: also install the scripts of its dependencies without asking
    pub yes_all: bool,
    /// the project folder holds a mosio.json (a skill needs none)
    pub project_found: bool,
}

fn parse_vars(item: &Value, vars: &[String]) -> Result<Value> {
    let defs = item["variables"].as_array().cloned().unwrap_or_default();
    let mut out = serde_json::Map::new();
    for kv in vars {
        let (k, v) = kv.split_once('=').with_context(|| format!("E_REGISTRY_VAR: {kv:?} is not name=value"))?;
        let d = defs.iter().find(|d| d["id"] == k).ok_or_else(|| {
            anyhow::anyhow!(
                "E_REGISTRY_VAR: {} has no variable {k:?}; variables: {}",
                item["id"].as_str().unwrap_or(""),
                defs.iter().filter_map(|d| d["id"].as_str()).collect::<Vec<_>>().join(", ")
            )
        })?;
        let val = match d["type"].as_str() {
            Some("number") => {
                let n: f64 = v.parse().ok().filter(|n: &f64| n.is_finite()).with_context(|| format!("E_REGISTRY_VAR: {k} is a number"))?;
                if let (Some(lo), Some(hi)) = (d["min"].as_f64(), d["max"].as_f64()) {
                    ensure!((lo..=hi).contains(&n), "E_REGISTRY_VAR: {k} must be between {lo} and {hi}");
                }
                json!(n)
            }
            Some("color") => {
                ensure!(COLOR.is_match(v), "E_REGISTRY_VAR: {k} is a colour such as #1a2b3c");
                json!(v)
            }
            _ if d["default"].is_array() || d["default"].is_object() => {
                ensure!(v.len() <= 256 * 1024, "E_REGISTRY_VAR: {k} is longer than 256 KiB");
                let j: Value = serde_json::from_str(v).with_context(|| format!("E_REGISTRY_VAR: {k} takes JSON (a list or an object)"))?;
                ensure!(
                    j.is_array() == d["default"].is_array(),
                    "E_REGISTRY_VAR: {k} must be a JSON {}",
                    if d["default"].is_array() { "list" } else { "object" }
                );
                j
            }
            Some("boolean") => match v {
                "true" | "false" => json!(v == "true"),
                _ => bail!("E_REGISTRY_VAR: {k} is true or false"),
            },
            _ => {
                ensure!(v.len() <= 500, "E_REGISTRY_VAR: {k} is longer than 500 characters");
                json!(v)
            }
        };
        out.insert(k.to_string(), val);
    }
    Ok(Value::Object(out))
}

/// Everything `add` needs of one item, wherever it came from: the installed pack or a namespace item.
pub(crate) struct Source<'a> {
    /// the id the caller gave (a bare id, or `@ns/name`)
    pub id: &'a str,
    /// the scene id used when `--as` is not given
    pub default_scene: &'a str,
    /// catalogue-like facts: name, license, author, source, variables, demo_values, demo_background, duration, webgl
    pub item: &'a Value,
    /// the item file, hash-checked by the caller
    pub html: Vec<u8>,
    /// the html is already a standalone scene (copied as it is); otherwise it is a HyperFrames item imported now
    pub converted: bool,
    /// GSAP plugins a converted scene loads
    pub plugins: Vec<String>,
    /// bundled font files: (family, file, weight)
    pub fonts: Vec<(String, String, String)>,
    pub font_bytes: &'a dyn Fn(&str) -> Result<Vec<u8>>,
    pub plugin_bytes: &'a dyn Fn(&str) -> Result<Vec<u8>>,
    /// recorded under `extensions."mosio.registry".<scene>` next to the item's own facts
    pub prov: Value,
}

/// `mosio registry add ID --to PROJECT [--as SCENE] [--duration D] [--var name=value]...`: one item becomes one scene.
pub fn add(pack: &Pack, a: &AddArgs) -> Result<Value> {
    ensure!(ITEM_ID.is_match(a.id), "E_REGISTRY_NOT_FOUND: {:?} is not a registry item id", a.id);
    let item = pack.find(a.id).ok_or_else(|| not_found(pack, a.id))?;
    let html = std::fs::read(pack.dir.join("items").join(format!("{}.html", a.id)))
        .context("E_REGISTRY_FETCH: the item file is missing; run `mosio registry fetch`")?;
    let got = sha256_hex(&html);
    ensure!(item["sha256"] == got.as_str(), "E_REGISTRY_HASH: {} does not match the catalogue; run `mosio registry fetch` again", a.id);
    let fonts = pack.cat["fonts"]
        .as_array()
        .map(|l| {
            l.iter()
                .filter_map(|f| {
                    Some((
                        f["family"].as_str()?.to_string(),
                        f["file"].as_str()?.to_string(),
                        f["weight"].as_str().unwrap_or("100 900").to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    let font_bytes = |file: &str| -> Result<Vec<u8>> {
        let want =
            pack.cat["fonts"].as_array().into_iter().flatten().find(|f| f["file"] == file).and_then(|f| f["sha256"].as_str()).unwrap_or("");
        let bytes = std::fs::read(pack.dir.join("fonts").join(file))
            .with_context(|| format!("E_REGISTRY_FETCH: the font {file} is missing from the pack; run `mosio registry fetch`"))?;
        ensure!(sha256_hex(&bytes) == want, "E_REGISTRY_HASH: the font file {file} does not match the catalogue");
        Ok(bytes)
    };
    let plugin_bytes = |n: &str| -> Result<Vec<u8>> {
        let from = pack.plugins.join(format!("{n}.min.js"));
        ensure!(from.is_file(), "E_REGISTRY_NOT_INSTALLED: the GSAP plugin {n} is not installed; run `mosio registry fetch`");
        Ok(std::fs::read(from)?)
    };
    add_from(
        &Source {
            id: a.id,
            default_scene: a.id,
            item,
            html,
            converted: false,
            plugins: Vec::new(),
            fonts,
            font_bytes: &font_bytes,
            plugin_bytes: &plugin_bytes,
            prov: json!({ "pack_commit": pack.cat["platform_commit"] }),
        },
        a,
    )
}

/// The shared half of `add`: variables, background, import (or copy), manifest edit and one revision.
pub(crate) fn add_from(src: &Source, a: &AddArgs) -> Result<Value> {
    let item = src.item;
    let html = &src.html;
    let dir = a.to;
    ensure!(dir.join("mosio.json").is_file(), "E_NOT_A_PROJECT: {} has no mosio.json (mosio init creates a project)", dir.display());
    let project = Project::load(dir)?;
    let scene_id = a.scene.unwrap_or(src.default_scene);
    ensure!(SCENE_ID.is_match(scene_id), "E_REGISTRY_SCENE: scene ids use a-z, 0-9, - and _ (got {scene_id:?})");
    ensure!(
        !project.scenes.iter().any(|s| s.id == scene_id),
        "E_SCENE_EXISTS: the project already has a scene {scene_id:?}; pass --as <other-id> to add this item again"
    );
    let src_path = format!("scenes/{scene_id}.html");
    ensure!(!dir.join(&src_path).exists(), "E_SCENE_EXISTS: {src_path} already exists");
    // what the item is shown with, lowest first: declared defaults, the demo's values, then the caller's overrides
    let mut vars = serde_json::Map::new();
    for d in item["variables"].as_array().into_iter().flatten() {
        if let (Some(id), false) = (d["id"].as_str(), d["default"].is_null()) {
            vars.insert(id.to_string(), d["default"].clone());
        }
    }
    if !a.no_demo {
        for (k, v) in item["demo_values"].as_object().into_iter().flatten() {
            vars.insert(k.clone(), v.clone());
        }
    }
    if let Value::Object(o) = parse_vars(item, a.vars)? {
        vars.extend(o);
    }
    let vars = Value::Object(vars);
    let bg = match (a.background, item["demo_background"].as_str()) {
        (Some(b), _) => {
            ensure!(crate::hyperframes::background_ok(b), "E_REGISTRY_BACKGROUND: {b:?} is not a colour, transparent or a gradient");
            b.to_string()
        }
        (None, Some(d)) if !a.no_demo && crate::hyperframes::background_ok(d) => d.to_string(),
        _ => project.background.clone(),
    };
    let faces: Vec<crate::hyperframes::FontFace> = src
        .fonts
        .iter()
        .map(|(family, file, weight)| crate::hyperframes::FontFace {
            family: family.clone(),
            url: format!("/assets/fonts/{file}"),
            weight: weight.clone(),
        })
        .collect();
    let conv = if src.converted {
        crate::hyperframes::RegistryScene {
            doc: String::from_utf8(html.clone()).context("E_REGISTRY_ITEM: not UTF-8")?,
            plugins: src.plugins.clone(),
            fonts: Vec::new(),
            fonts_declared: src.fonts.iter().map(|f| f.0.clone()).collect(),
            duration: None,
            uses_random: false,
        }
    } else {
        crate::hyperframes::registry_scene(std::str::from_utf8(html).context("E_REGISTRY_ITEM: not UTF-8")?, &vars, &bg, &faces)?
    };
    let frames = match a.duration {
        Some(d) => crate::scene_edit::parse_duration(d, project.fps)?,
        None => (conv.duration.or(item["duration"].as_f64()).unwrap_or(3.0) * project.fps.as_f64()).round().max(1.0) as u32,
    };
    // the manifest, edited as JSON so that keys this engine does not know are kept as they are
    let text = std::fs::read_to_string(dir.join("mosio.json"))?;
    let mut m: Value = serde_json::from_str(&text).context("mosio.json")?;
    let arr = |m: &mut Value, k: &str| -> Result<()> {
        if m.get(k).is_none() {
            m[k] = json!([]);
        }
        ensure!(m[k].is_array(), "E_MANIFEST: {k} is not a list");
        Ok(())
    };
    for k in ["libraries", "assets", "scenes"] {
        arr(&mut m, k)?;
    }
    if !m["libraries"].as_array().is_some_and(|l| l.iter().any(|x| x == "gsap@3.15.1")) {
        m["libraries"].as_array_mut().unwrap().push(json!("gsap@3.15.1"));
    }
    let mut plugin_files = Vec::new();
    for n in &conv.plugins {
        let rel = format!("{}/{n}.min.js", crate::hyperframes::PLUGIN_DIR);
        let bytes = (src.plugin_bytes)(n)?;
        if !m["assets"].as_array().is_some_and(|l| l.iter().any(|x| *x == rel.as_str())) {
            m["assets"].as_array_mut().unwrap().push(json!(rel));
        }
        plugin_files.push((rel, bytes));
    }
    // bundled fonts the item uses: copied into assets/fonts (hash-checked) and declared
    let mut font_copies = Vec::new();
    for (_, file, _) in src.fonts.iter().filter(|(fam, ..)| conv.fonts_declared.contains(fam)) {
        let bytes = (src.font_bytes)(file)?;
        let rel = format!("assets/fonts/{file}");
        if !m["assets"].as_array().is_some_and(|l| l.iter().any(|x| *x == rel.as_str())) {
            m["assets"].as_array_mut().unwrap().push(json!(rel));
        }
        font_copies.push((rel, bytes));
    }
    m["scenes"].as_array_mut().unwrap().push(json!({ "id": scene_id, "src": src_path, "frames": frames }));
    if m.get("extensions").is_none() {
        m["extensions"] = json!({});
    }
    ensure!(m["extensions"].is_object(), "E_MANIFEST: extensions is not an object");
    if !m["extensions"][MANIFEST_KEY].is_object() {
        m["extensions"][MANIFEST_KEY] = json!({});
    }
    let mut rec =
        json!({ "item": src.id, "name": item["name"], "license": item["license"], "author": item["author"], "source": item["source"] });
    for (k, v) in src.prov.as_object().into_iter().flatten() {
        rec[k] = v.clone();
    }
    m["extensions"][MANIFEST_KEY][scene_id] = rec;
    let new_text = serde_json::to_string_pretty(&m)? + "\n";
    Project::parse_checked(&new_text, dir).context("E_REGISTRY_ADD: the project would no longer be valid")?;
    let work = || -> Result<()> {
        // under the project lock: the manifest must still be the one this change was built on, or it would be lost
        ensure!(
            std::fs::read_to_string(dir.join("mosio.json")).is_ok_and(|now| now == text) && !dir.join(&src_path).exists(),
            "E_REVISION_CONFLICT: the project changed while the item was being added; nothing was written, run the command again"
        );
        for (rel, bytes) in &font_copies {
            if !dir.join(rel).exists() {
                std::fs::create_dir_all(dir.join(rel).parent().context("font dir")?)?;
                revision::atomic_write(dir, &dir.join(rel), bytes)?;
            }
        }
        for (rel, bytes) in &plugin_files {
            if !dir.join(rel).exists() {
                std::fs::create_dir_all(dir.join(rel).parent().context("plugin dir")?)?;
                revision::atomic_write(dir, &dir.join(rel), bytes)?;
            }
        }
        std::fs::create_dir_all(dir.join("scenes"))?;
        revision::atomic_write(dir, &dir.join(&src_path), conv.doc.as_bytes())?;
        revision::atomic_write(dir, &dir.join("mosio.json"), new_text.as_bytes())?;
        Ok(())
    };
    let rev = if a.no_commit {
        work()?;
        None
    } else {
        Some(revision::guarded(dir, &revision::Base::default(), |st| {
            work()?;
            Ok(st.commit(&format!("registry add {}", src.id))?.0)
        })?)
    };
    let mut warnings: Vec<String> = Vec::new();
    if !conv.fonts.is_empty() {
        warnings.push(format!(
            "W_REGISTRY_FONTS: the item asks for {} from a font service; pages have no network, so inspect reports E_FONT_FALLBACK until the fonts are declared with @font-face from assets/",
            conv.fonts.join(", ")
        ));
    }
    if conv.uses_random {
        warnings.push("W_REGISTRY_RANDOM: the item uses Math.random; the page runtime seeds it per scene from the manifest seed, so frames are repeatable".into());
    }
    if item["webgl"] == true {
        warnings.push("W_REGISTRY_WEBGL: the item draws with WebGL; the default renderer runs it in software, which is slower".into());
    }
    Ok(
        json!({ "ok": true, "item": src.id, "scene": scene_id, "src": src_path, "frames": frames, "seconds": frames as f64 / project.fps.as_f64(),
               "license": item["license"], "plugins": conv.plugins, "fonts": conv.fonts, "fonts_declared": conv.fonts_declared, "background": bg, "warnings": warnings,
               "revision": rev.map(|r| r.id), "variables": item["variables"],
               "next": "mosio check, then mosio inspect and mosio stills to look at it (the item fills the project frame)" }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A lock whose pack and GSAP version exist nowhere (so a real `$MOSIO_HOME` cannot satisfy it) and whose url is
    /// a closed local port (so a download fails at once, offline).
    fn dead_lock(dir: &Path) -> PathBuf {
        let h = "ab".repeat(32);
        let lock = json!({ "registry": { "url": "https://127.0.0.1:9/pack.tgz", "sha256": h, "catalogue_sha256": h, "bytes": 1234, "items": 1,
            "gsap_plugins": ["ScrollTrigger"] },
            "libraries": { "gsap": { "tarball": "https://127.0.0.1:9/g.tgz", "tarball_sha256": h, "version": "0.0.0-test" } } });
        let p = dir.join("toolchain.lock.json");
        std::fs::write(&p, lock.to_string()).unwrap();
        p
    }

    #[test]
    fn a_missing_pack_stays_an_error_when_the_automatic_download_is_off() {
        let d = tempfile::tempdir().unwrap();
        let e = ensure_installed_with(&dead_lock(d.path()), true).unwrap_err().to_string();
        assert!(e.starts_with("E_REGISTRY_NOT_INSTALLED"), "{e}");
        assert!(e.contains("MOSIO_NO_FETCH=1") && e.contains("mosio registry fetch") && e.contains("1234 bytes"), "{e}");
        assert!(take_auto_fetched().is_none());
    }

    #[test]
    fn a_failed_automatic_download_is_a_typed_offline_error() {
        let d = tempfile::tempdir().unwrap();
        let e = ensure_installed_with(&dead_lock(d.path()), false).unwrap_err();
        assert_eq!(crate::render::error_code(&e).as_deref(), Some("E_REGISTRY_OFFLINE"), "{e:#}");
        assert!(format!("{e:#}").contains("registry fetch --from FILE"), "{e:#}");
        assert!(take_auto_fetched().is_none(), "a failed download is not reported as fetched");
    }

    fn pack() -> Pack {
        let items: Vec<Value> = [("glitch-text", "typography", "Glitch Text", &["text", "glitch"][..]), ("fade-card", "ui", "Fade Card", &["card"][..]),
            ("icon-heart", "icons", "Heart Icon", &["icon", "heart"][..])]
            .iter()
            .map(|(id, c, n, t)| json!({ "id": id, "name": n, "category": c, "tags": t, "description": format!("{n} effect"), "variables": [
                { "id": "title", "type": "string", "default": "x" }, { "id": "hold", "type": "number", "default": 1, "min": 0, "max": 3 }, { "id": "ink", "type": "color", "default": "#fff" }] }))
            .collect();
        Pack {
            dir: PathBuf::new(),
            plugins: PathBuf::new(),
            cat: json!({ "schema": 1, "count": 3, "categories": { "typography": 1, "ui": 1, "icons": 1 }, "items": items }),
        }
    }

    #[test]
    fn search_ranks_tags_and_ids_and_filters_by_category() {
        let p = pack();
        let r = search(&p, "glitch text", None, 10, 1).unwrap();
        assert_eq!(r["items"][0]["id"], "glitch-text");
        assert_eq!(r["total_items"], 3);
        assert!(search(&p, "heart", Some("ui"), 10, 1).unwrap()["matched"] == 0);
        assert!(search(&p, "heart", Some("nope"), 10, 1).unwrap_err().to_string().contains("E_REGISTRY_CATEGORY"));
        assert!(search(&p, "  ", None, 10, 1).is_err());
    }

    #[test]
    fn list_pages_and_reports_categories() {
        let p = pack();
        let r = list(&p, Some("icons"), 1).unwrap();
        assert_eq!((r["total"].as_u64(), r["pages"].as_u64()), (Some(1), Some(1)));
        assert!(list(&p, None, 2).unwrap_err().to_string().contains("E_REGISTRY_PAGE"));
        // a huge page is an error or an empty page, never an overflow
        assert!(list(&p, None, usize::MAX).is_err());
        assert_eq!(search(&p, "icon", None, 100, usize::MAX).unwrap()["returned"], 0);
    }

    #[test]
    fn list_and_object_variables_take_json() {
        let item = json!({ "id": "x", "variables": [
            { "id": "data", "type": "string", "default": { "a": 1 } }, { "id": "labels", "type": "string", "default": ["a"] },
            { "id": "on", "type": "boolean", "default": false }] });
        let v = parse_vars(&item, &[r#"data={"b":2}"#.into(), r#"labels=["x","y"]"#.into(), "on=true".into()]).unwrap();
        assert_eq!((v["data"]["b"].as_i64(), v["labels"][1].as_str(), v["on"].as_bool()), (Some(2), Some("y"), Some(true)));
        for bad in ["data=[1]", "labels={}", "data=nope", "on=yes"] {
            assert!(parse_vars(&item, &[bad.into()]).is_err(), "{bad}");
        }
    }

    #[test]
    fn variables_are_typed_and_bounded() {
        let p = pack();
        let i = p.find("fade-card").unwrap();
        let v = parse_vars(i, &["title=Hi".into(), "hold=2".into(), "ink=#aabbcc".into()]).unwrap();
        assert_eq!(v["hold"], 2.0);
        for bad in ["hold=9", "ink=red", "nope=1", "hold"] {
            assert!(parse_vars(i, &[bad.into()]).is_err(), "{bad}");
        }
    }
}
