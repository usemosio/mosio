use super::*;

// ---- publishing rules ------------------------------------------------------------------------------------------

/// Item types a person may publish on Mosio.
pub(crate) const PUBLISH_TYPES: &[&str] = &["mosio:recipe", "mosio:scene", "mosio:guide", "mosio:skill"];
/// Extensions refused whatever the content: native programs, WebAssembly, Blender scenes and archives (they hide content).
pub(super) const PUBLISH_DENY: &[&str] = &[
    "exe", "dll", "so", "dylib", "bin", "o", "a", "obj", "class", "pyc", "pyo", "node", "msi", "app", "blend", "wasm", "zip", "tar", "gz",
    "tgz", "bz2", "xz", "7z", "rar", "zst", "jar", "war", "apk", "deb", "rpm", "dmg", "iso", "whl", "egg",
];
/// The most bytes of files one published version may hold (a single file at most 50 MB).
pub(crate) const PUBLISH_MAX_BYTES: u64 = 100 << 20;
pub(crate) const PUBLISH_MAX_FILE: u64 = 50 << 20;

pub(super) fn asks_trust(v: &Value) -> bool {
    match v {
        Value::Object(m) => m.iter().any(|(k, x)| k == "trust" || (k == "sandbox" && x == &Value::Bool(false)) || asks_trust(x)),
        Value::Array(a) => a.iter().any(asks_trust),
        _ => false,
    }
}

/// What `mosio registry publish` requires beyond `build`: the same rules the cloud enforces, so a refusal shows up before
/// the upload. Scripts are allowed (they are listed and never run); native programs, archives and a request for trust are not; strict semver.
pub(crate) fn publish_problems(doc: &Value) -> Vec<Problem> {
    let name = doc["name"].as_str().unwrap_or("?");
    let mut ps = vec![];
    let t = doc["type"].as_str().unwrap_or("");
    if !PUBLISH_TYPES.contains(&t) {
        ps.push(prob("E_REGISTRY_TYPE", name, format!("type {t:?} cannot be published"), "publish recipes, scenes, guides or skills"));
    }
    let semver = doc["version"].as_str().is_some_and(|v| {
        let p: Vec<&str> = v.split('.').collect();
        p.len() == 3
            && p.iter()
                .all(|x| !x.is_empty() && x.len() <= 9 && x.bytes().all(|b| b.is_ascii_digit()) && (*x == "0" || !x.starts_with('0')))
    });
    if !semver {
        ps.push(prob(
            "E_REGISTRY_VERSION",
            name,
            "the version must be MAJOR.MINOR.PATCH",
            "set `version` to 1.0.0 style (no pre-release part)",
        ));
    }
    if name == "registry" {
        ps.push(prob("E_REGISTRY_NAME", name, "`registry` would shadow registry.json", "pick another name"));
    }
    let mut meta = doc.clone();
    if let Some(o) = meta.as_object_mut() {
        o.remove("files");
    }
    if asks_trust(&meta) {
        ps.push(prob(
            "E_REGISTRY_TRUST",
            name,
            "the item asks for `trust` (or sandbox: false); a published item never runs outside the render sandbox",
            "remove the `trust` setting",
        ));
    }
    let mut total = 0u64;
    for f in doc["files"].as_array().into_iter().flatten() {
        let p = f["path"].as_str().unwrap_or("");
        let base = p.rsplit('/').next().unwrap_or(p);
        let ext = base.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
        let size = f["size"].as_u64().unwrap_or(0);
        if ext.as_deref().is_some_and(|e| PUBLISH_DENY.contains(&e)) {
            ps.push(prob(
                "E_REGISTRY_FILETYPE",
                format!("{name}/{p}"),
                "native programs, WebAssembly, Blender scenes and archives cannot be published (scripts, data, media and fonts can)",
                "remove the file",
            ));
        } else if ext.as_deref() == Some("json")
            && f["encoding"] != "base64"
            && f["content"].as_str().and_then(|c| serde_json::from_str::<Value>(c).ok()).is_some_and(|j| asks_trust(&j))
        {
            ps.push(prob("E_REGISTRY_TRUST", format!("{name}/{p}"), "the file asks for `trust`", "remove the `trust` setting"));
        }
        if size > PUBLISH_MAX_FILE {
            ps.push(prob(
                "E_REGISTRY_SIZE",
                format!("{name}/{p}"),
                format!("the file is {size} bytes; at most {PUBLISH_MAX_FILE}"),
                "shrink or host it elsewhere",
            ));
        }
        total += size;
    }
    if total > PUBLISH_MAX_BYTES {
        ps.push(prob(
            "E_REGISTRY_SIZE",
            name,
            format!("the files add up to {total} bytes; a published version is at most {PUBLISH_MAX_BYTES}"),
            "split it or shrink the files",
        ));
    }
    ps
}
