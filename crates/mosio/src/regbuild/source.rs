use super::*;

// ---- source reading --------------------------------------------------------------------------------------------

pub(super) struct Source {
    pub(super) ns: String,
    pub(super) homepage: String,
    pub(super) author: Option<String>,
    pub(super) license: Option<String>,
    pub(super) description: Option<String>,
}

pub(super) fn read_source(dir: &Path, homepage: Option<&str>) -> Result<Source> {
    let p = dir.join(SOURCE_FILE);
    let text = std::fs::read_to_string(&p).map_err(|_| {
        fail(&[prob(
            "E_REGISTRY_BUILD_SOURCE",
            SOURCE_FILE,
            format!("{} cannot be read", p.display()),
            r#"create registry.source.json: {"namespace":"@yours","homepage":"https://example.org","author":"Name","license":"CC-BY-4.0"}"#,
        )])
    })?;
    let v: Value = serde_json::from_str(&text)
        .map_err(|e| fail(&[prob("E_REGISTRY_BUILD_SOURCE", SOURCE_FILE, format!("is not JSON ({e})"), "fix the JSON syntax")]))?;
    let s = |k: &str| v[k].as_str().map(str::trim).filter(|x| !x.is_empty()).map(String::from);
    let ns = s("namespace").unwrap_or_default();
    let mut ps = vec![];
    if !regns::NS_NAME.is_match(&ns) || ns == regns::BUILTIN_NS || ns == regns::GFONTS_NS {
        ps.push(prob(
            "E_REGISTRY_BUILD_NAMESPACE",
            SOURCE_FILE,
            format!("namespace {ns:?} is not @ followed by lowercase letters, digits and dashes (1-32), or is reserved"),
            "use a name such as @sekolahku; @mosio and @gfonts are reserved",
        ));
    }
    let hp = homepage.map(String::from).or_else(|| s("homepage")).unwrap_or_default();
    if !hp.starts_with("https://") || hp.contains(char::is_whitespace) {
        ps.push(prob(
            "E_REGISTRY_BUILD_SOURCE",
            SOURCE_FILE,
            format!("homepage {hp:?} is not an https URL"),
            "set `homepage` to an https URL or pass --homepage",
        ));
    }
    if !ps.is_empty() {
        return Err(fail(&ps));
    }
    Ok(Source { ns, homepage: hp, author: s("author"), license: s("license"), description: s("description") })
}

pub(super) struct Raw {
    pub(super) kind: &'static str,
    pub(super) name: String,
    pub(super) at: String,
    /// sidecar metadata, then front matter underneath
    pub(super) meta: Map<String, Value>,
    pub(super) files: Vec<(String, Vec<u8>)>,
}

pub(super) fn scalar(v: &str) -> Value {
    let v = v.trim();
    let unq = |s: &str| s.trim().trim_matches(['"', '\'']).to_string();
    if let Some(inner) = v.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        return Value::Array(inner.split(',').map(unq).filter(|s| !s.is_empty()).map(Value::String).collect());
    }
    if v.starts_with('"') {
        return serde_json::from_str(v).unwrap_or_else(|_| Value::String(unq(v)));
    }
    match v {
        "true" => json!(true),
        "false" => json!(false),
        _ => Value::String(unq(v)),
    }
}

/// A leading `---` block of `key: value` lines (`[a, b]` lists, `- x` block lists, quoted strings, true/false).
pub(super) fn front_matter(text: &str) -> Result<(Map<String, Value>, String), String> {
    let rest = match text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n")) {
        Some(r) => r,
        None => return Ok((Map::new(), text.to_string())),
    };
    let (head, body) = match rest.find("\n---") {
        Some(i) => {
            let after = &rest[i + 4..];
            (&rest[..i], after.strip_prefix("\r\n").or_else(|| after.strip_prefix('\n')).unwrap_or(after))
        }
        None => return Err("front matter is not closed by a line with ---".into()),
    };
    let mut m = Map::new();
    let mut last: Option<String> = None;
    for line in head.lines() {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        if let Some(item) = line.trim_start().strip_prefix("- ") {
            let k = last.clone().ok_or("a list item with no key above it")?;
            let e = m.entry(k).or_insert_with(|| json!([]));
            match e.as_array_mut() {
                Some(a) => a.push(scalar(item)),
                None => return Err("a list item under a key that has a value".into()),
            }
            continue;
        }
        let (k, v) = line.split_once(':').ok_or_else(|| format!("line {line:?} is not key: value"))?;
        let k = k.trim().to_string();
        let val = if v.trim().is_empty() { json!([]) } else { scalar(v) };
        m.insert(k.clone(), val);
        last = Some(k);
    }
    Ok((m, body.to_string()))
}

