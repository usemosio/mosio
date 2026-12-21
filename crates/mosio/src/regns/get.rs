//! `mosio registry get`: an item as text, versioned snapshots and the record of what was fetched.

use super::*;

/// "remix dari @x/y v1.2", "addon untuk @x/y v1.2", "port dari @x/y v1.2".
pub(crate) fn lineage_line(b: &Value) -> String {
    let rel = b["relation"].as_str().unwrap_or("remix");
    let ver = b["version"].as_str().map(|v| format!(" v{v}")).unwrap_or_default();
    plain(&format!("{rel} {} {}{ver}", if rel == "addon" { "untuk" } else { "dari" }, b["item"].as_str().unwrap_or("?")))
}

/// Text from a publisher or a registry, made safe to print on one terminal line: control characters (ESC and so ANSI
/// sequences, backspace, carriage return, the C1 range), line breaks and the bidirectional overrides are dropped or
/// become a space, so it can neither rewrite the screen nor hide what follows.
pub(crate) fn plain(s: &str) -> String {
    plain_text(s, false)
}

/// [`plain`] for text of several lines: line breaks and tabs stay.
pub(crate) fn plain_lines(s: &str) -> String {
    plain_text(s, true)
}

pub(super) fn plain_text(s: &str, keep_lines: bool) -> String {
    s.chars()
        .filter_map(|c| match c {
            '\n' | '\t' if keep_lines => Some(c),
            '\n' | '\t' | '\r' => Some(' '),
            c if c.is_control() => None,
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}' | '\u{061c}' => None,
            c => Some(c),
        })
        .collect()
}

/// How many approved remixes, addons and ports a hosted item has (`<ns>/<name>/derivatives`); `None` when it cannot be read.
pub(super) fn derivative_count(ns: &Ns, name: &str) -> Option<u64> {
    let url = ns.template.replace("{name}.json", &format!("{name}/derivatives"));
    let bytes = match url.strip_prefix("file://") {
        Some(p) if ns.allow_file => std::fs::read(p).ok()?,
        Some(_) => return None,
        None => curl_get(&url, "=https", 1 << 20).ok()?,
    };
    serde_json::from_slice::<Value>(&bytes).ok()?["count"].as_u64()
}

pub(super) fn is_text_role(f: &Value) -> bool {
    // a recipe's helper code (`role: "helper"`, under shared/) is installed by `add`, not printed: SKILL.md gives its API
    f["role"] != "example" && f["role"] != "helper" && f["encoding"] != "base64" && !is_url_file(f)
}

/// How `mosio registry get` reads: `to` pins the result in that project, `project` (`--in`, else the current directory
/// when it is a project) answers from the project's own pinned snapshot, `latest` skips that.
#[derive(Default)]
pub struct GetOpts<'a> {
    pub to: Option<&'a Path>,
    pub project: Option<&'a Path>,
    pub latest: bool,
}

/// `@ns/name@1.2.0` into (`@ns/name`, Some("1.2.0")).
pub(super) fn split_version(id: &str) -> Result<(&str, Option<&str>)> {
    let body = id.strip_prefix('@').unwrap_or(id);
    match body.rsplit_once('@') {
        None => Ok((id, None)),
        Some((_, v)) => {
            ensure!(
                !v.is_empty() && v.len() <= 40 && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+')),
                "E_REGISTRY_ID: {id:?} has a bad version (use @namespace/name@1.2.0)"
            );
            Ok((&id[..id.len() - v.len() - 1], Some(v)))
        }
    }
}

/// `<name>@<version>.json`: the exact version, when the registry hosts it. A registry that keeps only the latest item is
/// accepted when that item is the version asked for.
pub(crate) fn item_at(ns: &Ns, name: &str, version: &str) -> Result<(Value, bool)> {
    item_version(ns, name, version)
}

