use super::*;

// ------------------------------------------------------------------------------------------------------ export

pub struct ExportOpts {
    pub refs: Vec<String>,
    pub media: Media,
    pub inline_cap: u64,
    pub author_map: Option<PathBuf>,
}

#[derive(Debug, Serialize, Deserialize, Default)]
pub(super) struct ExportState {
    pub(super) schema: String,
    #[serde(default)]
    pub(super) settings: Value,
    #[serde(default)]
    pub(super) commits: BTreeMap<String, String>,
}

/// What a file of a revision becomes in the git tree.
#[derive(Clone)]
pub(super) enum Content {
    /// the file's bytes
    Plain(String),
    /// a git-lfs pointer for the file
    Pointer(String),
    /// text the bridge generates
    Gen(Vec<u8>),
}

impl Content {
    pub(super) fn key(&self) -> String {
        match self {
            Content::Plain(d) => format!("p:{d}"),
            Content::Pointer(d) => format!("l:{d}"),
            Content::Gen(b) => format!("g:{}", blake3::hash(b).to_hex()),
        }
    }
}

pub(super) type RefList = Vec<(String, String)>;

pub(super) struct Identity {
    pub(super) name_email: String,
}

pub(super) fn parse_identity(s: &str) -> Result<String> {
    let s = s.trim();
    let ok = s.ends_with('>')
        && s.matches('<').count() == 1
        && s.matches('>').count() == 1
        && s.find('<').is_some_and(|i| i > 0)
        && !s.chars().any(|c| c.is_control());
    ensure!(ok, "E_GIT_AUTHOR_MAP: {s:?} is not `Name <email>`");
    Ok(s.to_string())
}

pub(super) struct AuthorMap {
    pub(super) by_author: HashMap<String, String>,
    pub(super) fallback: String,
}

impl AuthorMap {
    pub(super) fn load(path: Option<&Path>) -> Result<AuthorMap> {
        let mut m = AuthorMap { by_author: HashMap::new(), fallback: DEFAULT_IDENTITY.to_string() };
        if let Some(p) = path {
            let b = std::fs::read(p).with_context(|| format!("E_GIT_AUTHOR_MAP: cannot read {}", p.display()))?;
            let v: BTreeMap<String, String> = serde_json::from_slice(&b)
                .with_context(|| "E_GIT_AUTHOR_MAP: the author map is a JSON object of \"kind:id\" (or \"*\") to \"Name <email>\"")?;
            for (k, val) in v {
                let id = parse_identity(&val)?;
                if k == "*" {
                    m.fallback = id;
                } else {
                    Author::parse(&k).map_err(|e| anyhow::anyhow!("E_GIT_AUTHOR_MAP: key {k:?}: {e:#}"))?;
                    m.by_author.insert(k, id);
                }
            }
        }
        Ok(m)
    }

    pub(super) fn identity(&self, a: Option<&Author>) -> Identity {
        let name_email = a.and_then(|a| self.by_author.get(&format!("{}:{}", a.kind, a.id))).unwrap_or(&self.fallback).clone();
        Identity { name_email }
    }

    pub(super) fn fingerprint(&self) -> String {
        let mut keys: Vec<_> = self.by_author.iter().collect();
        keys.sort();
        blake3::hash(json!({ "map": keys, "fallback": self.fallback }).to_string().as_bytes()).to_hex()[..16].to_string()
    }
}

pub(super) fn commit_message(r: &Revision) -> String {
    let mut m = r.message.trim_end_matches('\n').to_string();
    if !m.is_empty() {
        m.push_str("\n\n");
    }
    m.push_str(&format!("Mosio-Revision: {}\n", r.id));
    if let Some(a) = &r.author {
        m.push_str(&format!("Mosio-Author: {}:{}\n", a.kind, a.id));
    }
    if let Some(t) = &r.take {
        m.push_str(&format!("Mosio-Take: {t}\n"));
    }
    if let Some(x) = &r.model {
        m.push_str(&format!("Mosio-Model: {x}\n"));
    }
    for p in &r.prompt {
        m.push_str(&format!("Mosio-Prompt: {}\n", Value::String(p.clone())));
    }
    for o in &r.ops {
        m.push_str(&format!("Mosio-Op: {o}\n"));
    }
    if let Some(x) = &r.merge {
        m.push_str(&format!("Mosio-Merge: {x}\n"));
    }
    m
}

