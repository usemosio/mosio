//! `mosio registry add`: the registry lock, adding scenes and other items, and finding the project.

use super::*;

/// The second record of a pin: `.mosio/registry-lock.json`, written beside `mosio.json` and by nothing else, so an
/// author who rewrites the manifest by hand does not erase it. `mosio check` compares the two.
pub(super) const LOCK_FILE: &str = ".mosio/registry-lock.json";
pub(super) const LOCK_SCHEMA: &str = "mosio.registry-lock/1";

pub(super) fn read_lock(dir: &Path) -> Vec<Value> {
    std::fs::read_to_string(dir.join(LOCK_FILE))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v["recipes"].as_array().cloned())
        .unwrap_or_default()
}

pub(super) fn write_lock(dir: &Path, full: &str, v: &Value) -> Result<()> {
    let mut list = read_lock(dir);
    list.retain(|e| e["recipe"] != full);
    list.push(entry(full, v));
    list.sort_by(|a, b| a["recipe"].as_str().cmp(&b["recipe"].as_str()));
    let doc = json!({ "schema": LOCK_SCHEMA, "recipes": list });
    revision::atomic_write(dir, &dir.join(LOCK_FILE), (serde_json::to_string_pretty(&doc)? + "\n").as_bytes())
}

/// `W_REGISTRY_PIN_LOST`: a recipe pinned by `registry get --to` / `add` (recorded in the lock) that `mosio.json` no
/// longer lists, or lists with another version or hash. The fix is the command that records it again.
pub fn lock_issues(dir: &Path) -> Vec<crate::project::Issue> {
    let mut out = snapshot_issues(dir);
    out.extend(pin_lost_issues(dir));
    out
}

/// `W_REGISTRY_SNAPSHOT`: a pin in `mosio.json` whose snapshot is missing or does not match the pin. The fix restores the
/// exact version (from the registry, when it still hosts it).
pub(super) fn snapshot_issues(dir: &Path) -> Vec<crate::project::Issue> {
    let manifest: Value =
        std::fs::read_to_string(dir.join("mosio.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    manifest["extensions"][MANIFEST][RECIPES_KEY]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let id = p["recipe"].as_str()?;
            let e = read_snapshot(dir, id, p).err()?;
            let ver = p["version"].as_str().unwrap_or("");
            Some(crate::project::Issue {
                code: "W_REGISTRY_SNAPSHOT",
                message: format!("the pinned {id} {ver} has no usable snapshot, so `mosio registry get {id}` cannot read what this project was built with offline ({e})"),
                fix: format!("run `mosio registry get {id}@{ver} --to .` to restore the snapshot (`mosio registry get {id} --to .` pins the registry's newest instead)"),
            })
        })
        .collect()
}