pub(super) fn item_version(ns: &Ns, name: &str, version: &str) -> Result<(Value, bool)> {
    let file = format!("{name}@{version}");
    let missing = |m: String| {
        anyhow::anyhow!(
            "E_REGISTRY_VERSION: {}/{name}@{version} is not available: {m}; registries should keep old versions as {file}.json (mosio registry get {}/{name} reads the latest)",
            ns.name,
            ns.name
        )
    };
    match load(ns, &file, |v| validate_item(v, name)) {
        Ok((v, c)) if v["version"] == version => return Ok((v, c)),
        Ok((v, _)) => return Err(missing(format!("{file}.json holds version {}", v["version"]))),
        Err(e) if e.to_string().starts_with("E_REGISTRY_OFFLINE") => {}
        Err(e) => return Err(e),
    }
    let (v, c) = item(ns, name).map_err(|e| missing(e.to_string()))?;
    ensure!(v["version"] == version, "{}", missing(format!("the registry has {} only", v["version"].as_str().unwrap_or("?"))));
    Ok((v, c))
}

/// The project's own copy of a pinned item: `.mosio/registry/<ns>/<name>@<version>.json`.
pub(super) fn snapshot_rel(full: &str, version: &str) -> Result<PathBuf> {
    let (ns, name) = full.rsplit_once('/').with_context(|| format!("E_REGISTRY_ID: {full}"))?;
    ensure!(
        !version.is_empty() && version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+')),
        "E_REGISTRY_FORMAT: {full} has version {version:?}, which cannot name a snapshot file"
    );
    Ok(Path::new(".mosio/registry").join(ns.trim_start_matches('@')).join(format!("{name}@{version}.json")))
}

pub(super) fn write_snapshot(dir: &Path, full: &str, v: &Value) -> Result<()> {
    let rel = snapshot_rel(full, v["version"].as_str().unwrap_or(""))?;
    revision::atomic_write(dir, &dir.join(rel), (serde_json::to_string_pretty(v)? + "\n").as_bytes())
}

/// The snapshot of a pin, read and verified against the item hash and the pinned sha256.
pub(super) fn read_snapshot(dir: &Path, full: &str, pin: &Value) -> Result<Value> {
    let name = full.rsplit_once('/').map_or(full, |x| x.1);
    let version = pin["version"].as_str().unwrap_or("");
    let rel = snapshot_rel(full, version)?;
    let fix = format!("mosio registry get {full}@{version} --to {}", dir.display());
    let t = std::fs::read_to_string(dir.join(&rel)).map_err(|_| {
        anyhow::anyhow!(
            "E_REGISTRY_SNAPSHOT: {} is missing; restore it with `{fix}` (or `mosio registry get {full} --to {}` to pin the newest)",
            rel.display(),
            dir.display()
        )
    })?;
    let v: Value = serde_json::from_str(&t)
        .map_err(|_| anyhow::anyhow!("E_REGISTRY_SNAPSHOT: {} is not JSON; restore it with `{fix}`", rel.display()))?;
    validate_item(&v, name)
        .map_err(|e| anyhow::anyhow!("E_REGISTRY_SNAPSHOT: {} does not verify ({e}); restore it with `{fix}`", rel.display()))?;
    ensure!(
        v["sha256"] == pin["sha256"] && v["version"] == pin["version"],
        "E_REGISTRY_SNAPSHOT: {} is not the pinned {version} (sha256 differs from the pin); restore it with `{fix}`",
        rel.display()
    );
    Ok(v)
}

/// The pin of `full` in a project: `mosio.json` first, then the lock.
pub(super) fn pin_of(dir: &Path, full: &str) -> Option<Value> {
    let m: Value = std::fs::read_to_string(dir.join("mosio.json")).ok().and_then(|t| serde_json::from_str(&t).ok())?;
    m["extensions"][MANIFEST][RECIPES_KEY]
        .as_array()
        .and_then(|a| a.iter().find(|p| p["recipe"] == full).cloned())
        .or_else(|| read_lock(dir).into_iter().find(|p| p["recipe"] == full))
}

/// Appends the text-role files of an item (the guide the agent reads) to `text`; returns their paths.
pub(super) fn append_text_files(text: &mut String, v: &Value) -> Vec<String> {
    let mut shown = Vec::new();
    for f in v["files"].as_array().into_iter().flatten() {
        if is_text_role(f) {
            let p = f["path"].as_str().unwrap_or("");
            text.push_str(&format!("\n--- {p} ---\n{}\n", f["content"].as_str().unwrap_or("")));
            shown.push(p.to_string());
        }
    }
    shown
}

