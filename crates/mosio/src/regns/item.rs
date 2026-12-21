//! Loading and validating registry documents: the index, items, their files and font faces.

use super::*;

/// Reads `<name>.json` (`registry` for the index): from the network, writing the cache; or from the cache when the
/// network fails. Returns the parsed document and whether it came from the cache.
pub(super) fn load(ns: &Ns, name: &str, check: impl Fn(&Value) -> Result<()>) -> Result<(Value, bool)> {
    let cached = cache_dir(ns).join(format!("{name}.json"));
    let online = fetch_text(ns, name).and_then(|t| {
        let v: Value = serde_json::from_str(&t).with_context(|| format!("E_REGISTRY_FORMAT: {} {name}.json is not JSON", ns.name))?;
        check(&v)?;
        Ok((v, t))
    });
    match online {
        Ok((v, t)) => {
            if std::fs::create_dir_all(cache_dir(ns)).is_ok() {
                let _ = std::fs::write(&cached, t);
            }
            Ok((v, false))
        }
        // a bad document is an error, not a reason to fall back; only a failed read is
        Err(e) if !e.to_string().starts_with("E_REGISTRY_OFFLINE") => Err(e),
        Err(e) => {
            let t = std::fs::read_to_string(&cached).map_err(|_| e)?;
            let v: Value = serde_json::from_str(&t).context("E_REGISTRY_FORMAT: the cached copy is not JSON")?;
            check(&v)?;
            Ok((v, true))
        }
    }
}

pub(super) fn type_name(t: &str) -> Option<&str> {
    let s = t.strip_prefix("mosio:")?;
    KNOWN_TYPES.contains(&s).then_some(s)
}

pub(super) fn check_index(v: &Value) -> Result<()> {
    ensure!(v["items"].is_array(), "E_REGISTRY_FORMAT: registry.json has no items array");
    Ok(())
}

/// The hash an item carries: SHA-256 over its files in path order (bytes). An inline file adds `path NUL content NUL`; a
/// file referenced by URL adds `path NUL url NUL sha256 NUL`, so the hash pins the URL and the bytes it must serve.
pub fn item_sha256(files: &[Value]) -> String {
    let mut fs: Vec<&Value> = files.iter().collect();
    fs.sort_by(|a, b| a["path"].as_str().unwrap_or("").as_bytes().cmp(b["path"].as_str().unwrap_or("").as_bytes()));
    let mut h = Sha256::new();
    for f in fs {
        h.update(f["path"].as_str().unwrap_or("").as_bytes());
        h.update([0]);
        let tail = if is_url_file(f) { [f["url"].as_str(), f["sha256"].as_str()] } else { [f["content"].as_str(), None] };
        for t in tail.into_iter().flatten() {
            h.update(t.as_bytes());
            h.update([0]);
        }
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// A file the item references by URL instead of carrying it (`url`, `sha256`, `size`; no `content`).
pub(super) fn is_url_file(f: &Value) -> bool {
    f.get("url").is_some()
}

pub(crate) fn safe_path(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 200
        && !p.starts_with('/')
        && p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '-' | '@' | '+' | ','))
        && p.split('/').all(|s| !s.is_empty() && s != "." && s != ".." && !s.starts_with('.'))
}

