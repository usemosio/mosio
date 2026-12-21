use super::*;

// ---- validate ----------------------------------------------------------------------------------------------------

pub(super) fn schema_errors(schema: &Value, root: &Value, v: &Value, at: &str, out: &mut Vec<String>) {
    use serde_json::Value as V;
    if let Some(r) = schema.get("$ref").and_then(V::as_str) {
        if let Some(s) = r.strip_prefix("#/$defs/").and_then(|n| root["$defs"].get(n)) {
            schema_errors(s, root, v, at, out);
        }
        return;
    }
    let mut bad = |why: String| out.push(format!("{at}: {why}"));
    if let Some(c) = schema.get("const")
        && c != v
    {
        bad(format!("must be {c}"));
    }
    if let Some(e) = schema.get("enum").and_then(V::as_array)
        && !e.contains(v)
    {
        bad(format!("must be one of {}", V::Array(e.clone())));
    }
    if let Some(alts) = schema.get("oneOf").and_then(V::as_array) {
        let n = alts
            .iter()
            .filter(|s| {
                let mut o = vec![];
                schema_errors(s, root, v, at, &mut o);
                o.is_empty()
            })
            .count();
        if n != 1 {
            bad(format!("matches {n} of the allowed shapes, must match exactly one"));
        }
    }
    if let Some(t) = schema.get("type").and_then(V::as_str) {
        let ok = match t {
            "object" => v.is_object(),
            "array" => v.is_array(),
            "string" => v.is_string(),
            "integer" => v.is_i64() || v.is_u64(),
            "number" => v.is_number(),
            "boolean" => v.is_boolean(),
            _ => true,
        };
        if !ok {
            bad(format!("must be {t}"));
            return;
        }
    }
    if let Some(s) = v.as_str() {
        if let Some(n) = schema.get("minLength").and_then(V::as_u64)
            && (s.chars().count() as u64) < n
        {
            bad(format!("is shorter than {n}"));
        }
        if let Some(n) = schema.get("maxLength").and_then(V::as_u64)
            && s.chars().count() as u64 > n
        {
            bad(format!("is longer than {n}"));
        }
        if let Some(p) = schema.get("pattern").and_then(V::as_str)
            && regex::Regex::new(p).is_ok_and(|r| !r.is_match(s))
        {
            bad(format!("{s:?} does not match {p}"));
        }
    }
    if let (Some(x), Some(m)) = (v.as_f64(), schema.get("minimum").and_then(V::as_f64))
        && x < m
    {
        bad(format!("is below {m}"));
    }
    if let Some(o) = v.as_object() {
        for r in schema.get("required").and_then(V::as_array).into_iter().flatten().filter_map(V::as_str) {
            if !o.contains_key(r) {
                bad(format!("is missing {r:?}"));
            }
        }
        let props = schema.get("properties").and_then(V::as_object);
        for (k, x) in o {
            match props.and_then(|p| p.get(k)) {
                Some(ps) => schema_errors(ps, root, x, &format!("{at}/{k}"), out),
                None if schema.get("additionalProperties") == Some(&V::Bool(false)) => out.push(format!("{at}: unknown key {k:?}")),
                None => {}
            }
        }
    }
    if let Some(a) = v.as_array() {
        if let Some(n) = schema.get("minItems").and_then(V::as_u64)
            && (a.len() as u64) < n
        {
            out.push(format!("{at}: needs at least {n} entries"));
        }
        if let Some(items) = schema.get("items") {
            for (i, x) in a.iter().enumerate() {
                schema_errors(items, root, x, &format!("{at}/{i}"), out);
            }
        }
    }
}

/// Problems of `v` against a schema of this repo (`schemas/registry.json`, `schemas/registry-item.json`).
pub fn schema_problems(schema_text: &str, v: &Value) -> Vec<String> {
    let schema: Value = serde_json::from_str(schema_text).unwrap_or(Value::Null);
    let mut out = vec![];
    schema_errors(&schema, &schema, v, "", &mut out);
    out
}

