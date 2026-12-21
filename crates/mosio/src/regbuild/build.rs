//! Assembling items from the source and `build`.

use super::*;

pub(super) fn assemble(r: Raw, src: &Source, ps: &mut Vec<Problem>) -> Option<Value> {
    let before = ps.len();
    if !KEBAB.is_match(&r.name) || r.name.len() > 64 {
        ps.push(prob(
            "E_REGISTRY_BUILD_NAME",
            r.at.clone(),
            format!("name {:?} is not kebab-case (lowercase letters and digits joined by single dashes, at most 64)", r.name),
            "rename the file or folder, e.g. paper-popup",
        ));
        return None;
    }
    let mut it = Map::new();
    for (k, v) in &r.meta {
        if !META_KEYS.contains(&k.as_str()) {
            continue;
        }
        let v = if LIST_KEYS.contains(&k.as_str()) && v.is_string() {
            Value::Array(v.as_str().unwrap().split(',').map(|s| json!(s.trim())).filter(|s| s.as_str() != Some("")).collect())
        } else if k == "duration" && v.is_string() {
            v.as_str().and_then(|s| s.parse::<f64>().ok()).map_or(v.clone(), |n| json!(n))
        } else {
            v.clone()
        };
        it.insert(k.clone(), v);
    }
    it.insert("name".into(), json!(r.name));
    it.insert("type".into(), json!(r.kind));
    it.entry("title").or_insert_with(|| json!(r.name));
    it.entry("description").or_insert_with(|| json!(""));
    it.entry("version").or_insert_with(|| json!("1.0.0"));
    if !it["version"].as_str().is_some_and(|v| VERSION.is_match(v)) {
        ps.push(prob("E_REGISTRY_BUILD_SOURCE", r.at.clone(), "version is not a short text of letters, digits and . + _ -", "use 1.0.0"));
    }
    if !it.contains_key("license")
        && let Some(l) = &src.license
        && r.kind != "mosio:font"
    {
        it.insert("license".into(), json!(l));
    }
    if !it.contains_key("author")
        && let Some(a) = &src.author
    {
        it.insert("author".into(), json!(a));
    }
    // files
    if r.files.is_empty() || r.files.len() > regns::MAX_FILES {
        ps.push(prob(
            "E_REGISTRY_BUILD_SIZE",
            r.at.clone(),
            format!("has {} files; an item has 1 to {}", r.files.len(), regns::MAX_FILES),
            "add the item's files, or split a large item",
        ));
    }
    let mut files = vec![];
    let mut total = 0usize;
    for (p, b) in &r.files {
        let ext = p.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        let text = if BINARY_EXTS.contains(&ext.as_str()) { None } else { std::str::from_utf8(b).ok().filter(|t| !t.contains('\0')) };
        let (content, enc) = match text {
            Some(t) => (t.to_string(), None),
            None => {
                if b.len() > regns::MAX_BINARY_FILE {
                    ps.push(prob(
                        "E_REGISTRY_BUILD_SIZE",
                        format!("{}/{p}", r.at),
                        format!("binary file is {} bytes; at most {}", b.len(), regns::MAX_BINARY_FILE),
                        "subset or compress it (a latin woff2 is 20-120 KB)",
                    ));
                    continue;
                }
                (STANDARD.encode(b), Some("base64"))
            }
        };
        total += content.len();
        let mut f = json!({ "path": p, "role": role_of(p), "content": content, "sha256": sha_hex(b), "size": b.len() });
        if let Some(e) = enc {
            f["encoding"] = json!(e);
        }
        files.push(f);
    }
    if total > regns::MAX_BYTES {
        ps.push(prob(
            "E_REGISTRY_BUILD_SIZE",
            r.at,
            format!("is {total} bytes; an item is at most {}", regns::MAX_BYTES),
            "split it or shrink the files",
        ));
    }
    if ps.len() > before {
        return None;
    }
    files.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
    it.insert("sha256".into(), json!(regns::item_sha256(&files)));
    it.insert("files".into(), Value::Array(files));
    Some(Value::Object(it))
}

/// Keys in sorted order at every level (the output must not depend on how the document was assembled).
pub(super) fn sorted(v: &Value) -> Value {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            let mut o = Map::new();
            for k in keys {
                o.insert(k.clone(), sorted(&m[k]));
            }
            Value::Object(o)
        }
        Value::Array(a) => Value::Array(a.iter().map(sorted).collect()),
        x => x.clone(),
    }
}