/// An item document, checked: known type, a licence, safe file paths and a matching sha256. Returns nothing: the
/// document is plain data.
pub fn validate_item(v: &Value, name: &str) -> Result<()> {
    ensure!(v["name"] == name, "E_REGISTRY_FORMAT: {name}.json names itself {}", v["name"]);
    let t = v["type"].as_str().unwrap_or("");
    ensure!(
        type_name(t).is_some(),
        "E_REGISTRY_TYPE: {name} has type {t:?}; known: {}",
        KNOWN_TYPES.iter().map(|k| format!("mosio:{k}")).collect::<Vec<_>>().join(", ")
    );
    ensure!(
        v["license"].as_str().is_some_and(|l| !l.trim().is_empty()),
        "E_REGISTRY_LICENSE: {name} declares no license; an item without a license is not read"
    );
    let files = v["files"].as_array().with_context(|| format!("E_REGISTRY_FORMAT: {name} has no files array"))?;
    ensure!(!files.is_empty() && files.len() <= MAX_FILES, "E_REGISTRY_FORMAT: {name} must have 1-{MAX_FILES} files");
    let mut total = 0usize;
    for f in files {
        let p = f["path"].as_str().unwrap_or("");
        ensure!(safe_path(p), "E_REGISTRY_PATH: {name} has an unsafe file path {p:?}");
        if is_url_file(f) {
            validate_url_file(f, name, p, if v["type"] == "mosio:skill" { MAX_URL_FILE } else { MAX_URL_FILE_MEM })?;
            continue;
        }
        let c = f["content"].as_str().with_context(|| format!("E_REGISTRY_FORMAT: {name} file {p} has no text content"))?;
        match f["encoding"].as_str() {
            None | Some("utf8") => {}
            Some("base64") => {
                decode_file(c).with_context(|| format!("E_REGISTRY_FORMAT: {name} file {p}"))?;
            }
            Some(e) => bail!("E_REGISTRY_FORMAT: {name} file {p} has encoding {e:?}; known: utf8, base64"),
        }
        total += c.len();
    }
    ensure!(total <= MAX_BYTES, "E_REGISTRY_FORMAT: {name} is larger than {MAX_BYTES} bytes");
    if let Some(d) = v.get("registryDependencies") {
        let l = d.as_array().with_context(|| format!("E_REGISTRY_DEPENDENCY: {name} registryDependencies is not a list"))?;
        ensure!(l.len() <= MAX_DEPS, "E_REGISTRY_DEPENDENCY: {name} lists more than {MAX_DEPS} dependencies");
        for x in l {
            let id = x.as_str().unwrap_or("");
            ensure!(
                id.strip_prefix('@')
                    .and_then(|r| r.split_once('/'))
                    .is_some_and(|(n, i)| NS_NAME.is_match(&format!("@{n}")) && ITEM.is_match(i)),
                "E_REGISTRY_DEPENDENCY: {name} depends on {id:?}; write dependencies as @namespace/name"
            );
        }
    }
    if strip_type(t) == "font" {
        validate_font(v, name, files)?;
    }
    let want = v["sha256"].as_str().unwrap_or("");
    ensure!(!want.is_empty(), "E_REGISTRY_HASH: {name} carries no sha256");
    let got = item_sha256(files);
    ensure!(want.eq_ignore_ascii_case(&got), "E_REGISTRY_HASH: {name} has sha256 {got}, its document says {want}; nothing was read");
    Ok(())
}

/// The shape of a URL file: `url` (a string), `sha256` (64 hex), `size` (1..=16 MiB), and neither `content` nor `encoding`.
/// Where the URL may point is checked when the file is fetched (`face_url_ok`), because it depends on the namespace.
pub(super) fn validate_url_file(f: &Value, name: &str, p: &str, max: usize) -> Result<()> {
    let bad = |m: &str| anyhow::anyhow!("E_REGISTRY_FORMAT: {name} file {p} {m}");
    ensure!(f.get("content").is_none() && f.get("encoding").is_none(), "{}", bad("has a url and also content or encoding"));
    ensure!(f["url"].as_str().is_some_and(|u| !u.is_empty() && u.len() <= 500), "{}", bad("has a url that is not a short text"));
    ensure!(
        f["sha256"].as_str().is_some_and(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))),
        "{}",
        bad("has no lowercase hex sha256 for its url")
    );
    ensure!(
        f["size"].as_u64().is_some_and(|n| (1..=max as u64).contains(&n)),
        "{}",
        bad(&format!("has no size between 1 and {max} bytes"))
    );
    Ok(())
}

/// `host[:port]` of an `https://` URL (no userinfo), parsed as a URL and not cut as text; `None` for anything else.
pub(crate) fn authority_of(url: &str) -> Option<String> {
    let u: ureq::http::Uri = url.parse().ok()?;
    let a = u.authority()?;
    (u.scheme_str() == Some("https") && !a.as_str().contains('@') && !a.host().is_empty()).then(|| a.as_str().to_string())
}