pub(super) type Reader = Box<dyn Fn(&str) -> Result<String>>;

pub(super) fn reader(target: &str) -> Result<(Reader, String)> {
    if target.starts_with("http://") {
        bail!("E_REGISTRY_CONFIG: only https:// registries are read; {target} is http://");
    }
    if let Some(base) = target.strip_prefix("https://") {
        let base = format!("https://{}", base.trim_end_matches('/').trim_end_matches("/registry.json"));
        let b = base.clone();
        return Ok((
            Box::new(move |n| {
                let bytes = regns::curl_get(&format!("{b}/{n}.json"), "=https", regns::MAX_BYTES)?;
                String::from_utf8(bytes).map_err(|_| anyhow::anyhow!("E_REGISTRY_FORMAT: {b}/{n}.json is not UTF-8"))
            }),
            base,
        ));
    }
    let p = PathBuf::from(target.strip_prefix("file://").unwrap_or(target));
    let p = if p.is_file() { p.parent().map(PathBuf::from).unwrap_or_default() } else { p };
    let p = if p.join("registry.json").is_file() { p } else { p.join("public").join("r") };
    let shown = p.display().to_string();
    Ok((
        Box::new(move |n| {
            let f = p.join(format!("{n}.json"));
            let m = std::fs::metadata(&f).map_err(|e| anyhow::anyhow!("E_REGISTRY_NOT_FOUND: {} ({e})", f.display()))?;
            anyhow::ensure!(
                m.len() <= regns::MAX_BYTES as u64,
                "E_REGISTRY_FORMAT: {} is larger than {} bytes",
                f.display(),
                regns::MAX_BYTES
            );
            std::fs::read_to_string(&f).map_err(|e| anyhow::anyhow!("E_REGISTRY_FORMAT: {} cannot be read ({e})", f.display()))
        }),
        shown,
    ))
}