pub(super) fn pretty(v: &Value) -> String {
    let mut s = serde_json::to_string_pretty(&sorted(v)).unwrap_or_default();
    s.push('\n');
    s
}

pub fn build(dir: &Path, out: Option<&Path>, homepage: Option<&str>) -> Result<Value> {
    let src = read_source(dir, homepage)?;
    let mut ps = vec![];
    let raws = discover(dir, &mut ps);
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    let mut items: Vec<Value> = vec![];
    for r in raws {
        if let Some(prev) = seen.get(&r.name) {
            ps.push(prob(
                "E_REGISTRY_BUILD_DUPLICATE",
                r.at.clone(),
                format!("name {:?} is already used by {prev}", r.name),
                "item names are unique across recipes, scenes, guides and fonts; rename one",
            ));
            continue;
        }
        seen.insert(r.name.clone(), r.at.clone());
        names.insert(r.name.clone(), r.kind.to_string());
        if let Some(v) = assemble(r, &src, &mut ps) {
            items.push(v);
        }
    }
    if items.is_empty() && ps.is_empty() {
        ps.push(prob("E_REGISTRY_BUILD_SOURCE", ".", "no items found", "put items in recipes/, scenes/, guides/ or fonts/"));
    }
    for v in &items {
        let before = ps.len();
        check_item_doc(v, &src.ns, &names, &mut ps);
        let name = v["name"].as_str().unwrap_or("");
        if ps.len() == before
            && let Err(e) = regns::validate_item(v, name)
        {
            let m = e.to_string();
            let code = m.split(':').next().unwrap_or("E_REGISTRY_FORMAT");
            ps.push(prob(code, name, m.clone(), "fix the item so that `mosio registry get` can read it"));
        }
    }
    if !ps.is_empty() {
        return Err(fail(&ps));
    }
    items.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    let entries: Vec<Value> = items
        .iter()
        .map(|v| {
            let mut e = Map::new();
            e.insert("name".into(), v["name"].clone());
            e.insert("type".into(), v["type"].clone());
            for k in ENTRY_KEYS {
                if let Some(x) = v.get(*k) {
                    e.insert((*k).into(), x.clone());
                }
            }
            Value::Object(e)
        })
        .collect();
    let mut index = Map::new();
    index.insert("$schema".into(), json!(INDEX_ID));
    index.insert("name".into(), json!(src.ns.trim_start_matches('@')));
    index.insert("homepage".into(), json!(src.homepage));
    if let Some(d) = &src.description {
        index.insert("description".into(), json!(d));
    }
    index.insert("items".into(), Value::Array(entries));
    let index = Value::Object(index);
    let out = out.map(PathBuf::from).unwrap_or_else(|| dir.join("public").join("r"));
    std::fs::create_dir_all(&out).map_err(|e| {
        fail(&[prob("E_REGISTRY_BUILD_SOURCE", out.display().to_string(), format!("cannot create the output folder ({e})"), "pass --out")])
    })?;
    let write = |name: &str, text: &str| -> Result<()> {
        std::fs::write(out.join(name), text)
            .map_err(|e| fail(&[prob("E_REGISTRY_BUILD_SOURCE", name, format!("cannot write ({e})"), "check the output folder")]))
    };
    let index_text = pretty(&index);
    write("registry.json", &index_text)?;
    let mut summary = vec![];
    let mut nfiles = 0;
    for v in &items {
        let mut doc = v.clone();
        doc["$schema"] = json!("https://mosio.me/schema/registry-item.json");
        let text = pretty(&doc);
        let (n, ver) = (v["name"].as_str().unwrap_or(""), v["version"].as_str().unwrap_or(""));
        write(&format!("{n}.json"), &text)?;
        write(&format!("{n}@{ver}.json"), &text)?;
        let c = v["files"].as_array().map_or(0, Vec::len);
        nfiles += c;
        summary.push(json!({ "name": n, "type": v["type"], "version": ver, "sha256": v["sha256"], "files": c }));
    }
    Ok(json!({
        "ok": true,
        "namespace": src.ns,
        "out": out.display().to_string(),
        "registry_sha256": sha_hex(index_text.as_bytes()),
        "items": summary,
        "files": nfiles,
        "next": format!("upload {} to any https static host, run `mosio registry validate <url>`, and tell users to add {{\"{}\": \"<url>\"}} to ~/.mosio/registries.json", out.display(), src.ns),
    }))
}