/// A path as fast-import reads it: quoted when it holds anything but plain characters.
pub(super) fn c_quote(path: &str) -> String {
    if !path.bytes().any(|b| b < 0x20 || b == b'"' || b == b'\\' || b == 0x7f) && !path.starts_with(' ') {
        return path.to_string();
    }
    let mut out = Vec::with_capacity(path.len() + 2);
    out.push(b'"');
    for b in path.bytes() {
        match b {
            b'"' => out.extend_from_slice(b"\\\""),
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\t' => out.extend_from_slice(b"\\t"),
            b if b < 0x20 || b == 0x7f => out.extend_from_slice(format!("\\{b:03o}").as_bytes()),
            b => out.push(b),
        }
    }
    out.push(b'"');
    String::from_utf8(out).unwrap_or_default()
}

pub(super) fn gitignore_escape(path: &str) -> String {
    let mut s = String::from("/");
    for (i, c) in path.chars().enumerate() {
        if matches!(c, '*' | '?' | '[' | ']' | '\\') || (i == 0 && matches!(c, '!' | '#')) || c == ' ' && i + 1 == path.chars().count() {
            s.push('\\');
        }
        s.push(c);
    }
    s
}

pub(super) struct Exporter<'a> {
    pub(super) st: &'a Store,
    pub(super) git_dir: PathBuf,
    pub(super) media: Media,
    pub(super) cap: u64,
    pub(super) lfs_seen: HashMap<String, (String, u64)>,
    pub(super) lfs_new: u64,
    pub(super) lfs_bytes: u64,
}

impl Exporter<'_> {
    pub(super) fn file_text(&self, digest: &str) -> String {
        self.st.cache().blobs().get(digest).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
    }

    /// What the git tree holds for a revision's files.
    pub(super) fn plan(&self, files: &BTreeMap<String, String>) -> Result<BTreeMap<String, Content>> {
        let blobs = self.st.cache().blobs();
        let mut out = BTreeMap::new();
        let mut excluded: Vec<(String, String, u64)> = Vec::new();
        let mut too_big: Vec<String> = Vec::new();
        for (path, digest) in files {
            if !is_media(path) {
                out.insert(path.clone(), Content::Plain(digest.clone()));
                continue;
            }
            match self.media {
                Media::Lfs => {
                    out.insert(path.clone(), Content::Pointer(digest.clone()));
                }
                Media::Exclude => excluded.push((path.clone(), digest.clone(), blobs.size(digest).unwrap_or(0))),
                Media::Inline => {
                    if blobs.size(digest).unwrap_or(0) > self.cap {
                        too_big.push(path.clone());
                    }
                    out.insert(path.clone(), Content::Plain(digest.clone()));
                }
            }
        }
        ensure!(
            too_big.is_empty(),
            "E_GIT_INLINE_CAP: {} media file(s) are larger than --inline-cap {} ({}{}); use --media lfs or exclude, or raise the cap",
            too_big.len(),
            self.cap,
            too_big.iter().take(3).cloned().collect::<Vec<_>>().join(", "),
            if too_big.len() > 3 { ", ..." } else { "" }
        );
        match self.media {
            Media::Lfs => {
                let mut body = String::new();
                for e in MEDIA_EXTS {
                    for x in [e.to_string(), e.to_ascii_uppercase()] {
                        body.push_str(&format!("*.{x} filter=lfs diff=lfs merge=lfs -text\n"));
                    }
                }
                let user = files.get(".gitattributes").map(|d| self.file_text(d)).unwrap_or_default();
                out.insert(".gitattributes".into(), Content::Gen(with_block(&user, &body).into_bytes()));
            }
            Media::Exclude => {
                ensure!(
                    !files.contains_key(MANIFEST_FILE),
                    "E_GIT_EXPORT_PATH: the project has a file named {MANIFEST_FILE}, which --media exclude writes; rename it"
                );
                let body: String = excluded.iter().map(|(p, _, _)| format!("{}\n", gitignore_escape(p))).collect();
                let user = files.get(".gitignore").map(|d| self.file_text(d)).unwrap_or_default();
                out.insert(".gitignore".into(), Content::Gen(with_block(&user, &body).into_bytes()));
                let manifest = json!({
                    "schema": MANIFEST_SCHEMA,
                    "media": excluded.iter().map(|(p, d, s)| json!({ "path": p, "digest": d, "size": s })).collect::<Vec<_>>(),
                });
                let mut text = serde_json::to_string_pretty(&manifest)?;
                text.push('\n');
                out.insert(MANIFEST_FILE.into(), Content::Gen(text.into_bytes()));
            }
            Media::Inline => {}
        }
        Ok(out)
    }

    /// The bytes git stores for an item, and (for a pointer) the lfs object written beside the repository.
    pub(super) fn bytes_of(&mut self, c: &Content) -> Result<Vec<u8>> {
        match c {
            Content::Plain(d) => Ok(self.st.cache().blobs().get(d).map_err(|e| anyhow::anyhow!("E_GIT_EXPORT_BLOB: {e}"))?),
            Content::Gen(b) => Ok(b.clone()),
            Content::Pointer(d) => {
                let (oid, size) = self.lfs_object(d)?;
                Ok(lfs_pointer(&oid, size).into_bytes())
            }
        }
    }

    /// sha256 and size of a media blob, with a copy in `.git/lfs/objects` (where `git lfs push` looks).
    pub(super) fn lfs_object(&mut self, digest: &str) -> Result<(String, u64)> {
        if let Some(x) = self.lfs_seen.get(digest) {
            return Ok(x.clone());
        }
        let blobs = self.st.cache().blobs();
        let tmp_dir = self.git_dir.join("lfs/tmp");
        std::fs::create_dir_all(&tmp_dir)?;
        let tmp = tempfile::NamedTempFile::new_in(&tmp_dir)?;
        let mut h = Sha256::new();
        let mut size = 0u64;
        {
            let mut w = BufWriter::new(tmp.as_file());
            let mut put = |chunk: &[u8]| -> Result<()> {
                h.update(chunk);
                size += chunk.len() as u64;
                w.write_all(chunk)?;
                Ok(())
            };
            match blobs.verified_path(digest).and_then(|p| std::fs::File::open(p).ok()) {
                Some(mut f) => {
                    let mut buf = vec![0u8; 1 << 20];
                    loop {
                        let n = f.read(&mut buf)?;
                        if n == 0 {
                            break;
                        }
                        put(&buf[..n])?;
                    }
                }
                None => put(&blobs.get(digest).map_err(|e| anyhow::anyhow!("E_GIT_EXPORT_BLOB: {e}"))?)?,
            }
            w.flush()?;
        }
        let oid = hex(&h.finalize());
        let dst = lfs_object_path(&self.git_dir, &oid);
        if !dst.exists() {
            std::fs::create_dir_all(dst.parent().context("lfs path")?)?;
            tmp.persist(&dst).map_err(|e| anyhow::anyhow!("E_GIT_FAILED: cannot write {}: {e}", dst.display()))?;
            self.lfs_new += 1;
            self.lfs_bytes += size;
        }
        self.lfs_seen.insert(digest.to_string(), (oid.clone(), size));
        Ok((oid, size))
    }
}

