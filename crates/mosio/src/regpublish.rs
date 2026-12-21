//! `mosio registry publish`: submit a recipe, guide, scene or agent skill under your own namespace `@<handle>` on
//! Mosio. It builds with the same code as `mosio registry build` (a skill folder is read directly), applies the
//! publishing rules locally (strict semver, a licence and a source, no native programs or archives, no request for
//! trust), shows what will be sent, and uploads each item to the cloud (`POST /api/registry/publish`, token from
//! `mosio login`; big files go through presigned uploads the cloud asks for). A submission is only *pending*: nothing is
//! installable until the Mosio team approves it (`mosio registry status @handle/name`). A published item is always shown
//! as made by its publisher, never official; `@mosio` cannot be published into. Docs: docs/REGISTRY.md.

use crate::login::{Http, cloud_origin, pick_issuer, require_token};
use crate::regbuild::{self, Problem};
use crate::regns;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

pub struct Args<'a> {
    /// a registry source folder, an item folder (RECIPE.md, GUIDE.md or scene.html inside) or a single .md / .html file
    pub target: &'a Path,
    /// the handle to claim the first time (asked for when omitted and there is a terminal)
    pub handle: Option<&'a str>,
    /// build and check, show the result, upload nothing (needs no login)
    pub dry_run: bool,
    pub issuer: Option<&'a str>,
    /// licence for an item that names none (a single item; a source folder has its own `registry.source.json`); a skill
    /// must name its own (front matter or this)
    pub license: Option<&'a str>,
    /// where the item comes from (canonical https URL); required unless the item says so itself
    pub source: Option<&'a str>,
    /// publish only this item of a source folder
    pub item: Option<&'a str>,
    /// what the item builds on: `@ns/name[@version] [remix|addon|port]` (repeatable; a skill may also say `basedOn:` in its front matter)
    pub based_on: &'a [String],
    /// a skill folder: publish without asking to confirm the list of files
    pub yes: bool,
}

/// The same rule the cloud applies: 2-32 characters of lowercase letters, digits and dashes, none at either end.
pub fn normalize_handle(input: &str) -> Result<String> {
    let h = input.trim().trim_start_matches('@').to_ascii_lowercase();
    let edge = |c: Option<char>| c.is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let ok = (2..=32).contains(&h.len())
        && h.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && edge(h.chars().next())
        && edge(h.chars().last());
    if !ok {
        bail!("E_REGISTRY_HANDLE: {input:?} is not a handle: 2-32 lowercase letters, digits and dashes, none at either end");
    }
    Ok(h)
}

fn kebab(s: &str) -> String {
    let mut out = String::new();
    for c in s.to_ascii_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').chars().take(64).collect()
}

/// Copy the files of an item folder the way a skill folder is read: `.gitignore` respected, secrets, `node_modules`,
/// hidden files and non-regular files left out, symbolic links refused, sizes taken from metadata before anything is read.
fn copy_tree(from: &Path, to: &Path, _depth: usize) -> Result<()> {
    let mut walked = Walked { files: vec![], skipped: vec![] };
    walk(from, "", 0, &mut vec![], &mut walked)?;
    let total: u64 = walked.files.iter().map(|f| f.2).sum();
    ensure!(total <= MAX_TOTAL, "E_REGISTRY_SIZE: the item is {total} bytes; at most {MAX_TOTAL} bytes are hosted (nothing was read)");
    std::fs::create_dir_all(to)?;
    for (rel, full, _) in walked.files {
        let dst = to.join(&rel);
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(&full, &dst).with_context(|| format!("copying {}", full.display()))?;
    }
    Ok(())
}