pub(super) type Listed = (String, PathBuf, u64);

pub(super) fn walk(dir: &Path, rel: &str, depth: usize, out: &mut Vec<Listed>, ps: &mut Vec<Problem>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        ps.push(prob("E_REGISTRY_BUILD_SOURCE", rel, "cannot read the folder", "check permissions"));
        return;
    };
    let mut ents: Vec<_> = rd.flatten().collect();
    ents.sort_by_key(|e| e.file_name());
    for e in ents {
        let Some(n) = e.file_name().to_str().map(String::from) else {
            ps.push(prob("E_REGISTRY_BUILD_PATH", rel, "a file name is not UTF-8", "rename it"));
            continue;
        };
        if n.starts_with('.') {
            continue;
        }
        let path = e.path();
        let r = if rel.is_empty() { n } else { format!("{rel}/{n}") };
        let Ok(m) = std::fs::symlink_metadata(&path) else { continue };
        if m.file_type().is_symlink() {
            ps.push(prob(
                "E_REGISTRY_BUILD_PATH",
                r,
                "is a symbolic link; items may not follow links (it could point outside the source folder)",
                "copy the real file into the item",
            ));
        } else if m.is_dir() {
            if depth >= 8 {
                ps.push(prob("E_REGISTRY_BUILD_PATH", r, "is nested more than 8 folders deep", "flatten the item"));
            } else {
                walk(&path, &r, depth + 1, out, ps);
            }
        } else if m.is_file() {
            out.push((r, path, m.len()));
        } else {
            ps.push(prob("E_REGISTRY_BUILD_PATH", r, "is not a regular file", "remove it"));
        }
    }
}

pub(super) fn role_of(path: &str) -> &'static str {
    let stem = path.rsplit('/').next().unwrap_or(path).to_ascii_uppercase();
    match path {
        "RECIPE.md" | "GUIDE.md" => "instructions",
        "plan.md" => "beats",
        "scene.html" => "scene",
        "source.html" => "source",
        _ if path.starts_with("example/") => "example",
        _ if ["LICENSE", "OFL", "UFL", "COPYING", "NOTICE"].iter().any(|p| stem.starts_with(p)) => "license",
        _ if path.ends_with(".woff2") => "font",
        _ => "asset",
    }
}

pub(super) fn read_sidecar(p: &Path, at: &str, ps: &mut Vec<Problem>) -> Map<String, Value> {
    match std::fs::read_to_string(p).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str::<Value>(&t).map_err(|e| e.to_string())) {
        Ok(Value::Object(m)) => m,
        Ok(_) => {
            ps.push(prob(
                "E_REGISTRY_BUILD_SOURCE",
                at,
                "the metadata file is not a JSON object",
                "write { \"title\": ..., \"license\": ... }",
            ));
            Map::new()
        }
        Err(e) => {
            ps.push(prob("E_REGISTRY_BUILD_SOURCE", at, format!("the metadata file cannot be read ({e})"), "fix the JSON syntax"));
            Map::new()
        }
    }
}