pub(super) fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub(super) fn write_data(w: &mut impl Write, bytes: &[u8]) -> std::io::Result<()> {
    writeln!(w, "data {}", bytes.len())?;
    w.write_all(bytes)?;
    w.write_all(b"\n")
}

/// Revision ids reachable from `tips`, parents before children (depth-first, so the order is the same on every run).
pub(super) fn topo_order(st: &Store, tips: &[String]) -> Result<(Vec<String>, HashMap<String, Revision>)> {
    let mut order = Vec::new();
    let mut recs: HashMap<String, Revision> = HashMap::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut stack: Vec<(String, bool)> = tips.iter().rev().map(|t| (t.clone(), false)).collect();
    while let Some((id, done)) = stack.pop() {
        if done {
            order.push(id);
            continue;
        }
        if !seen.insert(id.clone()) {
            continue;
        }
        let rec = st.load_record(&id).map_err(|e| anyhow::anyhow!("E_GIT_EXPORT_REVISION: revision {id} is unreadable: {e:#}"))?;
        stack.push((id.clone(), true));
        for p in rec.parents.iter().rev() {
            if !seen.contains(p) {
                stack.push((p.clone(), false));
            }
        }
        recs.insert(id, rec);
    }
    Ok((order, recs))
}

pub(super) fn read_export_state(git_dir: &Path) -> Result<Option<ExportState>> {
    match std::fs::read(git_dir.join(EXPORT_STATE)) {
        Ok(b) => {
            let s: ExportState = serde_json::from_slice(&b).context("E_GIT_EXPORT_DIR: .git/mosio/export.json is damaged")?;
            ensure!(s.schema == EXPORT_SCHEMA, "E_GIT_EXPORT_DIR: .git/mosio/export.json has schema {:?}", s.schema);
            Ok(Some(s))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => bail!("E_GIT_EXPORT_DIR: cannot read .git/mosio/export.json: {e}"),
    }
}

pub(super) fn write_file_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().context("path has no parent")?;
    std::fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| anyhow::anyhow!("cannot write {}: {e}", path.display()))?;
    Ok(())
}