pub(super) fn pin_lost_issues(dir: &Path) -> Vec<crate::project::Issue> {
    let lock = read_lock(dir);
    if lock.is_empty() {
        return Vec::new();
    }
    let manifest: Value =
        std::fs::read_to_string(dir.join("mosio.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    let pins = manifest["extensions"][MANIFEST][RECIPES_KEY].as_array().cloned().unwrap_or_default();
    lock.iter()
        .filter_map(|l| {
            let id = l["recipe"].as_str()?;
            let state = match pins.iter().find(|p| p["recipe"] == id) {
                None => "is no longer listed in mosio.json",
                Some(p) if p["sha256"] != l["sha256"] || p["version"] != l["version"] => "is listed in mosio.json with another version or hash",
                Some(_) => return None,
            };
            Some(crate::project::Issue {
                code: "W_REGISTRY_PIN_LOST",
                message: format!("the pin for {id} {state} (it was recorded in .mosio/registry-lock.json); a rewrite of mosio.json dropped extensions.\"mosio.registry\".\"@recipes\""),
                fix: format!("run `mosio registry get {id} --to .` to record it again, and keep extensions when you rewrite mosio.json"),
            })
        })
        .collect()
}

pub(super) fn with_entry(text: &str, full: &str, v: &Value) -> Result<String> {
    let mut m: Value = serde_json::from_str(text).context("parsing mosio.json")?;
    if m.get("extensions").is_none() {
        m["extensions"] = json!({});
    }
    ensure!(m["extensions"].is_object(), "E_MANIFEST: extensions is not an object");
    if !m["extensions"][MANIFEST].is_object() {
        m["extensions"][MANIFEST] = json!({});
    }
    let list = &mut m["extensions"][MANIFEST][RECIPES_KEY];
    if !list.is_array() {
        *list = json!([]);
    }
    let a = list.as_array_mut().unwrap();
    a.retain(|e| e["recipe"] != full);
    a.push(entry(full, v));
    Ok(serde_json::to_string_pretty(&m)? + "\n")
}

/// `mosio registry add @ns/name --to P` for a `mosio:scene` item: the same as adding a scene of the installed pack by bare
/// id. The item holds either the converted scene (a file with role `scene`, copied as it is) or the source HTML of a
/// HyperFrames item (role `source`, imported now). Optional item fields: `variables`, `demo_values`, `demo_background`,
/// `duration`, `webgl`, `plugins` (names; the files are `plugins/<name>.min.js` in the item, else those of the installed
/// pack). Fonts come from `registryDependencies` (`mosio:font` items); a family without one is reported as `W_REGISTRY_FONTS`.
pub(super) fn add_scene(ns: &Ns, name: &str, v: &Value, a: &crate::registry::AddArgs, lock: &Path) -> Result<Value> {
    let full = format!("{}/{name}", ns.name);
    let file = |role: &str| v["files"].as_array().into_iter().flatten().find(|f| f["role"] == role);
    let (f, converted) = match (file("scene"), file("source")) {
        (Some(f), _) => (f, true),
        (None, Some(f)) => (f, false),
        _ => bail!("E_REGISTRY_ITEM: {full} has no scene file (role \"scene\" or \"source\")"),
    };
    let html = f["content"].as_str().unwrap_or("").as_bytes().to_vec();
    let text_of = |path: &str| v["files"].as_array().into_iter().flatten().find(|f| f["path"] == path).and_then(|f| f["content"].as_str());
    let plugin_bytes = |n: &str| -> Result<Vec<u8>> {
        if let Some(t) = text_of(&format!("plugins/{n}.min.js")) {
            return Ok(t.as_bytes().to_vec());
        }
        // a failed automatic download keeps its own code (E_REGISTRY_OFFLINE, ...); anything else is "not installed"
        let pack = crate::registry::Pack::open_or_fetch(lock).map_err(|e| match crate::render::error_code(&e).as_deref() {
            Some(c) if c != "E_REGISTRY_NOT_INSTALLED" => e,
            _ => e.context(format!("E_REGISTRY_NOT_INSTALLED: the GSAP plugin {n} is not in {full}")),
        })?;
        std::fs::read(pack.plugins.join(format!("{n}.min.js")))
            .with_context(|| format!("E_REGISTRY_NOT_INSTALLED: the GSAP plugin {n} is not installed"))
    };
    let mut fonts = Fonts::default();
    collect_fonts(a.to, &v["registryDependencies"], 0, &mut vec![full.clone()], &mut fonts, &mut Vec::new())?;
    let font_file = |f: &str| -> Result<Vec<u8>> {
        fonts.bytes.get(f).cloned().with_context(|| format!("E_REGISTRY_FETCH: {full} has no font file {f}"))
    };
    let plugins = v["plugins"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(String::from)).collect();
    crate::registry::add_from(
        &crate::registry::Source {
            id: &full,
            default_scene: name,
            item: v,
            html,
            converted,
            plugins,
            fonts: fonts.faces.clone(),
            font_bytes: &font_file,
            plugin_bytes: &plugin_bytes,
            prov: if fonts.deps.is_empty() {
                json!({ "namespace": ns.name, "version": v["version"], "sha256": v["sha256"] })
            } else {
                json!({ "namespace": ns.name, "version": v["version"], "sha256": v["sha256"], "dependencies": fonts.deps })
            },
        },
        a,
    )
}

/// `mosio registry add @ns/name --to P`: a recipe's example project. Into an empty directory the example becomes the
/// project; into an existing project it is copied under `reference/<name>/` (never rendered). Either way the pin is
/// recorded. Nothing from the item is run.
pub fn add(id: &str, a: &crate::registry::AddArgs, lock: &Path) -> Result<Value> {
    let (ns, name) = resolve(id, Some(a.to))?;
    let mut v = add_resolved(&ns, &name, a, lock)?;
    directory::annotate(&ns, &mut v);
    Ok(v)
}

pub(super) fn add_resolved(ns: &Ns, name: &str, a: &crate::registry::AddArgs, lock: &Path) -> Result<Value> {
    let to = a.to;
    let (ns, name) = (ns.clone(), name.to_string());
    let (v, cached) = item(&ns, &name)?;
    let full = format!("{}/{name}", ns.name);
    if strip_type(v["type"].as_str().unwrap_or("")) == "skill" {
        return crate::regskill::add(&ns, &name, &v, a);
    }
    if !a.project_found {
        project_from(a.to)?;
    }
    if strip_type(v["type"].as_str().unwrap_or("")) == "scene" {
        ensure!(!a.dry_run && a.weights.is_empty(), "E_REGISTRY_ARGS: --dry-run and --weights are available for fonts only");
        return add_scene(&ns, &name, &v, a, lock);
    }
    if strip_type(v["type"].as_str().unwrap_or("")) == "font" {
        return add_font(&ns, &full, &v, cached, a);
    }
    ensure!(
        strip_type(v["type"].as_str().unwrap_or("")) == "recipe",
        "E_REGISTRY_TYPE: {full} is a {}; only recipes, scenes, fonts and skills are added from a namespace (mosio registry get reads a guide)",
        v["type"]
    );
    ensure!(!a.dry_run && a.weights.is_empty(), "E_REGISTRY_ARGS: --dry-run and --weights are available for fonts only");
    let examples: Vec<(&str, &str)> = v["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|f| f["role"] == "example")
        .filter_map(|f| Some((f["path"].as_str()?.strip_prefix("example/").unwrap_or(f["path"].as_str()?), f["content"].as_str()?)))
        .collect();
    ensure!(!examples.is_empty(), "E_REGISTRY_ITEM: {full} has no example project (a look only: read it with `mosio registry get`)");
    // the recipe's signature-craft helpers (`role: "helper"`): JS and CSS under shared/, which the example and the user's
    // own scenes load from /shared/... They go into the project itself, and into the reference copy so it renders too.
    let helpers: Vec<(&str, &str)> = v["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|f| f["role"] == "helper")
        .filter_map(|f| Some((f["path"].as_str()?, f["content"].as_str()?)))
        .collect();
    for (p, _) in &helpers {
        ensure!(
            p.starts_with("shared/") && !p.contains("..") && !p.contains('\\'),
            "E_REGISTRY_ITEM: helper {p} of {full} is not under shared/"
        );
    }
    // every example project of the item (the root one, `example-9x16/`, ...) loads them from its own /shared/
    let mut roots: Vec<&str> = examples.iter().filter_map(|e| e.0.strip_suffix("mosio.json")).collect();
    if roots.is_empty() {
        roots.push("");
    }
    let placed: Vec<(String, &str)> = roots.iter().flat_map(|r| helpers.iter().map(move |(p, c)| (format!("{r}{p}"), *c))).collect();
    let is_project = to.join("mosio.json").is_file();
    let (base, as_project) = if is_project { (to.join("reference").join(&name), false) } else { (to.to_path_buf(), true) };
    if as_project {
        let m = examples
            .iter()
            .find(|e| e.0 == "mosio.json")
            .with_context(|| format!("E_REGISTRY_ITEM: the example of {full} has no mosio.json"))?;
        Project::parse_checked(m.1, to).context("E_REGISTRY_ITEM: the example project is not a valid Mosio project")?;
    }
    for p in examples.iter().map(|e| e.0).chain(placed.iter().map(|h| h.0.as_str())) {
        ensure!(!base.join(p).exists(), "E_REGISTRY_TARGET_EXISTS: {} already exists; nothing was written", base.join(p).display());
    }
    // fonts the recipe depends on go to assets/fonts of the example (a file already there must be the same bytes)
    let mut fonts = Fonts::default();
    collect_fonts(to, &v["registryDependencies"], 0, &mut vec![full.clone()], &mut fonts, &mut Vec::new())?;
    for (file, bytes) in &fonts.bytes {
        let dest = base.join("assets/fonts").join(file);
        ensure!(
            !dest.exists() || std::fs::read(&dest).is_ok_and(|b| b == *bytes),
            "E_REGISTRY_TARGET_EXISTS: {} already exists with other content; nothing was written",
            dest.display()
        );
    }
    // the target directory is the operator's choice (made if new); everything below it is written without following links
    std::fs::create_dir_all(to)?;
    for (p, c) in &examples {
        let dest = base.join(p);
        // atomic_write creates the parent directories itself, without following links below the project
        revision::atomic_write(to, &dest, c.as_bytes())?;
    }
    for (p, c) in &placed {
        revision::atomic_write(to, &base.join(p), c.as_bytes())?;
    }
    let mut copied: Vec<String> = examples
        .iter()
        .map(|e| e.0)
        .chain(placed.iter().map(|h| h.0.as_str()))
        .map(|p| base.join(p).strip_prefix(to).unwrap_or(&base).display().to_string())
        .collect();
    // into an existing project the helpers also land in its own shared/ (listed in "shared"); a copy the user already has
    // is kept as it is, since they may have changed it
    let (mut installed, mut kept) = (Vec::new(), Vec::new());
    if is_project && !helpers.is_empty() {
        for (p, c) in &helpers {
            let dest = to.join(p);
            match std::fs::read(&dest) {
                Ok(b) if b == c.as_bytes() => installed.push(p.to_string()),
                Ok(_) => kept.push(p.to_string()),
                Err(_) => {
                    revision::atomic_write(to, &dest, c.as_bytes())?;
                    installed.push(p.to_string());
                    copied.push(p.to_string());
                }
            }
        }
        let text = std::fs::read_to_string(to.join("mosio.json")).context("reading mosio.json")?;
        let mut m: Value = serde_json::from_str(&text).context("mosio.json")?;
        if m.get("shared").is_none() {
            m["shared"] = json!([]);
        }
        let list = m["shared"].as_array_mut().context("E_MANIFEST: shared is not a list")?;
        let before = list.len();
        for p in installed.iter().chain(kept.iter()) {
            if !list.iter().any(|x| x == p.as_str()) {
                list.push(json!(p));
            }
        }
        if list.len() != before {
            let new_text = serde_json::to_string_pretty(&m)? + "\n";
            Project::parse_checked(&new_text, to).context("E_REGISTRY_ADD: the project would no longer be valid")?;
            revision::atomic_write(to, &to.join("mosio.json"), new_text.as_bytes())?;
        }
    }
    for (file, bytes) in &fonts.bytes {
        let dest = base.join("assets/fonts").join(file);
        if !dest.exists() {
            revision::atomic_write(to, &dest, bytes)?;
            copied.push(dest.strip_prefix(to).unwrap_or(&dest).display().to_string());
        }
    }
    let rev = record(to, &full, &v, &format!("registry add {full}"))?;
    // what `registry get --to` gives, so one command is enough: the pin and its snapshot are written (record), the guide is printed
    let mut text = format!("{GET_HEADER}\n\n# {full} {} ({})\n", v["version"].as_str().unwrap_or("?"), v["license"].as_str().unwrap_or(""));
    let read = append_text_files(&mut text, &v);
    Ok(json!({ "ok": true, "id": full, "version": v["version"], "license": v["license"], "sha256": v["sha256"], "cached": cached,
               "copied": copied, "font_dependencies": fonts.deps,
               "helpers": helpers.iter().map(|h| h.0).collect::<Vec<_>>(), "helpers_kept": kept,
               "recorded": true, "header": GET_HEADER, "text": text, "files": read,
               "as_project": as_project, "revision": rev,
               "next": if as_project { "mosio check, then adapt the scenes to the brief (the example is a reference, not the video)" }
                       else { "read reference/<name>/ for the look (mosio stills reference/<name> shows it); reproduce its techniques with the brief's content, then mosio check" } }))
}

/// The nearest directory at or above `start` that holds a `mosio.json`.
pub fn find_project(start: &Path) -> Option<PathBuf> {
    let start = std::path::absolute(start).ok()?;
    start.ancestors().find(|d| d.join("mosio.json").is_file()).map(Path::to_path_buf)
}

/// Where `add` writes when `--to` is not given: the project the current directory belongs to.
pub fn project_from_cwd() -> Result<PathBuf> {
    project_from(&std::env::current_dir().context("E_REGISTRY_NOT_A_PROJECT: cannot read the current directory")?)
}

pub(super) fn project_from(start: &Path) -> Result<PathBuf> {
    find_project(start).with_context(|| {
        format!(
            "E_REGISTRY_NOT_A_PROJECT: no mosio.json in {} or any directory above it; run `mosio init <dir>` to create a project and run this from inside it, or pass --to <dir>",
            start.display()
        )
    })
}

/// A name is explicit when it carries its own namespace (`@ns/name`) or is `owner/repo/name`.
pub fn is_explicit(name: &str) -> bool {
    name.starts_with('@') || name.contains('/')
}

/// The ids a short name is tried as, in order: `@mosio/<name>`, the bare id of the older pack, then (for `font-*`)
/// `@gfonts/<name>`. An explicit name is tried as written and nothing else.
pub fn candidates(name: &str) -> Vec<String> {
    if is_explicit(name) {
        return vec![name.to_string()];
    }
    let mut v = vec![format!("{BUILTIN_NS}/{name}"), name.to_string()];
    if name.starts_with("font-") {
        v.push(format!("{GFONTS_NS}/{name}"));
    }
    v
}

/// Runs `try_one` over `candidates(name)`; only an `E_REGISTRY_NOT_FOUND` moves on to the next, any other error stops (a
/// found item that cannot be installed is not a reason to install another one). Returns the id that answered.
pub fn resolve_short<T>(name: &str, try_one: &mut dyn FnMut(&str) -> Result<T>) -> Result<(String, T)> {
    let cands = candidates(name);
    let mut first: Option<anyhow::Error> = None;
    for c in &cands {
        match try_one(c) {
            Ok(v) => return Ok((c.clone(), v)),
            Err(e) if e.to_string().starts_with("E_REGISTRY_NOT_FOUND") => {
                first.get_or_insert(e);
            }
            Err(e) => return Err(e),
        }
    }
    let why = first.map(|e| format!(" ({})", e.to_string().trim_start_matches("E_REGISTRY_NOT_FOUND: "))).unwrap_or_default();
    bail!("E_REGISTRY_NOT_FOUND: no registry item {name:?}; tried {}{why}; `mosio search {name}` finds close ones", cands.join(", "))
}