/// May `ns` download `url`? Always `https://raw.githubusercontent.com/<path>` with a plain path (letters, digits, `._-/`
/// and `%XX`, no `..`, no query or fragment, no userinfo or port); `@gfonts` only below `/google/fonts/<40 hex>/`. A
/// namespace read from a `file://` URL (the owner's own local copy) may also name `file://` files.
pub(super) fn face_url_ok(ns: &Ns, url: &str) -> Result<()> {
    if url.starts_with("file://") {
        ensure!(ns.allow_file, "E_REGISTRY_FETCH: {} may not use a file:// url ({url})", ns.name);
        return Ok(());
    }
    let refuse = |why: &str| anyhow::anyhow!("E_REGISTRY_FETCH: {} refused the file url {url}: {why}", ns.name);
    if ns.origin == "hosted" {
        // a file the cloud holds for this handle: `https://<the registry's own host>/r/@handle/blobs/<sha256>` (the hash is
        // checked on download). The host is the one the item itself was read from, compared exactly.
        let tail = format!("/r/{}/blobs/", ns.name);
        let own = authority_of(&ns.template);
        let blob = url.strip_prefix("https://").and_then(|r| r.split_once(&tail)).filter(|(host, sha)| {
            !host.is_empty()
                && !host.contains(['/', '@', '?', '#'])
                && own.as_deref().is_some_and(|o| o.eq_ignore_ascii_case(host))
                && sha.len() == 64
                && sha.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        });
        if blob.is_some() {
            return Ok(());
        }
        if url.contains(&tail) {
            return Err(refuse(&format!("a file of {} must be served by {} itself", ns.name, own.as_deref().unwrap_or("its registry"))));
        }
    }
    let path =
        url.strip_prefix(&format!("https://{FACE_HOST}/")).ok_or_else(|| refuse(&format!("only https://{FACE_HOST}/ is allowed")))?;
    let path = format!("/{path}");
    ensure!(
        path.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/' | b'%' | b'+')),
        "{}",
        refuse("the path has a character other than letters, digits and ._-/%+")
    );
    let low = path.to_ascii_lowercase();
    ensure!(
        !path.split('/').any(|s| s == ".." || s == ".")
            && !low.contains("%2e")
            && !low.contains("%2f")
            && !low.contains("%5c")
            && !path.contains("//"),
        "{}",
        refuse("the path climbs or hides a separator")
    );
    if ns.google_fonts_only {
        let ok = path.strip_prefix("/google/fonts/").is_some_and(|r| {
            r.split_once('/').is_some_and(|(sha, rest)| {
                sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) && !rest.is_empty()
            })
        });
        ensure!(ok, "{}", refuse("@gfonts files must be under /google/fonts/<40-hex commit>/"));
    }
    Ok(())
}

/// The bytes of a `base64` file. The text must be canonical standard base64 (no line breaks, padded), so one file has
/// one spelling and the item hash (which covers the text as written) pins the bytes.
pub(super) fn decode_file(c: &str) -> Result<Vec<u8>> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    ensure!(c.len() <= MAX_BINARY_FILE / 3 * 4 + 4, "a binary file is larger than {MAX_BINARY_FILE} bytes");
    let b = STANDARD.decode(c).map_err(|e| anyhow::anyhow!("is not valid base64 ({e})"))?;
    ensure!(b.len() <= MAX_BINARY_FILE, "a binary file is larger than {MAX_BINARY_FILE} bytes");
    ensure!(STANDARD.encode(&b) == c, "base64 is not canonical (standard alphabet, padded, no whitespace)");
    Ok(b)
}