pub(super) fn discover(dir: &Path, ps: &mut Vec<Problem>) -> Vec<Raw> {
    let mut raws = vec![];
    for (folder, ty) in KINDS {
        let root = dir.join(folder);
        let Ok(m) = std::fs::symlink_metadata(&root) else { continue };
        if m.file_type().is_symlink() {
            ps.push(prob("E_REGISTRY_BUILD_PATH", *folder, "is a symbolic link", "use a real folder inside the source folder"));
            continue;
        }
        if !m.is_dir() {
            continue;
        }
        let mut ents: Vec<_> = std::fs::read_dir(&root).map(|r| r.flatten().collect()).unwrap_or_default();
        ents.sort_by_key(|e: &std::fs::DirEntry| e.file_name());
        for e in &ents {
            let Some(fname) = e.file_name().to_str().map(String::from) else { continue };
            if fname.starts_with('.') {
                continue;
            }
            let path = e.path();
            let at = format!("{folder}/{fname}");
            let Ok(md) = std::fs::symlink_metadata(&path) else { continue };
            let mut files = vec![];
            let name: String;
            let mut meta: Map<String, Value>;
            let listed: Vec<Listed>;
            if md.file_type().is_symlink() {
                ps.push(prob(
                    "E_REGISTRY_BUILD_PATH",
                    at,
                    "is a symbolic link; items may not follow links",
                    "copy the real file or folder in",
                ));
                continue;
            } else if md.is_dir() {
                name = fname;
                let mut l = vec![];
                walk(&path, "", 0, &mut l, ps);
                let side = l.iter().position(|(r, _, _)| r == "item.json");
                meta = match side {
                    Some(i) => read_sidecar(&l[i].1, &format!("{at}/item.json"), ps),
                    None => Map::new(),
                };
                listed = l.into_iter().filter(|(r, _, _)| r != "item.json").collect();
            } else {
                // a single file: <name>[.ANY].md (recipe, guide) or <name>.html (scene); <name>.json is its metadata
                let name0 = fname.split('.').next().unwrap_or("").to_string();
                let ext = fname.rsplit('.').next().unwrap_or("");
                if ext == "json" {
                    let has_item = ents.iter().any(|o| {
                        let n = o.file_name().to_string_lossy().to_string();
                        n != fname && n.split('.').next() == Some(name0.as_str()) && !n.ends_with(".json")
                    });
                    if !has_item {
                        ps.push(prob(
                            "E_REGISTRY_BUILD_SOURCE",
                            at,
                            "metadata file with no item beside it",
                            "add the item file or remove this one",
                        ));
                    }
                    continue;
                }
                let ok = match *ty {
                    "mosio:recipe" | "mosio:guide" => ext == "md",
                    "mosio:scene" => ext == "html",
                    _ => false,
                };
                if !ok {
                    ps.push(prob(
                        "E_REGISTRY_BUILD_SOURCE",
                        at,
                        format!("a loose file is not an item of {folder}/"),
                        "make a folder <name>/ with the item's files (fonts need a folder), or use .md (recipes, guides) / .html (scenes)",
                    ));
                    continue;
                }
                name = name0.clone();
                let side = root.join(format!("{name0}.json"));
                meta = if side.is_file() { read_sidecar(&side, &format!("{folder}/{name0}.json"), ps) } else { Map::new() };
                let rel = match *ty {
                    "mosio:recipe" => "RECIPE.md",
                    "mosio:guide" => "GUIDE.md",
                    _ => "scene.html",
                };
                listed = vec![(rel.to_string(), path.clone(), md.len())];
            }
            for (rel, p, len) in listed {
                let mut rel = rel;
                if *ty == "mosio:font" && rel.ends_with(".woff2") && !rel.contains('/') {
                    rel = format!("fonts/{rel}");
                }
                if !regns::safe_path(&rel) {
                    ps.push(prob(
                        "E_REGISTRY_BUILD_PATH",
                        format!("{at}/{rel}"),
                        "is not a safe relative path (no hidden parts, `..`, `:` or backslashes; at most 200 characters)",
                        "rename it",
                    ));
                    continue;
                }
                if len as usize > regns::MAX_BYTES {
                    ps.push(prob(
                        "E_REGISTRY_BUILD_SIZE",
                        format!("{at}/{rel}"),
                        format!("is {len} bytes; an item is at most {} bytes", regns::MAX_BYTES),
                        "make the file smaller",
                    ));
                    continue;
                }
                match std::fs::read(&p) {
                    Ok(b) => files.push((rel, b)),
                    Err(e) => ps.push(prob(
                        "E_REGISTRY_BUILD_SOURCE",
                        format!("{at}/{rel}"),
                        format!("cannot be read ({e})"),
                        "check permissions",
                    )),
                }
            }
            // front matter of the main markdown file goes under the sidecar
            for f in files.iter_mut().filter(|f| f.0 == "RECIPE.md" || f.0 == "GUIDE.md") {
                let Ok(t) = std::str::from_utf8(&f.1) else { continue };
                match front_matter(t) {
                    Ok((fm, body)) => {
                        for (k, v) in fm {
                            meta.entry(k).or_insert(v);
                        }
                        f.1 = body.into_bytes();
                    }
                    Err(e) => ps.push(prob(
                        "E_REGISTRY_BUILD_SOURCE",
                        format!("{at}/{}", f.0),
                        e,
                        "close the front matter with a line containing ---",
                    )),
                }
            }
            if *ty == "mosio:scene" {
                // a HyperFrames source (a <template> sub-composition) is `source`, a converted scene `scene`
                for f in files.iter_mut().filter(|f| f.0 == "scene.html") {
                    if std::str::from_utf8(&f.1).is_ok_and(|t| t.contains("<template")) {
                        f.0 = "source.html".into();
                    }
                }
            }
            raws.push(Raw { kind: ty, name, at, meta, files });
        }
    }
    raws
}