/// The source folder to build: the target itself when it is a registry source, else a staged one holding the item.
fn stage(target: &Path, ns: &str, license: &str, tmp: &Path) -> Result<PathBuf> {
    if target.is_dir() && target.join("registry.source.json").is_file() {
        return Ok(target.to_path_buf());
    }
    let src = tmp.join("src");
    std::fs::create_dir_all(&src)?;
    let abs = target.canonicalize().with_context(|| format!("E_REGISTRY_PUBLISH_TARGET: {} does not exist", target.display()))?;
    let source = json!({ "namespace": ns, "homepage": format!("https://mosio.me/r/{ns}/"), "author": ns.trim_start_matches('@'), "license": license });
    std::fs::write(src.join("registry.source.json"), source.to_string())?;
    let bad = || {
        anyhow::anyhow!(
            "E_REGISTRY_PUBLISH_TARGET: {} is not something to publish: pass a registry source folder (registry.source.json), an item folder with RECIPE.md, GUIDE.md or scene.html, or a .md or .html file",
            target.display()
        )
    };
    if abs.is_dir() {
        let name = kebab(&abs.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
        let kind = [("RECIPE.md", "recipes"), ("GUIDE.md", "guides"), ("scene.html", "scenes")]
            .iter()
            .find(|(f, _)| abs.join(f).is_file())
            .map(|(_, k)| *k)
            .ok_or_else(bad)?;
        copy_tree(&abs, &src.join(kind).join(name), 0)?;
    } else {
        let meta = std::fs::symlink_metadata(target)?;
        if meta.file_type().is_symlink() {
            bail!("E_REGISTRY_BUILD_PATH: {} is a symbolic link", target.display());
        }
        let ext = abs.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let name = kebab(&abs.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
        let kind = match ext.as_str() {
            "md" => "recipes",
            "html" => "scenes",
            _ => return Err(bad()),
        };
        let dir = src.join(kind);
        std::fs::create_dir_all(&dir)?;
        std::fs::copy(&abs, dir.join(format!("{name}.{ext}")))?;
    }
    Ok(src)
}

fn cloud_error(status: u16, v: &Value) -> anyhow::Error {
    let code = v["error"].as_str().unwrap_or("error");
    let msg = v["message"].as_str().unwrap_or("Mosio Cloud menolak permintaan");
    let mut text = format!("E_REGISTRY_PUBLISH_{}: {msg} (HTTP {status})", code.to_ascii_uppercase());
    for p in v["details"]["problems"].as_array().into_iter().flatten() {
        text.push_str(&format!(
            "; {} {}: {}",
            p["code"].as_str().unwrap_or(""),
            p["at"].as_str().unwrap_or(""),
            p["message"].as_str().unwrap_or("")
        ));
    }
    if let Some(n) = v["details"]["newest"].as_str() {
        text.push_str(&format!("; the newest published version is {n}: set `version` above it"));
    }
    match (status, code) {
        (401, _) => text.push_str("; run `mosio login` again"),
        (403, "insufficient_scope") => text.push_str("; run `mosio login` again: the token must carry registry:publish"),
        _ => {}
    }
    anyhow::anyhow!(text)
}

/// The handle the caller has already claimed, if any (read only).
fn lookup(http: &Http, base: &str, token: &str) -> Result<Option<String>> {
    let (status, v) = http.json("GET", &format!("{base}/api/registry/handle"), token, None)?;
    if status != 200 {
        return Err(cloud_error(status, &v));
    }
    Ok(v["handle"].as_str().map(String::from))
}

/// The handle to publish under, and whether it still has to be claimed: the one the caller has, else `wanted`, else one
/// asked for at a terminal. Nothing is claimed here: the claim comes after the item passed every local check.
fn pick_handle(existing: Option<String>, wanted: Option<&str>) -> Result<(String, bool)> {
    if let Some(h) = existing {
        if let Some(w) = wanted
            && normalize_handle(w)? != h
        {
            bail!("E_REGISTRY_HANDLE: you already have the handle @{h}; a handle is claimed once (drop --handle)");
        }
        return Ok((h, false));
    }
    let h = match wanted {
        Some(w) => normalize_handle(w)?,
        None if std::io::stdin().is_terminal() => {
            eprint!("Pick your public handle (your recipes will live at @handle, claimed once): @");
            std::io::stderr().flush().ok();
            let mut line = String::new();
            std::io::stdin().lock().read_line(&mut line)?;
            normalize_handle(&line)?
        }
        None => bail!(
            "E_REGISTRY_HANDLE_REQUIRED: you have no handle yet; run again with --handle NAME to claim one (lowercase letters, digits, dashes)"
        ),
    };
    Ok((h, true))
}

fn claim(http: &Http, base: &str, token: &str, handle: &str) -> Result<()> {
    let (status, v) = http.json("POST", &format!("{base}/api/registry/handle"), token, Some(&json!({ "handle": handle })))?;
    if status != 201 {
        return Err(cloud_error(status, &v));
    }
    Ok(())
}

/// `@ns/name[@MAJOR.MINOR.PATCH] [remix|addon|port]` as a `basedOn` edge.
pub fn parse_edge(text: &str) -> Result<Value> {
    let mut parts = text.split_whitespace();
    let id = parts.next().unwrap_or("");
    let relation = parts.next().unwrap_or("remix");
    let bad = || anyhow::anyhow!("E_REGISTRY_LINEAGE: {text:?} is not `@namespace/name[@version] [remix|addon|port]`");
    anyhow::ensure!(parts.next().is_none() && ["remix", "addon", "port"].contains(&relation), "{}", bad());
    let (item, version) = match id.rsplit_once('@') {
        Some((i, v)) if i.contains('/') && !v.is_empty() => (i, Some(v)),
        _ => (id, None),
    };
    anyhow::ensure!(item.starts_with('@') && item.matches('/').count() == 1, "{}", bad());
    let mut e = json!({ "item": item, "relation": relation });
    if let Some(v) = version {
        e["version"] = json!(v);
    }
    Ok(e)
}

/// Put the edges on `doc`; an addon also depends on its base (it is installed next to it).
fn set_lineage(doc: &mut Value, edges: Vec<Value>) {
    if edges.is_empty() {
        return;
    }
    for e in &edges {
        if e["relation"] == "addon" {
            let deps = doc["registryDependencies"].as_array().cloned().unwrap_or_default();
            if !deps.contains(&e["item"]) {
                let mut d = deps;
                d.push(e["item"].clone());
                doc["registryDependencies"] = json!(d);
            }
        }
    }
    doc["basedOn"] = json!(edges);
}

/// A file of a skill folder that is sent: its bytes and how the request carries it.
struct Sent {
    path: String,
    bytes: Vec<u8>,
    sha: String,
}

fn sha_hex(b: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

/// One line of a `.gitignore`: what it matches and how.
struct Rule {
    pattern: String,
    negate: bool,
    dir_only: bool,
    anchored: bool,
}

/// The rules of the `.gitignore` in one folder (`rel` is that folder below the skill root).
struct Rules {
    rel: String,
    rules: Vec<Rule>,
}

/// The rules of `dir/.gitignore`: none when there is no such file; a file that cannot be read (a link, a folder, not
/// text, no permission, too large) is an error, never silently "nothing is ignored".
fn read_rules(dir: &Path, rel: &str) -> Result<Option<Rules>> {
    let path = dir.join(".gitignore");
    let meta = match std::fs::symlink_metadata(&path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => bail!("E_REGISTRY_BUILD_PATH: cannot read {}: {e}", path.display()),
    };
    ensure!(
        meta.is_file() && meta.len() <= 1 << 20,
        "E_REGISTRY_BUILD_PATH: {} is not a plain text file of at most 1 MiB; fix or remove it before publishing",
        path.display()
    );
    let text = std::fs::read_to_string(&path).map_err(|e| anyhow::anyhow!("E_REGISTRY_BUILD_PATH: cannot read {}: {e}", path.display()))?;
    let mut rules = vec![];
    for line in text.lines() {
        let l = line.trim_end();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let (negate, l) = match l.strip_prefix('!') {
            Some(r) => (true, r),
            None => (false, l),
        };
        let (dir_only, l) = match l.strip_suffix('/') {
            Some(r) => (true, r),
            None => (false, l),
        };
        let anchored = l.starts_with('/') || l.contains('/');
        let pattern = l.trim_start_matches('/').to_string();
        if !pattern.is_empty() {
            rules.push(Rule { pattern, negate, dir_only, anchored });
        }
    }
    Ok(Some(Rules { rel: rel.to_string(), rules }))
}

/// A glob over a path: `*` and `?` stay inside a name, `**` crosses folders.
fn glob(p: &[u8], t: &[u8]) -> bool {
    match p.split_first() {
        None => t.is_empty(),
        Some((b'*', rest)) if rest.first() == Some(&b'*') => {
            let rest = rest.iter().skip_while(|c| **c == b'*').copied().collect::<Vec<_>>();
            let rest = rest.strip_prefix(b"/").unwrap_or(&rest).to_vec();
            (0..=t.len()).any(|i| glob(&rest, &t[i..]))
        }
        Some((b'*', rest)) => (0..=t.len()).take_while(|i| *i == 0 || t[i - 1] != b'/').any(|i| glob(rest, &t[i..])),
        Some((b'?', rest)) => t.first().is_some_and(|c| *c != b'/') && glob(rest, &t[1..]),
        Some((c, rest)) => t.first() == Some(c) && glob(rest, &t[1..]),
    }
}

/// Is the entry `rel` (below the skill root) ignored by the stacked `.gitignore` files? The last matching rule wins.
fn ignored(stack: &[Rules], rel: &str, is_dir: bool) -> bool {
    let mut out = false;
    for set in stack {
        let Some(sub) = (if set.rel.is_empty() { Some(rel) } else { rel.strip_prefix(&format!("{}/", set.rel)) }) else { continue };
        let name = sub.rsplit('/').next().unwrap_or(sub);
        for r in &set.rules {
            if r.dir_only && !is_dir {
                continue;
            }
            let hit = if r.anchored { glob(r.pattern.as_bytes(), sub.as_bytes()) } else { glob(r.pattern.as_bytes(), name.as_bytes()) };
            if hit {
                out = !r.negate;
            }
        }
    }
    out
}

/// Names that are secrets or build output whatever a `.gitignore` says: never part of a published skill.
fn secret_like(name: &str) -> Option<&'static str> {
    let l = name.to_ascii_lowercase();
    if l == "node_modules" {
        return Some("node_modules");
    }
    let key_ext = [".pem", ".key", ".p12", ".pfx", ".keystore", ".jks", ".secret", ".secrets", ".kdbx", ".gpg"];
    let stems = ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519", "credentials", "secrets", "secret", ".env", ".npmrc", ".netrc", ".pypirc"];
    if key_ext.iter().any(|e| l.ends_with(e))
        || stems.iter().any(|s| l == *s || l.starts_with(&format!("{s}.")) || l.starts_with(&format!("{s}-")))
    {
        return Some("looks like a secret");
    }
    None
}

/// Largest single file and largest total a skill may have (the cloud's limits), checked from the file sizes before any
/// file is read.
const MAX_FILE: u64 = 50 << 20;
const MAX_TOTAL: u64 = 100 << 20;

struct Walked {
    files: Vec<(String, PathBuf, u64)>,
    skipped: Vec<String>,
}

fn walk(dir: &Path, rel: &str, depth: usize, stack: &mut Vec<Rules>, out: &mut Walked) -> Result<()> {
    if depth > 10 {
        bail!("E_REGISTRY_BUILD_PATH: {} is nested deeper than 10 folders", dir.display());
    }
    let pushed = match read_rules(dir, rel)? {
        Some(r) => {
            stack.push(r);
            true
        }
        None => false,
    };
    let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<std::io::Result<_>>()?;
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().to_string();
        let r = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
        if name.starts_with('.') {
            continue;
        }
        let ty = e.file_type()?;
        if ty.is_symlink() {
            bail!("E_REGISTRY_BUILD_PATH: {} is a symbolic link; a published item holds plain files only", e.path().display());
        }
        if let Some(why) = secret_like(&name) {
            out.skipped.push(format!("{r} ({why})"));
            continue;
        }
        if ignored(stack, &r, ty.is_dir()) {
            out.skipped.push(format!("{r} (.gitignore)"));
            continue;
        }
        if ty.is_dir() {
            walk(&e.path(), &r, depth + 1, stack, out)?;
        } else if ty.is_file() {
            let size = e.metadata()?.len();
            ensure!(size <= MAX_FILE, "E_REGISTRY_SIZE: {r} is {size} bytes; a file is at most {MAX_FILE} bytes (nothing was read)");
            out.files.push((r, e.path(), size));
        } else {
            // a FIFO, a socket, a device: reading it could block or never end
            out.skipped.push(format!("{r} (not a regular file)"));
        }
    }
    if pushed {
        stack.pop();
    }
    Ok(())
}

/// `key: value` pairs of the YAML front matter of a SKILL.md (flat, one line each).
fn front_matter(text: &str) -> std::collections::BTreeMap<String, String> {
    let mut m = std::collections::BTreeMap::new();
    let mut lines = text.lines();
    if lines.next().map(str::trim_end) != Some("---") {
        return m;
    }
    for l in lines.take_while(|l| l.trim_end() != "---") {
        if let Some((k, v)) = l.split_once(':')
            && !k.starts_with(' ')
        {
            let v = v.trim().trim_matches(|c| c == '"' || c == '\'');
            if !v.is_empty() {
                m.insert(k.trim().to_string(), v.to_string());
            }
        }
    }
    m
}

/// Read a skill folder into an item document (small text inline, the rest by sha256 and size) and the bytes behind it.
/// What reading a skill folder gives: the document, the bytes behind it, what is wrong, and what was left out.
type SkillRead = (Value, Vec<Sent>, Vec<Problem>, Vec<String>);

/// The files that will be sent (path, bytes) and the ones left out, for the confirmation.
type Listing = (Vec<(String, u64)>, Vec<String>);

fn skill_doc(a: &Args, handle: &str) -> Result<SkillRead> {
    let dir = a.target.canonicalize().with_context(|| format!("E_REGISTRY_PUBLISH_TARGET: {} does not exist", a.target.display()))?;
    let skill_md = std::fs::read_to_string(dir.join("SKILL.md")).context("E_REGISTRY_FORMAT: SKILL.md is not UTF-8 text")?;
    let fm = front_matter(&skill_md);
    let name = fm
        .get("name")
        .map(|n| kebab(n))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| kebab(&dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
    let license = a.license.map(String::from).or_else(|| fm.get("license").cloned()).ok_or_else(|| {
        anyhow::anyhow!(
            "E_REGISTRY_LICENSE: a skill needs a licence: add `license: MIT` (an SPDX id) to the SKILL.md front matter or pass --license"
        )
    })?;
    let source = a.source.map(String::from).or_else(|| fm.get("source").cloned()).ok_or_else(|| {
        anyhow::anyhow!(
            "E_REGISTRY_SOURCE: say where the skill comes from: --source https://... (or `source:` in the SKILL.md front matter)"
        )
    })?;
    let mut edges = vec![];
    for t in a.based_on.iter().map(String::as_str).chain(fm.get("basedOn").map(String::as_str).into_iter().flat_map(|l| l.split(','))) {
        edges.push(parse_edge(t.trim())?);
    }
    let mut walked = Walked { files: vec![], skipped: vec![] };
    walk(&dir, "", 0, &mut vec![], &mut walked)?;
    let total: u64 = walked.files.iter().map(|f| f.2).sum();
    ensure!(total <= MAX_TOTAL, "E_REGISTRY_SIZE: the skill is {total} bytes; at most {MAX_TOTAL} bytes are hosted (nothing was read)");
    let skipped = walked.skipped;
    let mut sent = vec![];
    let mut files = vec![];
    for (rel, full, size) in walked.files {
        use std::io::Read;
        let mut bytes = Vec::with_capacity(size.min(1 << 20) as usize);
        std::fs::File::open(&full)
            .and_then(|f| f.take(MAX_FILE + 1).read_to_end(&mut bytes))
            .with_context(|| format!("reading {}", full.display()))?;
        ensure!(bytes.len() as u64 <= MAX_FILE, "E_REGISTRY_SIZE: {rel} grew past {MAX_FILE} bytes while it was read");
        let sha = sha_hex(&bytes);
        let media = crate::regskill::is_large(&rel, 0);
        let inline = !media && bytes.len() <= 256 * 1024 && std::str::from_utf8(&bytes).is_ok();
        files.push(match inline {
            true => json!({ "path": rel, "content": String::from_utf8_lossy(&bytes) }),
            false => json!({ "path": rel, "sha256": sha, "size": bytes.len() }),
        });
        sent.push(Sent { path: rel, bytes, sha });
    }
    let mut doc = json!({
        "name": name, "type": "mosio:skill", "version": fm.get("version").cloned().unwrap_or_else(|| "1.0.0".into()),
        "title": fm.get("title").cloned().unwrap_or_else(|| name.clone()), "description": fm.get("description").cloned().unwrap_or_default(),
        "license": license, "author": fm.get("author").cloned().unwrap_or_else(|| handle.to_string()),
        "source": { "url": source }, "files": files,
    });
    if let Some(c) =
        sent.iter().find(|f| f.path == "credits.json").and_then(|f| serde_json::from_slice::<Value>(&f.bytes).ok()).filter(Value::is_array)
    {
        doc["credits"] = c;
    }
    set_lineage(&mut doc, edges);
    let mut problems = regbuild::publish_problems(&doc_with_sizes(&doc, &sent));
    for f in &sent {
        if let Some(why) = crate::regskill::native_or_archive(&f.bytes) {
            problems.push(Problem {
                code: "E_REGISTRY_FILETYPE".into(),
                at: format!("{name}/{}", f.path),
                message: format!("the file is {why}; native programs, WebAssembly and archives cannot be published"),
                fix: "remove the file".into(),
            });
        }
    }
    Ok((doc, sent, problems, skipped))
}

/// The document with a `size` on every file, as the publishing rules read it.
fn doc_with_sizes(doc: &Value, sent: &[Sent]) -> Value {
    let mut d = doc.clone();
    for f in d["files"].as_array_mut().into_iter().flatten() {
        if let Some(s) = sent.iter().find(|s| f["path"] == s.path.as_str()) {
            f["size"] = json!(s.bytes.len());
        }
    }
    d
}

/// The item's `source` as the cloud wants it: an object with an https `url`.
fn with_source(doc: &mut Value, given: Option<&str>) -> Result<()> {
    let from_doc = match &doc["source"] {
        Value::Object(o) => o.get("url").and_then(Value::as_str).map(String::from),
        Value::String(s) if s.starts_with("https://") => Some(s.clone()),
        _ => None,
    };
    match given.map(String::from).or(from_doc) {
        Some(u) => {
            if !doc["source"].is_object() {
                doc["source"] = json!({});
            }
            doc["source"]["url"] = json!(u);
            Ok(())
        }
        None => bail!("E_REGISTRY_SOURCE: say where the item comes from: --source https://... (the page or repository it is from)"),
    }
}

/// POST one item; when the cloud asks for uploads (`upload_required`) put the files in their slots and send it again.
fn post_item(http: &Http, base: &str, token: &str, doc: &Value, blobs: &[Sent]) -> Result<(u16, Value)> {
    let url = format!("{base}/api/registry/publish");
    for _ in 0..4 {
        let (status, v) = http.json("POST", &url, token, Some(doc))?;
        if status == 409 && v["error"] == "upload_required" {
            for u in v["details"]["uploads"].as_array().into_iter().flatten() {
                let sha = u["sha256"].as_str().unwrap_or("");
                let f = blobs
                    .iter()
                    .find(|b| b.sha == sha)
                    .context("E_REGISTRY_UPLOAD: the cloud asked for a file that is not part of this item")?;
                let put = u["url"].as_str().unwrap_or("");
                ensure_https_or_local(put)?;
                let code = http.put_bytes(put, &f.bytes)?;
                anyhow::ensure!((200..300).contains(&code), "E_REGISTRY_UPLOAD: uploading {} answered HTTP {code}", f.path);
            }
            continue;
        }
        return Ok((status, v));
    }
    bail!("E_REGISTRY_UPLOAD: the cloud still asks for uploads after four tries")
}

fn ensure_https_or_local(url: &str) -> Result<()> {
    let uri: ureq::http::Uri = url.parse().map_err(|_| anyhow::anyhow!("E_REGISTRY_UPLOAD: the upload address is not a URL"))?;
    let auth = uri.authority().map(|a| a.as_str()).unwrap_or("");
    anyhow::ensure!(!auth.contains('@'), "E_REGISTRY_UPLOAD: the upload address carries a user name");
    let host = uri.host().unwrap_or("");
    let local = matches!(host, "127.0.0.1" | "localhost" | "[::1]" | "::1");
    let ok = uri.scheme_str() == Some("https") && !host.is_empty() || uri.scheme_str() == Some("http") && local;
    anyhow::ensure!(ok, "E_REGISTRY_UPLOAD: the upload address is not https");
    Ok(())
}

/// Set (or add) front-matter keys of a markdown file, dropping `remove`; text without front matter gets one.
fn set_front(text: &str, set: &[(&str, String)], remove: &[&str]) -> String {
    let (head, body) = match text.strip_prefix("---\n").and_then(|r| r.split_once("\n---\n")) {
        Some((h, b)) => (h.to_string(), b.to_string()),
        None => (String::new(), text.to_string()),
    };
    let mut lines: Vec<String> = head
        .lines()
        .filter(|l| !remove.iter().chain(set.iter().map(|(k, _)| k)).any(|k| l.strip_prefix(k).is_some_and(|r| r.starts_with(':'))))
        .map(String::from)
        .collect();
    for (k, v) in set {
        lines.push(format!("{k}: {v}"));
    }
    format!("---\n{}\n---\n{body}", lines.join("\n"))
}

/// `mosio registry remix @x/y --as @me/name`: a local copy of an item to modify and publish as your own. It keeps the
/// base's licence terms and credits (LICENSE and CREDITS are copied or written), says what it is based on, and starts
/// at version 0.1.0. Nothing is published.
pub fn remix(from: &str, as_id: &str, to: Option<&Path>) -> Result<Value> {
    let (me, name) = as_id.strip_prefix('@').and_then(|r| r.split_once('/')).context("E_REGISTRY_ID: --as is @yourhandle/new-name")?;
    let name_ok = !name.is_empty()
        && name.len() <= 64
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-');
    anyhow::ensure!(name_ok, "E_REGISTRY_NAME: {name:?} is not a name: lowercase letters, digits and dashes");
    normalize_handle(me)?;
    let (ns, base_name) = crate::regns::resolve(from, None)?;
    let (v, _) = crate::regns::item(&ns, &base_name)?;
    let kind = v["type"].as_str().unwrap_or("");
    anyhow::ensure!(
        ["mosio:skill", "mosio:recipe", "mosio:guide", "mosio:scene"].contains(&kind),
        "E_REGISTRY_TYPE: only skills, recipes, guides and scenes can be remixed (this is {kind})"
    );
    let base_id = format!("{}/{base_name}", ns.name);
    let dir = to.map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from(name));
    anyhow::ensure!(!dir.exists(), "E_REGISTRY_TARGET_EXISTS: {} already exists; nothing was written", dir.display());
    let version = v["version"].as_str().unwrap_or("?");
    let mut files: Vec<(String, Vec<u8>)> = vec![];
    for f in v["files"].as_array().into_iter().flatten() {
        let p = f["path"].as_str().unwrap_or("").to_string();
        anyhow::ensure!(crate::regns::safe_path(&p), "E_REGISTRY_PATH: {base_id} has an unsafe file path {p:?}");
        files.push((p, crate::regns::file_bytes(&ns, f)?));
    }
    let (license, author) = (v["license"].as_str().unwrap_or("?"), v["author"].as_str().unwrap_or("?"));
    let source = v["source"]["url"].as_str().unwrap_or("");
    let has =
        |files: &[(String, Vec<u8>)], pre: &str| files.iter().any(|(p, _)| !p.contains('/') && p.to_ascii_lowercase().starts_with(pre));
    if !has(&files, "license") && !has(&files, "copying") {
        let text = format!(
            "This item is a remix of {base_id} v{version} by {author}, licensed {license}.\nThe licence terms of the original apply to this copy. Original: {source}\n"
        );
        files.push(("LICENSE".into(), text.into_bytes()));
    }
    if !has(&files, "credits") {
        let text = format!("# Credits\n\nBased on {base_id} v{version}\n\n- author: {author}\n- licence: {license}\n- source: {source}\n");
        files.push(("CREDITS.md".into(), text.into_bytes()));
    }
    let mut credits: Vec<Value> = v["credits"].as_array().cloned().unwrap_or_default();
    credits.push(json!({ "author": author, "license": license, "source": source }));
    let edge = format!("{base_id}@{version} remix");
    let mut skill = false;
    for (p, b) in files.iter_mut() {
        if p == "SKILL.md" {
            skill = true;
            let t = String::from_utf8_lossy(b).to_string();
            *b = set_front(
                &t,
                &[
                    ("name", name.to_string()),
                    ("version", "0.1.0".into()),
                    ("license", license.to_string()),
                    ("author", me.to_string()),
                    ("basedOn", format!("\"{edge}\"")),
                ],
                &["source"],
            )
            .into_bytes();
        }
    }
    if skill && !files.iter().any(|(p, _)| p == "credits.json") {
        files.push(("credits.json".into(), serde_json::to_vec_pretty(&credits)?));
    }
    std::fs::create_dir_all(&dir)?;
    let root = dir.canonicalize()?;
    for (p, b) in &files {
        crate::revision::atomic_write(&root, &root.join(p), b)?;
    }
    Ok(json!({ "ok": true, "dir": dir, "id": as_id, "type": kind, "version": "0.1.0", "files": files.len(),
        "basedOn": [{ "item": base_id, "version": version, "relation": "remix" }], "lineage": [format!("remix dari {base_id} v{version}")],
        "license": license, "keeps": ["LICENSE", "CREDITS"],
        "next": format!("edit it, then: mosio registry publish {} --source <where your remix lives>{}", dir.display(),
            if skill { String::new() } else { format!(" --based-on \"{edge}\"") }) }))
}

pub fn run(a: &Args) -> Result<Value> {
    let tmp = tempfile::tempdir()?;
    let http = Http::new();
    let (base, token, handle, to_claim) = if a.dry_run {
        // nothing is sent, so no login: the handle only names the namespace in the preview
        let h = a.handle.map(normalize_handle).transpose()?.unwrap_or_else(|| "you".to_string());
        (String::new(), String::new(), h, false)
    } else {
        let base = cloud_origin(&pick_issuer(a.issuer)?).to_string();
        let token = require_token(a.issuer)?;
        let (h, to_claim) = pick_handle(lookup(&http, &base, &token)?, a.handle)?;
        (base, token, h, to_claim)
    };
    let ns = format!("@{handle}");
    let mut docs: Vec<Value> = vec![];
    let mut blobs: Vec<Sent> = vec![];
    let mut problems: Vec<Problem> = vec![];
    let mut listing: Option<Listing> = None;
    if a.target.is_dir() && a.target.join("SKILL.md").is_file() && !a.target.join("registry.source.json").is_file() {
        let (doc, sent, ps, skipped) = skill_doc(a, &handle)?;
        problems.extend(ps);
        listing = Some((sent.iter().map(|f| (f.path.clone(), f.bytes.len() as u64)).collect::<Vec<_>>(), skipped));
        docs.push(doc);
        blobs = sent;
    } else {
        let src = stage(a.target, &ns, a.license.unwrap_or("CC-BY-4.0"), tmp.path())?;
        let out = tmp.path().join("out");
        let built = regbuild::build(&src, Some(&out), Some(&format!("https://mosio.me/r/{ns}/")))?;
        for it in built["items"].as_array().into_iter().flatten() {
            let name = it["name"].as_str().unwrap_or("");
            if a.item.is_some_and(|w| w != name) {
                continue;
            }
            let mut doc: Value = serde_json::from_str(&std::fs::read_to_string(out.join(format!("{name}.json")))?)?;
            problems.extend(regbuild::publish_problems(&doc));
            with_source(&mut doc, a.source)?;
            set_lineage(&mut doc, a.based_on.iter().map(|t| parse_edge(t)).collect::<Result<Vec<_>>>()?);
            docs.push(doc);
        }
        if let Some(w) = a.item
            && docs.is_empty()
        {
            bail!("E_REGISTRY_PUBLISH_TARGET: the source has no item named {w}");
        }
    }
    if !problems.is_empty() {
        return Err(regbuild::fail(&problems));
    }
    let mut plan = vec![];
    for d in &docs {
        let bytes: u64 = d["files"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|f| f["size"].as_u64().unwrap_or_else(|| f["content"].as_str().map_or(0, |c| c.len() as u64)))
            .sum();
        plan.push(json!({ "id": format!("{ns}/{}", d["name"].as_str().unwrap_or("")), "type": d["type"], "version": d["version"], "license": d["license"],
            "source": d["source"]["url"], "files": d["files"].as_array().map_or(0, Vec::len), "bytes": bytes }));
    }
    if let Some((files, skipped)) = &listing {
        let total: u64 = files.iter().map(|f| f.1).sum();
        eprintln!("mosio: {} file(s), {total} bytes will be sent to {ns}:", files.len());
        for (p, n) in files {
            eprintln!("  {}  ({n} bytes)", regns::plain(p));
        }
        for k in skipped {
            eprintln!("  skipped: {}", regns::plain(k));
        }
        if !a.dry_run && !a.yes && !crate::regskill::confirm(&format!("Send these {} file(s) for review?", files.len())) {
            bail!("E_REGISTRY_CONFIRM: check the file list above and publish with --yes (or answer yes at a terminal); nothing was sent");
        }
        if let Some(p) = plan.first_mut() {
            p["file_list"] = json!(files.iter().map(|f| json!({ "path": f.0, "bytes": f.1 })).collect::<Vec<_>>());
            p["skipped"] = json!(skipped);
        }
    }
    if a.dry_run {
        return Ok(json!({ "ok": true, "dry_run": true, "namespace": ns, "items": plan, "uploaded": false,
            "next": "run without --dry-run (after `mosio login`) to submit it for review" }));
    }
    if to_claim {
        claim(&http, &base, &token, &handle)?;
    }
    let mut published = vec![];
    for d in &docs {
        let name = d["name"].as_str().unwrap_or("");
        let (status, v) = post_item(&http, &base, &token, d, &blobs)?;
        if status != 201 {
            let done = published.iter().map(|p: &Value| p["id"].as_str().unwrap_or("").to_string()).collect::<Vec<_>>();
            let e = cloud_error(status, &v);
            let at = format!("{ns}/{name}");
            return Err(if done.is_empty() {
                anyhow::anyhow!("{e} (publishing {at})")
            } else {
                anyhow::anyhow!("{e} (publishing {at}; already submitted: {})", done.join(", "))
            });
        }
        published.push(json!({ "id": v["id"], "version": v["version"], "url": v["url"], "install": v["install"], "sha256": v["sha256"],
                               "status": v["status"], "scan": v["scan"], "scripts": v["scripts"] }));
    }
    Ok(json!({ "ok": true, "namespace": ns, "handle_claimed": to_claim, "items": plan, "published": published,
        "status": "pending", "message": "dikirim untuk review",
        "next": format!("wait for review: mosio registry status {}", published.first().and_then(|p| p["id"].as_str()).unwrap_or("@handle/name")) }))
}

/// `mosio registry status @handle/name`: the state of every version you submitted of that item.
pub fn status(id: &str, issuer: Option<&str>) -> Result<Value> {
    let (handle, name) = id.strip_prefix('@').and_then(|r| r.split_once('/')).context("E_REGISTRY_ID: write the item as @handle/name")?;
    let http = Http::new();
    let base = cloud_origin(&pick_issuer(issuer)?).to_string();
    let token = require_token(issuer)?;
    let (st, v) = http.json("GET", &format!("{base}/api/registry/items"), &token, None)?;
    if st != 200 {
        return Err(cloud_error(st, &v));
    }
    anyhow::ensure!(v["handle"] == handle, "E_REGISTRY_STATUS: @{handle} is not your handle (yours is {})", v["namespace"]);
    let item = v["items"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|i| i["name"] == name)
        .with_context(|| format!("E_REGISTRY_NOT_FOUND: you have submitted nothing named {id}"))?;
    let versions: Vec<Value> = item["versions"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|x| {
            let state = match x["status"].as_str().unwrap_or("") {
                "pending" => "pending (menunggu review)",
                "approved" if x["yanked"] == true => "approved, yanked",
                "approved" => "approved",
                "rejected" => "rejected",
                o => o,
            };
            json!({ "version": x["version"], "status": x["status"], "state": state, "scan": x["scan"], "reject_reason": x["reject_reason"], "published_at": x["published_at"] })
        })
        .collect();
    Ok(json!({ "ok": true, "id": id, "taken_down": item["taken_down"], "versions": versions }))
}

pub fn text(v: &Value) -> String {
    // what the cloud and the files say is printed as text only: no control characters
    regns::plain_lines(&text_raw(v))
}

fn text_raw(v: &Value) -> String {
    if v["id"].is_string() && v["versions"].is_array() {
        let mut s =
            format!("{}{}\n", v["id"].as_str().unwrap_or(""), if v["taken_down"] == true { " (taken down by the Mosio team)" } else { "" });
        for x in v["versions"].as_array().into_iter().flatten() {
            s.push_str(&format!("  {}  {}", x["version"].as_str().unwrap_or(""), x["state"].as_str().unwrap_or("")));
            if let Some(r) = x["reject_reason"].as_str() {
                s.push_str(&format!(": {r}"));
            }
            s.push('\n');
        }
        return s;
    }
    if v["keeps"].is_array() {
        return format!(
            "remix of {} written to {} (version 0.1.0, licence {} kept, LICENSE and CREDITS included)\n{}\n",
            v["lineage"][0].as_str().unwrap_or(""),
            v["dir"].as_str().unwrap_or(""),
            v["license"].as_str().unwrap_or(""),
            v["next"].as_str().unwrap_or("")
        );
    }
    let mut s = String::new();
    let dry = v["dry_run"] == true;
    s.push_str(&format!("{} under {}:\n", if dry { "would submit" } else { "submitted" }, v["namespace"].as_str().unwrap_or("")));
    for i in v["items"].as_array().into_iter().flatten() {
        s.push_str(&format!(
            "  {} {} ({}, {} files, {} bytes, {}, source {})\n",
            i["id"].as_str().unwrap_or(""),
            i["version"].as_str().unwrap_or(""),
            i["type"].as_str().unwrap_or("").trim_start_matches("mosio:"),
            i["files"],
            i["bytes"],
            i["license"].as_str().unwrap_or(""),
            i["source"].as_str().unwrap_or("")
        ));
    }
    if dry {
        s.push_str("nothing was uploaded (--dry-run)\n");
    } else {
        s.push_str("dikirim untuk review: nobody can install it until the Mosio team approves it.\n");
        for p in v["published"].as_array().into_iter().flatten() {
            let scripts = p["scripts"].as_array().map_or(0, Vec::len);
            s.push_str(&format!(
                "  {} {}: {} (scan: {}, {scripts} script(s))\n",
                p["id"].as_str().unwrap_or(""),
                p["version"].as_str().unwrap_or(""),
                p["status"].as_str().unwrap_or("pending"),
                p["scan"].as_str().unwrap_or("?")
            ));
        }
        s.push_str(&format!("check the state with: {}\n", v["next"].as_str().unwrap_or("mosio registry status @handle/name")));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_upload_address_is_parsed_and_its_host_compared_exactly() {
        for ok in ["https://bucket.r2.cloudflarestorage.com/a?x=1", "http://127.0.0.1:9000/a", "http://localhost:8787/a"] {
            assert!(ensure_https_or_local(ok).is_ok(), "{ok}");
        }
        for bad in [
            "http://localhost.evil.com/a",
            "http://127.0.0.1.evil.com/a",
            "http://localhost@evil.com/a",
            "http://evil.com/a",
            "http://evil.com/?http://localhost",
            "ftp://localhost/a",
            "https://user@example.com/a",
            "not a url",
            "//localhost/a",
        ] {
            assert!(ensure_https_or_local(bad).is_err(), "{bad}");
        }
    }

    #[cfg(unix)] // plants a symlink, FIFO or Unix mode
    #[test]
    fn an_unreadable_gitignore_is_an_error() {
        let d = tempfile::tempdir().unwrap();
        assert!(read_rules(d.path(), "").unwrap().is_none(), "no file, no rules");
        std::fs::create_dir(d.path().join(".gitignore")).unwrap();
        assert!(read_rules(d.path(), "").is_err(), "a folder is not a rule file");
        std::fs::remove_dir(d.path().join(".gitignore")).unwrap();
        std::fs::write(d.path().join(".gitignore"), [0xff, 0xfe, 0x00]).unwrap();
        assert!(read_rules(d.path(), "").is_err(), "not text");
        std::fs::remove_file(d.path().join(".gitignore")).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", d.path().join(".gitignore")).unwrap();
        assert!(read_rules(d.path(), "").is_err(), "a link is refused");
    }

    #[cfg(unix)] // plants a symlink, FIFO or Unix mode
    #[test]
    fn copying_an_item_folder_leaves_out_what_a_skill_folder_leaves_out() {
        let d = tempfile::tempdir().unwrap();
        let (src, dst) = (d.path().join("src"), d.path().join("dst"));
        for (p, c) in [("RECIPE.md", "r"), ("node_modules/x.js", "x"), ("a.pem", "k"), ("tmp/n.md", "n"), ("keep/z.md", "z")] {
            std::fs::create_dir_all(src.join(p).parent().unwrap()).unwrap();
            std::fs::write(src.join(p), c).unwrap();
        }
        std::fs::write(src.join(".gitignore"), "tmp/\n").unwrap();
        assert!(std::process::Command::new("mkfifo").arg(src.join("pipe")).status().unwrap().success());
        copy_tree(&src, &dst, 0).unwrap();
        assert!(dst.join("RECIPE.md").is_file() && dst.join("keep/z.md").is_file());
        for gone in ["node_modules", "a.pem", "tmp", "pipe", ".gitignore"] {
            assert!(!dst.join(gone).exists(), "{gone}");
        }
        std::os::unix::fs::symlink("/etc/passwd", src.join("link")).unwrap();
        assert!(copy_tree(&src, &d.path().join("dst2"), 0).is_err(), "a link is refused");
    }

    #[test]
    fn gitignore_patterns_match_like_git() {
        let rules = |text: &str| {
            let d = tempfile::tempdir().unwrap();
            std::fs::write(d.path().join(".gitignore"), text).unwrap();
            vec![read_rules(d.path(), "").unwrap().unwrap()]
        };
        let r = rules("*.log\nbuild/\n/top.txt\ndocs/*.tmp\n**/cache\n!keep.log\n");
        assert!(ignored(&r, "a.log", false) && ignored(&r, "x/y/a.log", false));
        assert!(!ignored(&r, "keep.log", false), "a later negation wins");
        assert!(ignored(&r, "build", true) && !ignored(&r, "build", false), "a trailing slash is for folders");
        assert!(ignored(&r, "top.txt", false) && !ignored(&r, "x/top.txt", false), "a leading slash anchors");
        assert!(ignored(&r, "docs/a.tmp", false) && !ignored(&r, "docs/x/a.tmp", false), "a star stays inside a folder");
        assert!(ignored(&r, "a/b/cache", true));
        assert!(!ignored(&r, "SKILL.md", false));
    }
}