/// `mosio registry get @ns/name[@version] [--to P] [--in P] [--latest]`: the guide as text for the agent. Installs
/// nothing. In a project with a pin for the item the pinned snapshot answers (offline too), so a new session reads what
/// the project was built with; `--latest` reads the newest. `--to` records the pin and the snapshot, replacing both.
pub fn get(id: &str, o: &GetOpts) -> Result<Value> {
    let (id, version) = split_version(id)?;
    let (ns, name) = resolve(id, o.to.or(o.project))?;
    let full = format!("{}/{name}", ns.name);
    let pinned = match (version, o.latest || o.to.is_some(), o.to.or(o.project)) {
        (None, false, Some(dir)) => pin_of(dir, &full).map(|p| (dir, p)),
        _ => None,
    };
    let (v, cached, pin_note) = if let Some((dir, pin)) = &pinned {
        let v = read_snapshot(dir, &full, pin)?;
        // only a live answer counts: the cache of an offline run may be older than the pin
        let latest = item(&ns, &name).ok().and_then(|(l, cached)| (!cached).then_some(l));
        let newer = latest.filter(|l| l["version"] != v["version"] || l["sha256"] != v["sha256"]);
        (v, false, Some(newer))
    } else {
        let (v, c) = match version {
            Some(ver) => item_version(&ns, &name, ver)?,
            None => item(&ns, &name)?,
        };
        (v, c, None)
    };
    let ver = v["version"].as_str().unwrap_or("?");
    let mut text = format!("{GET_HEADER}\n\n# {full} {ver} ({})\n", v["license"].as_str().unwrap_or(""));
    if pin_note.is_some() {
        let sha = v["sha256"].as_str().unwrap_or("");
        text = format!(
            "{GET_HEADER}\n\nPINNED: this project follows {full} {ver} (sha256 {}); reading its snapshot, not the registry.\n\n# {full} {ver} ({})\n",
            &sha[..sha.len().min(12)],
            v["license"].as_str().unwrap_or("")
        );
    }
    let shown = append_text_files(&mut text, &v);
    let mut out = json!({ "ok": true, "id": full, "header": GET_HEADER, "text": text, "files": shown, "cached": cached, "version": v["version"], "sha256": v["sha256"], "pinned": pin_note.is_some() });
    if let Some(newer) = pin_note.flatten() {
        let hint = format!(
            "the registry has {} (this project is pinned to {ver}); `mosio registry get {full} --latest` reads it without changing the pin, `mosio registry get {full} --to <project>` re-pins the project and overwrites its snapshot",
            newer["version"].as_str().unwrap_or("?")
        );
        out["latest_version"] = newer["version"].clone();
        out["latest_sha256"] = newer["sha256"].clone();
        out["hint"] = json!(hint);
        out["text"] = json!(format!("{}\n\nNOTE: {hint}.\n", out["text"].as_str().unwrap_or("")));
    }
    if let Some(dir) = o.to {
        ensure!(dir.join("mosio.json").is_file(), "E_NOT_A_PROJECT: {} has no mosio.json (mosio init creates a project)", dir.display());
        ensure!(
            strip_type(v["type"].as_str().unwrap_or("")) == "recipe",
            "E_REGISTRY_TYPE: only a recipe is pinned in a project; read {full} without --to"
        );
        let rev = record(dir, &full, &v, &format!("registry get {full}"))?;
        out["recorded"] = json!(true);
        out["revision"] = json!(rev);
    }
    Ok(out)
}

pub(super) fn entry(full: &str, v: &Value) -> Value {
    json!({ "recipe": full, "version": v["version"], "sha256": v["sha256"] })
}

/// Records the pin in `mosio.json` (`extensions."mosio.registry"."@recipes"`), as one revision.
pub(super) fn record(dir: &Path, full: &str, v: &Value, message: &str) -> Result<String> {
    revision::guarded(dir, &revision::Base::default(), |st| {
        let text = std::fs::read_to_string(dir.join("mosio.json")).context("reading mosio.json")?;
        let new_text = with_entry(&text, full, v)?;
        Project::parse_checked(&new_text, dir).context("E_REGISTRY_ADD: the project would no longer be valid")?;
        revision::atomic_write(dir, &dir.join("mosio.json"), new_text.as_bytes())?;
        write_lock(dir, full, v)?;
        write_snapshot(dir, full, v)?;
        Ok(st.commit(message)?.0.id)
    })
}