pub fn validate(target: &str) -> Result<Value> {
    let (read, shown) = reader(target)?;
    let idx_text = read("registry")?;
    let idx: Value = serde_json::from_str(&idx_text).map_err(|e| anyhow::anyhow!("E_REGISTRY_FORMAT: registry.json is not JSON ({e})"))?;
    let mut ps: Vec<Problem> = vec![];
    for m in schema_problems(INDEX_SCHEMA, &idx) {
        ps.push(prob("E_REGISTRY_FORMAT", "registry.json", m, "see https://mosio.me/schema/registry.json"));
    }
    let ns = format!("@{}", idx["name"].as_str().unwrap_or(""));
    if !regns::NS_NAME.is_match(&ns) {
        ps.push(prob(
            "E_REGISTRY_BUILD_NAMESPACE",
            "registry.json",
            format!("namespace {ns:?} is not @ then lowercase letters, digits and dashes"),
            "name it like @sekolahku",
        ));
    }
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    let mut entries: Vec<&Value> = vec![];
    for e in idx["items"].as_array().into_iter().flatten() {
        let n = e["name"].as_str().unwrap_or("");
        if !KEBAB.is_match(n) {
            ps.push(prob(
                "E_REGISTRY_BUILD_NAME",
                "registry.json",
                format!("item name {n:?} is not kebab-case"),
                "rename the item and rebuild",
            ));
            continue;
        }
        if names.contains_key(n) {
            ps.push(prob(
                "E_REGISTRY_BUILD_DUPLICATE",
                "registry.json",
                format!("item {n:?} is listed twice"),
                "item names are unique; rename one and rebuild",
            ));
            continue;
        }
        names.insert(n.to_string(), e["type"].as_str().unwrap_or("").to_string());
        entries.push(e);
    }
    for e in entries {
        let n = e["name"].as_str().unwrap_or("");
        let doc = match read(n)
            .and_then(|t| serde_json::from_str::<Value>(&t).map_err(|x| anyhow::anyhow!("E_REGISTRY_FORMAT: {n}.json is not JSON ({x})")))
        {
            Ok(d) => d,
            Err(x) => {
                let m = x.to_string();
                let code = m.split(':').next().unwrap_or("E_REGISTRY_FORMAT").to_string();
                ps.push(Problem { code, at: n.into(), message: m, fix: "publish the item file next to registry.json".into() });
                continue;
            }
        };
        for m in schema_problems(ITEM_SCHEMA, &doc) {
            ps.push(prob("E_REGISTRY_FORMAT", n, m, "see https://mosio.me/schema/registry-item.json"));
        }
        for k in ["type", "version"] {
            if doc[k] != e[k] {
                ps.push(prob(
                    "E_REGISTRY_FORMAT",
                    n,
                    format!("{k} is {} in the item and {} in registry.json", doc[k], e[k]),
                    "rebuild the registry",
                ));
            }
        }
        let files: Vec<Value> = doc["files"].as_array().cloned().unwrap_or_default();
        let got = regns::item_sha256(&files);
        if doc["sha256"].as_str().is_some_and(|w| !w.eq_ignore_ascii_case(&got)) {
            ps.push(prob(
                "E_REGISTRY_HASH",
                n,
                format!("item sha256 is {} but its files hash to {got}", doc["sha256"]),
                "rebuild the registry; never edit a built file by hand",
            ));
        }
        for f in &files {
            let (Some(want), Some(c)) = (f["sha256"].as_str(), f["content"].as_str()) else { continue };
            let bytes = if f["encoding"] == "base64" { STANDARD.decode(c).unwrap_or_default() } else { c.as_bytes().to_vec() };
            if !want.eq_ignore_ascii_case(&sha_hex(&bytes)) {
                ps.push(prob(
                    "E_REGISTRY_HASH",
                    format!("{n}/{}", f["path"].as_str().unwrap_or("?")),
                    "the file does not match its sha256",
                    "rebuild the registry",
                ));
            }
        }
        check_item_doc(&doc, &ns, &names, &mut ps);
        if let Err(x) = regns::validate_item(&doc, n) {
            let m = x.to_string();
            let code = m.split(':').next().unwrap_or("E_REGISTRY_FORMAT");
            if code != "E_REGISTRY_HASH" && code != "E_REGISTRY_LICENSE" {
                ps.push(prob(code, n, m.clone(), "fix the item so that `mosio registry get` can read it"));
            }
        }
    }
    let ok = ps.is_empty();
    let mut v = json!({
        "ok": ok,
        "source": shown,
        "namespace": ns,
        "items": names.len(),
        "problems": ps.iter().map(Problem::json).collect::<Vec<_>>(),
    });
    if !ok {
        v["code"] = json!("E_REGISTRY_VALIDATE");
        v["error"] = json!(format!("E_REGISTRY_VALIDATE: {} problem(s) found", ps.len()));
    }
    Ok(v)
}

/// A short human summary of a `build` or `validate` reply.
pub fn text(v: &Value) -> String {
    let mut s = String::new();
    if let Some(p) = v["problems"].as_array() {
        for x in p {
            s.push_str(&format!(
                "{} {}: {}\n  fix: {}\n",
                x["code"].as_str().unwrap_or(""),
                x["at"].as_str().unwrap_or(""),
                x["message"].as_str().unwrap_or(""),
                x["fix"].as_str().unwrap_or("")
            ));
        }
        s.push_str(&format!("{}: {} items, {} problem(s)\n", if v["ok"] == true { "valid" } else { "INVALID" }, v["items"], p.len()));
    } else {
        s.push_str(&format!(
            "built {} into {}: {} items, {} files\n",
            v["namespace"].as_str().unwrap_or(""),
            v["out"].as_str().unwrap_or(""),
            v["items"].as_array().map_or(0, Vec::len),
            v["files"]
        ));
        s.push_str(v["next"].as_str().unwrap_or(""));
        s.push('\n');
    }
    s
}
