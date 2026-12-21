use super::*;

// ------------------------------------------------------------------------------------------------------ import

#[derive(Debug, Serialize, Deserialize, Default)]
pub(super) struct GitMap {
    pub(super) schema: String,
    /// git commit id -> revision id
    #[serde(default)]
    pub(super) commits: BTreeMap<String, String>,
    /// `heads/<git name>` and `tags/<git name>` -> the ref it became and the commit it had at the last import
    #[serde(default)]
    pub(super) refs: BTreeMap<String, MappedRef>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub(super) struct MappedRef {
    pub(super) name: String,
    pub(super) commit: String,
}

pub(super) struct GitCommit {
    pub(super) tree: String,
    pub(super) author_name: String,
    pub(super) when: u64,
    pub(super) message: String,
}

pub(super) fn parse_commit(raw: &[u8]) -> Result<GitCommit> {
    let text = String::from_utf8_lossy(raw);
    let (head, message) = match text.split_once("\n\n") {
        Some((h, m)) => (h, m.to_string()),
        None => (text.trim_end_matches('\n'), String::new()),
    };
    let (mut tree, mut author) = (None, None);
    for l in head.lines() {
        if let Some(t) = l.strip_prefix("tree ") {
            tree = Some(t.to_string());
        } else if let Some(a) = l.strip_prefix("author ") {
            author = Some(a.to_string());
        }
    }
    let author = author.context("E_GIT_FAILED: commit has no author")?;
    let gt = author.rfind('>').context("E_GIT_FAILED: commit author is malformed")?;
    let lt = author[..gt].rfind('<').unwrap_or(0);
    let name = author[..lt].trim().to_string();
    let when: i64 = author[gt + 1..].split_whitespace().next().and_then(|t| t.parse().ok()).unwrap_or(0);
    Ok(GitCommit { tree: tree.context("E_GIT_FAILED: commit has no tree")?, author_name: name, when: when.max(0) as u64, message })
}

#[derive(Default)]
pub(super) struct Trailers {
    pub(super) author: Option<Author>,
    pub(super) model: Option<String>,
    pub(super) prompts: Vec<String>,
    pub(super) ops: Vec<Value>,
    pub(super) take: Option<String>,
    pub(super) merge: Option<Value>,
}

/// The message without its trailer paragraph, and the trailers when the last paragraph is ours (every line is a
/// `Mosio-*` trailer and `Mosio-Revision` is among them).
pub(super) fn split_message(msg: &str) -> (String, Option<Trailers>) {
    let trimmed = msg.trim_end_matches('\n');
    let (body, para) = match trimmed.rfind("\n\n") {
        Some(i) => (&trimmed[..i], &trimmed[i + 2..]),
        None => ("", trimmed),
    };
    let ours = !para.is_empty()
        && para.lines().all(|l| l.starts_with("Mosio-") && l.contains(": "))
        && para.lines().any(|l| l.starts_with("Mosio-Revision: "));
    if !ours {
        return (trimmed.to_string(), None);
    }
    let mut t = Trailers::default();
    for l in para.lines() {
        let Some((k, v)) = l.split_once(": ") else { continue };
        match k {
            "Mosio-Author" => t.author = Author::parse(v).ok(),
            "Mosio-Model" => t.model = Some(v.to_string()),
            "Mosio-Take" => t.take = Some(v.to_string()),
            "Mosio-Prompt" => {
                if let Ok(Value::String(s)) = serde_json::from_str::<Value>(v) {
                    t.prompts.push(s);
                }
            }
            "Mosio-Op" => {
                if let Ok(o) = serde_json::from_str::<Value>(v) {
                    t.ops.push(o);
                }
            }
            "Mosio-Merge" => t.merge = serde_json::from_str(v).ok(),
            _ => {}
        }
    }
    (body.to_string(), Some(t))
}

/// A git ref name as a take or tag name (see [`refs::check_ref_name`]); `None` when nothing valid can be made of it.
pub(super) fn ref_name(git_name: &str) -> Option<String> {
    let mut s: String = git_name
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-') { c } else { '-' })
        .collect();
    while s.contains("..") {
        s = s.replace("..", ".-");
    }
    let mut s = s.trim_start_matches(['.', '_', '-']).to_string();
    s.truncate(refs::MAX_REF_NAME);
    let mut s = s.trim_end_matches('.').to_string();
    if s.ends_with(".lock") {
        s.push('x');
    }
    refs::check_ref_name(&s).ok().map(|_| s)
}

pub(super) fn author_id(name: &str) -> String {
    let s: String = name.chars().filter(|c| !c.is_control()).take(128).collect();
    let s = s.trim();
    if s.is_empty() { "git".to_string() } else { s.to_string() }
}

pub(super) fn valid_import_path(p: &str) -> bool {
    revision::check_revision_path(p).is_ok()
}

pub(super) struct Importer<'a> {
    pub(super) st: &'a Store,
    pub(super) git: &'a Git,
    pub(super) repo: PathBuf,
    pub(super) git_dir: PathBuf,
    pub(super) cat: CatFile,
    /// git blob id -> (digest, is a placeholder)
    pub(super) blobs: HashMap<String, (String, bool)>,
    pub(super) warnings: Vec<Value>,
    pub(super) placeholders: u64,
    /// `path NUL digest` of the manifest placeholders already counted
    pub(super) placeholder_seen: HashSet<String>,
    pub(super) lfs_resolved: u64,
}