/// A `mosio:font` item: `family` and `faces` (`path` of a base64 woff2 file under `fonts/`, CSS `weight`, optional
/// `style` and per-face `family`). The licence is required for every item and names the font's own licence (OFL-1.1...).
pub(super) fn validate_font(v: &Value, name: &str, files: &[Value]) -> Result<()> {
    ensure!(v["family"].as_str().is_some_and(|f| !f.trim().is_empty()), "E_REGISTRY_FORMAT: font {name} has no family");
    let family = v["family"].as_str().unwrap_or("");
    ensure!(
        family.len() <= 100 && !family.chars().any(|c| c.is_control() || matches!(c, '"' | '\\' | '{' | '}' | ';' | '<' | '>')),
        "E_REGISTRY_FORMAT: font {name} family {family:?} has a character that cannot go in CSS (no quotes, backslash, braces, semicolon, angle brackets or control characters)"
    );
    validate_font_meta(v, name)?;
    let faces = v["faces"].as_array().filter(|f| !f.is_empty() && f.len() <= MAX_FACES);
    let faces = faces.with_context(|| format!("E_REGISTRY_FORMAT: font {name} needs 1-{MAX_FACES} faces"))?;
    for fc in faces {
        let p = fc["path"].as_str().unwrap_or("");
        let file = p.strip_prefix("fonts/").filter(|f| !f.contains('/') && FACE_EXTS.iter().any(|e| f.ends_with(e)));
        ensure!(
            file.is_some(),
            "E_REGISTRY_FORMAT: font {name} face {p:?} must be fonts/<file>.woff2 (inline) or fonts/<file>.ttf / .otf (by url)"
        );
        let f = files
            .iter()
            .find(|f| f["path"] == p)
            .with_context(|| format!("E_REGISTRY_FORMAT: font {name} face {p} is not a file of the item"))?;
        if p.ends_with(".woff2") {
            ensure!(f["encoding"] == "base64", "E_REGISTRY_FORMAT: font {name} face {p} is not a base64 file of the item");
            let bytes = decode_file(f["content"].as_str().unwrap_or(""))?;
            ensure!(bytes.starts_with(b"wOF2"), "E_REGISTRY_FORMAT: font {name} file {p} is not a woff2 file");
        } else {
            // the bytes are checked (sha256, then the sfnt magic) when the file is fetched
            ensure!(is_url_file(f), "E_REGISTRY_FORMAT: font {name} face {p} (.ttf/.otf) must be a file with a url, sha256 and size");
        }
        let w = fc["weight"].as_str().unwrap_or("400");
        ensure!(FONT_WEIGHT.is_match(w), "E_REGISTRY_FORMAT: font {name} face {p} has weight {w:?} (use 400 or a range such as 100 900)");
        let st = fc["style"].as_str().unwrap_or("normal");
        ensure!(FONT_STYLES.contains(&st), "E_REGISTRY_FORMAT: font {name} face {p} has style {st:?} (use normal, italic or oblique)");
    }
    Ok(())
}

pub(super) const FACE_EXTS: &[&str] = &[".woff2", ".ttf", ".otf"];
pub(super) const FONT_STYLES: &[&str] = &["normal", "italic", "oblique"];
pub(super) static SUBSET: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^[a-z0-9][a-z0-9-]{0,23}$").unwrap());

/// The optional search metadata of a font item (also carried by its `registry.json` entry): `category` (serif, slab,
/// grotesk, mono, handwritten, display, condensed, rounded...), `tags` (mood, era, use), `subsets` (latin, latin-ext...)
/// and `variable` (bool). None is required; when present each must have its type.
pub(super) fn validate_font_meta(v: &Value, name: &str) -> Result<()> {
    let bad = |f: &str, want: &str| anyhow::anyhow!("E_REGISTRY_FORMAT: font {name} has {f} that is not {want}");
    if let Some(c) = v.get("category") {
        ensure!(c.as_str().is_some_and(|c| !c.trim().is_empty() && c.len() <= 40), "{}", bad("a category", "a short text"));
    }
    if let Some(x) = v.get("variable") {
        ensure!(x.is_boolean(), "{}", bad("variable", "true or false"));
    }
    if let Some(t) = v.get("tags") {
        let ok =
            t.as_array().is_some_and(|a| a.len() <= 32 && a.iter().all(|x| x.as_str().is_some_and(|s| !s.is_empty() && s.len() <= 40)));
        ensure!(ok, "{}", bad("tags", "a list of short texts"));
    }
    if let Some(t) = v.get("subsets") {
        let ok = t.as_array().is_some_and(|a| a.len() <= 32 && a.iter().all(|x| x.as_str().is_some_and(|s| SUBSET.is_match(s))));
        ensure!(ok, "{}", bad("subsets", "a list such as [\"latin\", \"latin-ext\"]"));
    }
    Ok(())
}

/// Font files and faces gathered from `registryDependencies`, in the order `add` declares them.
#[derive(Default)]
pub(super) struct Fonts {
    /// (family, file, weight), sorted by family then file like the pack's own list
    pub(super) faces: Vec<(String, String, String)>,
    pub(super) bytes: std::collections::BTreeMap<String, Vec<u8>>,
    /// one record per font item: item, version, sha256 (written to the manifest next to the scene)
    pub(super) deps: Vec<Value>,
}

/// Walks `registryDependencies` (cycles refused, depth <= MAX_DEP_DEPTH, at most MAX_DEPS items). Only `mosio:font`
/// items can be dependencies; each is read through the same cache and hash check as any item.
pub(super) fn collect_fonts(
    project: &Path,
    deps: &Value,
    depth: usize,
    stack: &mut Vec<String>,
    out: &mut Fonts,
    seen: &mut Vec<String>,
) -> Result<()> {
    for id in deps.as_array().into_iter().flatten().filter_map(Value::as_str) {
        let (ns, name) = resolve(id, Some(project)).with_context(|| format!("E_REGISTRY_DEPENDENCY: cannot resolve {id}"))?;
        let full = format!("{}/{name}", ns.name);
        ensure!(!stack.contains(&full), "E_REGISTRY_DEPENDENCY: dependency cycle {} -> {full}", stack.join(" -> "));
        ensure!(depth < MAX_DEP_DEPTH, "E_REGISTRY_DEPENDENCY: {full} is more than {MAX_DEP_DEPTH} levels deep");
        if seen.contains(&full) {
            continue;
        }
        ensure!(seen.len() < MAX_DEPS, "E_REGISTRY_DEPENDENCY: more than {MAX_DEPS} dependencies");
        seen.push(full.clone());
        let (v, _) = item(&ns, &name).with_context(|| format!("E_REGISTRY_DEPENDENCY: {full} could not be read"))?;
        ensure!(
            strip_type(v["type"].as_str().unwrap_or("")) == "font",
            "E_REGISTRY_DEPENDENCY: {full} is a {}; only mosio:font items can be dependencies",
            v["type"]
        );
        stack.push(full.clone());
        collect_fonts(project, &v["registryDependencies"], depth + 1, stack, out, seen)?;
        stack.pop();
        let family = v["family"].as_str().unwrap_or("").to_string();
        for fc in v["faces"].as_array().into_iter().flatten() {
            let p = fc["path"].as_str().unwrap_or("");
            let file = p.strip_prefix("fonts/").unwrap_or(p).to_string();
            let f = v["files"].as_array().into_iter().flatten().find(|f| f["path"] == p).context("font file")?;
            let b = file_bytes(&ns, f)?;
            match out.bytes.get(&file) {
                Some(old) => ensure!(*old == b, "E_REGISTRY_DEPENDENCY: two font items ship different bytes for {file}"),
                None => {
                    out.bytes.insert(file.clone(), b);
                }
            }
            let t = (fc["family"].as_str().unwrap_or(&family).to_string(), file, fc["weight"].as_str().unwrap_or("400").to_string());
            if !out.faces.contains(&t) {
                out.faces.push(t);
            }
        }
        out.deps.push(json!({ "item": full, "version": v["version"], "sha256": v["sha256"] }));
    }
    out.faces.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    Ok(())
}

pub(crate) fn item(ns: &Ns, name: &str) -> Result<(Value, bool)> {
    let ok = |v: &Value| -> Result<()> {
        validate_item(v, name)?;
        v["files"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|f| is_url_file(f))
            .try_for_each(|f| face_url_ok(ns, f["url"].as_str().unwrap_or("")))
    };
    load(ns, name, ok).map_err(|e| {
        let m = e.to_string();
        if m.starts_with("E_REGISTRY_OFFLINE") && ns.origin == "hosted" {
            anyhow::anyhow!(
                "E_REGISTRY_NOT_FOUND: {}/{name} is not available: it is waiting for review (menunggu review) or does not exist. The publisher can check `mosio registry status {}/{name}` ({m})",
                ns.name,
                ns.name
            )
        } else if m.starts_with("E_REGISTRY_OFFLINE") {
            anyhow::anyhow!("E_REGISTRY_NOT_FOUND: {}/{name} could not be read ({m})", ns.name)
        } else {
            e
        }
    })
}