impl Importer<'_> {
    pub(super) fn warn(&mut self, code: &str, message: String) {
        if self.warnings.len() < 200 {
            self.warnings.push(json!({ "code": code, "message": message }));
        }
    }

    pub(super) fn put_bytes(&self, bytes: &[u8]) -> Result<String> {
        let d = blake3::hash(bytes).to_hex().to_string();
        self.st.cache().blobs().put(&d, bytes).map_err(|e| anyhow::anyhow!("E_GIT_IMPORT_BLOB: {e}"))?;
        Ok(d)
    }

    /// The object of an lfs pointer, when it is in this repository's lfs storage and intact.
    pub(super) fn lfs_file(&mut self, oid: &str, size: u64) -> Option<PathBuf> {
        let p = lfs_object_path(&self.git_dir, oid);
        let mut f = std::fs::File::open(&p).ok()?;
        let mut h = Sha256::new();
        let (mut n, mut buf) = (0u64, vec![0u8; 1 << 20]);
        loop {
            let k = f.read(&mut buf).ok()?;
            if k == 0 {
                break;
            }
            h.update(&buf[..k]);
            n += k as u64;
        }
        if n == size && hex(&h.finalize()) == oid {
            Some(p)
        } else {
            self.warn("W_GIT_LFS_CORRUPT", format!("lfs object {oid} is present but does not match its pointer; kept as a placeholder"));
            None
        }
    }

    /// The digest a git blob becomes in the store: its bytes, the resolved lfs object, or a placeholder.
    pub(super) fn resolve_blob(&mut self, oid: &str, path: &str) -> Result<String> {
        if let Some((d, _)) = self.blobs.get(oid) {
            return Ok(d.clone());
        }
        let (_, bytes) = self.cat.get(oid)?;
        let (digest, ph) = match parse_pointer(&bytes) {
            Some((lfs_oid, size)) => match self.lfs_file(&lfs_oid, size) {
                Some(p) => {
                    let d = self.st.cache().blobs().put_path(&p, None).map_err(|e| anyhow::anyhow!("E_GIT_IMPORT_BLOB: {e}"))?;
                    self.lfs_resolved += 1;
                    (d, false)
                }
                None => {
                    self.placeholders += 1;
                    self.warn(
                        "W_GIT_LFS_MISSING",
                        format!("{path}: lfs object {lfs_oid} is not available; kept as a placeholder (git lfs fetch, then import again)"),
                    );
                    (self.put_bytes(&bytes)?, true)
                }
            },
            None => (self.put_bytes(&bytes)?, false),
        };
        self.blobs.insert(oid.to_string(), (digest.clone(), ph));
        Ok(digest)
    }

    /// The files of a git tree as a revision's `path -> digest` map.
    pub(super) fn files_of(&mut self, tree: &str) -> Result<BTreeMap<String, String>> {
        let listing = self.git.out(Some(&self.repo), &["ls-tree", "-r", "-z", "--full-tree", tree])?;
        let mut entries: Vec<(String, String)> = Vec::new();
        for rec in listing.split(|b| *b == 0).filter(|r| !r.is_empty()) {
            let s = String::from_utf8_lossy(rec).into_owned();
            let Some((meta, path)) = s.split_once('\t') else { continue };
            let m: Vec<&str> = meta.split(' ').collect();
            if m.len() != 3 {
                continue;
            }
            if m[1] != "blob" || m[0] == "120000" {
                self.warn(
                    "W_GIT_PATH_SKIPPED",
                    format!("{path}: a {} is not part of a Mosio project; skipped", if m[0] == "120000" { "symlink" } else { "submodule" }),
                );
                continue;
            }
            if std::str::from_utf8(path.as_bytes()).is_err() || path.contains('\\') || !valid_import_path(path) {
                self.warn("W_GIT_PATH_SKIPPED", format!("{path}: not a tracked project path; skipped"));
                continue;
            }
            entries.push((path.to_string(), m[2].to_string()));
        }
        let mut files = BTreeMap::new();
        let mut manifest: Vec<(String, String, u64)> = Vec::new();
        for (path, oid) in entries {
            if path == ".gitattributes" || path == ".gitignore" {
                let (_, bytes) = self.cat.get(&oid)?;
                if let Some(rest) = strip_block(&String::from_utf8_lossy(&bytes)) {
                    if !rest.is_empty() {
                        files.insert(path, self.put_bytes(rest.as_bytes())?);
                    }
                    continue;
                }
            } else if path == MANIFEST_FILE {
                let (_, bytes) = self.cat.get(&oid)?;
                if let Ok(v) = serde_json::from_slice::<Value>(&bytes)
                    && v["schema"] == MANIFEST_SCHEMA
                {
                    for m in v["media"].as_array().into_iter().flatten() {
                        if let (Some(p), Some(d)) = (m["path"].as_str(), m["digest"].as_str())
                            && crate::store::is_digest(d)
                            && valid_import_path(p)
                        {
                            manifest.push((p.to_string(), d.to_string(), m["size"].as_u64().unwrap_or(0)));
                        }
                    }
                    continue;
                }
            }
            let d = self.resolve_blob(&oid, &path)?;
            files.insert(path, d);
        }
        for (p, d, size) in manifest {
            if files.contains_key(&p) {
                continue;
            }
            if self.st.cache().blobs().has(&d).unwrap_or(false) {
                files.insert(p, d);
            } else {
                if self.placeholder_seen.insert(format!("{p}\0{d}")) {
                    self.placeholders += 1;
                    self.warn(
                        "W_GIT_MEDIA_EXCLUDED",
                        format!("{p}: excluded media {d} is not in this project's store; written as a placeholder"),
                    );
                }
                files.insert(p, self.put_bytes(placeholder::text(&d, size).as_bytes())?);
            }
        }
        Ok(files)
    }
}

pub(super) fn is_ancestor(st: &Store, anc: &str, of: &str) -> bool {
    let mut seen: HashSet<String> = HashSet::new();
    let mut stack = vec![of.to_string()];
    while let Some(id) = stack.pop() {
        if id == anc {
            return true;
        }
        if seen.len() > 200_000 || !seen.insert(id.clone()) {
            continue;
        }
        if let Ok(r) = st.load_record(&id) {
            stack.extend(r.parents);
        }
    }
    false
}

pub(super) fn read_map(dir: &Path) -> Result<GitMap> {
    match revision::read_small(dir, GIT_MAP, 256 << 20) {
        None => Ok(GitMap { schema: MAP_SCHEMA.into(), ..Default::default() }),
        Some(b) => {
            let m: GitMap = serde_json::from_slice(&b).context("E_GIT_MAP: .mosio/git-map.json is not a git map")?;
            ensure!(m.schema == MAP_SCHEMA, "E_GIT_MAP: .mosio/git-map.json has schema {:?}; this engine reads {MAP_SCHEMA}", m.schema);
            Ok(m)
        }
    }
}
