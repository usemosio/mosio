//! Agent skills from a namespace: `mosio add @handle/name` installs the whole skill (SKILL.md, scripts, assets) into the
//! user's agent, `mosio remove` takes exactly that back out, `mosio install` restores what a project's lock records.
//!
//! Layout. A project install puts SKILL.md, the scripts and every small file in the repository, so they are committed
//! (`.claude/skills/<name>/`, and the same for the other agents). A *large* file (over 1 MiB, or a media file) lives in
//! the blob cache (`<MOSIO_HOME or ~/.mosio>/registry/blobs/<sha256>`, re-verified on every read) and is copied into the
//! skill folder next to a `.gitignore` that lists it, so it is not committed. The project lock `.mosio/skills.lock.json`
//! records the skill, its version and a sha256 for every file; `mosio install` restores what is missing from the cache
//! (or downloads it) and verifies the hashes, like `npm ci`. A global install (`--global`) goes to the home directory and
//! its lock lives there.
//!
//! Safety. Scripts are never run and never get an executable bit. A skill with scripts is installed only after a yes at
//! a terminal or with `--yes`. The bytes are checked again here: no native programs or archives, no unsafe paths.
//! Dependencies (requirements.txt, package.json) are listed with the exact commands and never installed.

use crate::regns::{self, Ns};
use crate::{mcp, revision};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

/// A file bigger than this, or any media file, is a *large* asset: cached, and kept out of git.
pub const LARGE_BYTES: u64 = 1 << 20;
const MEDIA: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "avif", "ico", "bmp", "mp3", "wav", "ogg", "m4a", "aac", "flac", "opus", "mp4", "webm", "mov",
    "mkv", "woff", "woff2", "ttf", "otf",
];
const LOCK: &str = ".mosio/skills.lock.json";
const SCHEMA: &str = "mosio.skills-lock/1";
const AGENTS: &[(&str, &str)] =
    &[("claude", ".claude/skills"), ("codex", ".codex/skills"), ("cursor", ".cursor/skills"), ("agents", ".agents/skills")];

fn sha_hex(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

fn ext(path: &str) -> String {
    path.rsplit('/').next().and_then(|b| b.rsplit_once('.')).map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

/// Large asset: cached and ignored by git.
pub fn is_large(path: &str, size: u64) -> bool {
    size > LARGE_BYTES || MEDIA.contains(&ext(path).as_str())
}

/// A native program or an archive, by its first bytes (never by its name).
pub fn native_or_archive(b: &[u8]) -> Option<&'static str> {
    let starts = |m: &[u8]| b.starts_with(m);
    if starts(b"\x7fELF") {
        return Some("a native program (ELF)");
    }
    if [
        &[0xfe, 0xed, 0xfa, 0xce][..],
        &[0xfe, 0xed, 0xfa, 0xcf],
        &[0xce, 0xfa, 0xed, 0xfe],
        &[0xcf, 0xfa, 0xed, 0xfe],
        &[0xca, 0xfe, 0xba, 0xbe],
    ]
    .iter()
    .any(|m| starts(m))
    {
        return Some("a native program (Mach-O)");
    }
    if starts(b"MZ")
        && b.get(0x3c..0x40).is_some_and(|o| {
            let at = u32::from_le_bytes([o[0], o[1], o[2], o[3]]) as usize;
            b.get(at..at + 4) == Some(b"PE\0\0")
        })
    {
        return Some("a native program (Windows PE)");
    }
    if starts(b"\0asm") {
        return Some("WebAssembly");
    }
    let archive = starts(b"PK\x03\x04")
        || starts(&[0x1f, 0x8b])
        || starts(b"BZh")
        || starts(&[0xfd, b'7', b'z', b'X', b'Z', 0])
        || starts(b"7z\xbc\xaf\x27\x1c")
        || starts(b"Rar!")
        || starts(&[0x28, 0xb5, 0x2f, 0xfd])
        || b.get(257..262) == Some(b"ustar");
    archive.then_some("an archive")
}

/// The language of a file an agent may run, from its name and its first line. The same rule the server applies.
pub fn script_language(path: &str, head: &[u8]) -> Option<&'static str> {
    let base = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    match base.as_str() {
        "requirements.txt" => return Some("python-requirements"),
        "package.json" => return Some("node-manifest"),
        _ => {}
    }
    let by_ext = match ext(path).as_str() {
        "py" => Some("python"),
        "js" | "cjs" | "mjs" | "jsx" => Some("javascript"),
        "ts" | "tsx" | "mts" | "cts" => Some("typescript"),
        "sh" | "bash" | "zsh" => Some("shell"),
        "ps1" => Some("powershell"),
        "bat" | "cmd" => Some("batch"),
        "rb" => Some("ruby"),
        "pl" => Some("perl"),
        "lua" => Some("lua"),
        _ => None,
    };
    if by_ext.is_some() {
        return by_ext;
    }
    let first = head.split(|b| *b == b'\n').next()?;
    let line = std::str::from_utf8(first).ok()?.strip_prefix("#!")?;
    let prog = line.split_whitespace().map(|w| w.rsplit('/').next().unwrap_or(w)).find(|w| *w != "env")?;
    Some(if prog.starts_with("python") {
        "python"
    } else if prog == "node" || prog == "deno" || prog == "bun" {
        "javascript"
    } else if ["sh", "bash", "zsh", "dash", "ksh"].contains(&prog) {
        "shell"
    } else {
        "script"
    })
}

/// Where the skills of `agent` live under `base`.
fn agent_dir(agent: &str) -> Option<&'static str> {
    AGENTS.iter().find(|(a, _)| *a == agent).map(|(_, d)| *d)
}

/// A skill folder the lock may name: `<agent folder>/<kebab name>`, nothing else.
fn safe_skill_dir(rel: &str) -> bool {
    AGENTS.iter().any(|(_, d)| {
        rel.strip_prefix(d)
            .and_then(|r| r.strip_prefix('/'))
            .is_some_and(|n| !n.is_empty() && n.len() <= 64 && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
    })
}

/// The skill folder a lock entry names, if it is `<that agent's skills folder>/<name>` and nothing else. The lock is a
/// file in the project (anyone can hand you one): it is checked against what `mosio add` itself would have written.
fn lock_dir<'a>(g: &'a Value, name: &str) -> Option<&'a str> {
    let rel = g["dir"].as_str()?;
    let agent_root = agent_dir(g["agent"].as_str()?)?;
    (safe_skill_dir(rel) && rel == format!("{agent_root}/{name}")).then_some(rel)
}

/// The skill folder `rel` below `base`, reached one component at a time without following a link: a symlinked `.claude`
/// (or any component) is an error, not a way out of the project. `None`: the folder is not there.
fn open_skill(base: &Path, rel: &str) -> Result<Option<crate::safefs::Root>> {
    let root = crate::safefs::Root::open(base)?;
    match root.sub(Path::new(rel), false) {
        Ok(r) => Ok(Some(r)),
        Err(e) => {
            let mut cur = base.to_path_buf();
            for part in rel.split('/') {
                cur.push(part);
                match cur.symlink_metadata() {
                    Ok(m) if m.file_type().is_symlink() => return Err(e),
                    Ok(_) => {}
                    Err(n) if n.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                    Err(_) => return Err(e),
                }
            }
            Err(e)
        }
    }
}

fn home() -> Result<PathBuf> {
    crate::platform::user_home().context("E_REGISTRY_HOME: no home directory (HOME / USERPROFILE); cannot find the global skills folder")
}

/// The agents to install into, and the ones found on this machine. `--agent` (comma list) overrides; otherwise Claude
/// always, plus every other agent whose folder (or, for a global install, whose program) is present.
fn agents(base: &Path, global: bool, wanted: Option<&str>) -> Result<(Vec<&'static str>, Vec<&'static str>)> {
    let mut detected: Vec<&'static str> = Vec::new();
    for (a, dir) in AGENTS {
        let root = dir.split('/').next().unwrap_or("");
        if base.join(root).is_dir() {
            detected.push(a);
        }
    }
    if global {
        let path = std::env::var_os("PATH");
        for c in mcp::detect(base, path.as_deref()) {
            let n = match c {
                mcp::Client::Claude => "claude",
                mcp::Client::Codex => "codex",
                mcp::Client::Cursor => "cursor",
                // registry skills have no Antigravity location yet; its MCP entry is enough
                mcp::Client::Antigravity => continue,
            };
            if !detected.contains(&n) {
                detected.push(n);
            }
        }
    }
    let chosen: Vec<&'static str> = match wanted {
        Some(w) => {
            let mut v = Vec::new();
            for part in w.split(',').map(str::trim).filter(|p| !p.is_empty()) {
                let (a, _) = AGENTS
                    .iter()
                    .find(|(a, _)| *a == part)
                    .with_context(|| format!("E_USAGE: --agent must be claude, codex, cursor or agents (got {part:?})"))?;
                if !v.contains(a) {
                    v.push(*a);
                }
            }
            ensure!(!v.is_empty(), "E_USAGE: --agent names no agent");
            v
        }
        None => {
            let mut v = vec!["claude"];
            v.extend(detected.iter().copied().filter(|a| *a != "claude"));
            v
        }
    };
    Ok((chosen, detected))
}

fn lock_path(base: &Path) -> PathBuf {
    base.join(LOCK)
}

fn read_lock(base: &Path) -> Vec<Value> {
    std::fs::read_to_string(lock_path(base))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v["skills"].as_array().cloned())
        .unwrap_or_default()
}

fn write_lock(base: &Path, skills: &[Value]) -> Result<()> {
    let mut sorted = skills.to_vec();
    sorted.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    let doc = json!({ "schema": SCHEMA, "skills": sorted });
    let mut text = serde_json::to_string_pretty(&doc)?;
    text.push('\n');
    revision::atomic_write(base, &lock_path(base), text.as_bytes())
}

pub(crate) fn confirm(prompt: &str) -> bool {
    if !std::io::stdin().is_terminal() {
        return false;
    }
    eprint!("{prompt} [y/N] ");
    std::io::stderr().flush().ok();
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).is_ok() && matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes" | "ya")
}

struct Fetched {
    path: String,
    /// the bytes of a small or inline file; empty for one that lives in the blob cache (`cache`)
    bytes: Vec<u8>,
    /// a large file, already downloaded and verified in the blob cache: copied from there, never held in memory
    cache: Option<PathBuf>,
    /// the first bytes (enough to see a shebang)
    head: Vec<u8>,
    size: u64,
    sha: String,
    large: bool,
    url: Option<String>,
}

/// All the files of one skill together: more is refused before anything is downloaded.
pub const MAX_INSTALL_BYTES: u64 = 500 << 20;
const MAX_FILE_READ: u64 = 64 << 20;

/// Every file of the item: bytes read from the document, or a verified file in the blob cache (downloaded to disk when
/// missing; size and sha256 checked), then checked again for native code and archives. The sizes the item declares are
/// added up first: a skill over the total cap is refused before a byte is fetched.
fn fetch_all(ns: &Ns, v: &Value, full: &str) -> Result<Vec<Fetched>> {
    let declared: u64 = v["files"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|f| f["size"].as_u64().unwrap_or_else(|| f["content"].as_str().map_or(0, |c| c.len() as u64)))
        .sum();
    ensure!(
        declared <= MAX_INSTALL_BYTES,
        "E_REGISTRY_SIZE: {full} is {declared} bytes; a skill is installed up to {MAX_INSTALL_BYTES} bytes; nothing was written"
    );
    let mut out = Vec::new();
    let mut total = 0u64;
    for f in v["files"].as_array().into_iter().flatten() {
        let path = f["path"].as_str().unwrap_or("").to_string();
        ensure!(regns::safe_path(&path), "E_REGISTRY_PATH: {full} has an unsafe file path {path:?}");
        let url = f["url"].as_str().map(String::from);
        let (bytes, cache, head, size, sha) = if url.is_some() {
            let (blob, head) = regns::file_cached(ns, f)?;
            if let Some(why) = native_or_archive(&head) {
                bail!("E_REGISTRY_UNSAFE_FILE: {full} file {path} is {why}; nothing was written");
            }
            let size = f["size"].as_u64().unwrap_or(0);
            let sha = f["sha256"].as_str().unwrap_or("").to_string();
            (Vec::new(), Some(blob), head, size, sha)
        } else {
            let bytes = regns::file_bytes(ns, f)?;
            if let Some(why) = native_or_archive(&bytes) {
                bail!("E_REGISTRY_UNSAFE_FILE: {full} file {path} is {why}; nothing was written");
            }
            let sha = sha_hex(&bytes);
            if let Some(want) = f["sha256"].as_str() {
                ensure!(sha == want, "E_REGISTRY_HASH: {full} file {path} has sha256 {sha}, the item says {want}; nothing was written");
            }
            let head = bytes[..bytes.len().min(1024)].to_vec();
            let size = bytes.len() as u64;
            (bytes, None, head, size, sha)
        };
        total += size;
        ensure!(total <= MAX_INSTALL_BYTES, "E_REGISTRY_SIZE: {full} is more than {MAX_INSTALL_BYTES} bytes; nothing was written");
        let large = is_large(&path, size);
        out.push(Fetched { path, bytes, cache, head, size, sha, large, url });
    }
    Ok(out)
}

/// A word for a shell: left alone when it has only safe characters, else in single quotes.
fn shell_quote(s: &str) -> String {
    if !s.is_empty()
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'/' | b'@' | b'+' | b',' | b'=' | b':'))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

/// The commands to install what the skill's dependency files ask for. Never run.
fn dependency_commands(files: &[Fetched], dir_rel: &str) -> Vec<String> {
    let mut cmds = Vec::new();
    for f in files {
        let base = f.path.rsplit('/').next().unwrap_or("");
        let (parent, _) = f.path.rsplit_once('/').unwrap_or(("", ""));
        let at = if parent.is_empty() { dir_rel.to_string() } else { format!("{dir_rel}/{parent}") };
        match base {
            "requirements.txt" => cmds.push(format!("pip install -r {}", shell_quote(&format!("{dir_rel}/{}", f.path)))),
            "package.json" => cmds.push(format!("npm install --prefix {}", shell_quote(&at))),
            _ => {}
        }
    }
    cmds
}

fn credit_line(v: &Value) -> String {
    let src = v["source"]["url"].as_str().unwrap_or("(no source)");
    let commit = v["source"]["commit"].as_str().map(|c| format!(" @ {}", &c[..c.len().min(12)])).unwrap_or_default();
    // every word here is the publisher's: printed without control characters
    regns::plain(&format!(
        "license {} | source {src}{commit} | author {} | publisher {}",
        v["license"].as_str().unwrap_or("?"),
        v["author"].as_str().unwrap_or("?"),
        v["publisher"].as_str().unwrap_or("(namespace owner)")
    ))
}

thread_local! {
    /// The skills being installed right now, outermost first: a dependency that names one of them is a cycle.
    static INSTALLING: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Leaves the stack of skills being installed when it goes out of scope, however `add` ends.
struct Installing;

impl Installing {
    fn enter(full: &str) -> Result<Installing> {
        INSTALLING.with(|s| {
            let mut s = s.borrow_mut();
            if let Some(at) = s.iter().position(|x| x == full) {
                let cycle = s[at..].iter().map(String::as_str).chain([full]).collect::<Vec<_>>().join(" -> ");
                bail!("E_REGISTRY_DEPENDENCY: a dependency cycle ({cycle}); nothing was written");
            }
            ensure!(
                s.len() < regns::MAX_DEP_DEPTH,
                "E_REGISTRY_DEPENDENCY: {full} is more than {} dependencies deep; nothing was written",
                regns::MAX_DEP_DEPTH
            );
            s.push(full.to_string());
            Ok(Installing)
        })
    }
}

impl Drop for Installing {
    fn drop(&mut self) {
        INSTALLING.with(|s| {
            s.borrow_mut().pop();
        });
    }
}

/// `mosio add @ns/name` for a skill.
pub fn add(ns: &Ns, name: &str, v: &Value, a: &crate::registry::AddArgs) -> Result<Value> {
    let full = format!("{}/{name}", ns.name);
    ensure!(
        v["source"]["url"].as_str().is_some_and(|u| !u.is_empty()),
        "E_REGISTRY_SOURCE: {full} names no source; an item must say where it comes from before it is installed"
    );
    let _installing = Installing::enter(&full)?;
    let base = if a.global { home()? } else { a.to.to_path_buf() };
    let (chosen, detected) = agents(&base, a.global, a.agent)?;
    let files = fetch_all(ns, v, &full)?;
    ensure!(files.iter().any(|f| f.path == "SKILL.md"), "E_REGISTRY_ITEM: {full} has no SKILL.md");

    // scripts: what the item lists, and what we find ourselves (the item is not trusted to list them)
    let mut scripts: BTreeSet<String> =
        v["scripts"].as_array().into_iter().flatten().filter_map(|s| s["path"].as_str().map(String::from)).collect();
    for f in &files {
        if script_language(&f.path, &f.head[..f.head.len().min(128)])
            .is_some_and(|l| !l.ends_with("requirements") && !l.ends_with("manifest"))
        {
            scripts.insert(f.path.clone());
        }
    }
    let scripts: Vec<String> = scripts.into_iter().collect();
    let line = credit_line(v);
    let mut warning = None;
    if !scripts.is_empty() {
        warning = Some(regns::plain(&format!(
            "{full} contains {} script(s) that your agent can run: {}. Mosio never runs them and installs them without an executable bit; read them before you let an agent use them.",
            scripts.len(),
            scripts.join(", ")
        )));
    }
    let skill_rel = |agent: &str| format!("{}/{name}", agent_dir(agent).unwrap_or(".claude/skills"));
    let targets: Vec<String> = chosen.iter().map(|g| skill_rel(g)).collect();
    let commands = dependency_commands(&files, &targets[0]);
    let mut out = json!({
        "ok": true, "id": full, "type": "mosio:skill", "version": v["version"], "sha256": v["sha256"],
        "license": v["license"], "source": v["source"], "author": v["author"], "publisher": v["publisher"], "credits": v["credits"],
        "license_line": line, "scripts": scripts, "warning": warning,
        "agents": chosen, "agents_detected": detected, "install_dirs": targets,
        "files": files.len(), "large_files": files.iter().filter(|f| f.large).count(),
        "dependency_commands": commands, "global": a.global,
    });
    // an addon (or any skill) that lists registryDependencies gets them installed next to it first
    let deps: Vec<String> =
        v["registryDependencies"].as_array().into_iter().flatten().filter_map(|d| d.as_str().map(String::from)).collect();
    ensure!(
        deps.len() <= regns::MAX_DEPS,
        "E_REGISTRY_DEPENDENCY: {full} lists more than {} dependencies; nothing was written",
        regns::MAX_DEPS
    );
    out["dependencies"] = json!(deps);
    out["lineage"] = json!(v["basedOn"].as_array().into_iter().flatten().map(regns::lineage_line).collect::<Vec<_>>());
    if a.dry_run {
        out["dry_run"] = json!(true);
        out["written"] = json!(false);
        return Ok(out);
    }
    if let Some(w) = &warning {
        eprintln!("{line}\nwarning: {w}");
        if !a.yes && !confirm(&format!("Install {full} with its scripts?")) {
            bail!(
                "E_REGISTRY_CONFIRM: {full} has scripts; read them with `mosio registry show {full}` and install with --yes (or answer yes at a terminal); nothing was written"
            );
        }
    } else {
        eprintln!("{line}");
    }

    let mut installed_deps = Vec::new();
    for d in &deps {
        if read_lock(&base).iter().any(|e| e["id"] == d.as_str()) {
            continue;
        }
        // `--yes` covers this skill only: a dependency with scripts shows its own warning and asks (or needs --yes-all)
        let sub = crate::registry::AddArgs { id: d, yes: a.yes_all, ..*a };
        regns::add(d, &sub, Path::new("")).with_context(|| {
            format!("E_REGISTRY_DEPENDENCY: installing {d}, which {full} depends on, failed; nothing of {full} was written")
        })?;
        installed_deps.push(d.clone());
    }
    out["dependencies_installed"] = json!(installed_deps);
    let mut locked = read_lock(&base);
    let old = locked.iter().position(|e| e["id"] == full.as_str()).map(|i| locked.remove(i));
    for t in &targets {
        let dir = base.join(t);
        let ours = old.as_ref().is_some_and(|o| o["agents"].as_array().into_iter().flatten().any(|g| g["dir"] == t.as_str()));
        ensure!(
            !dir.exists() || ours,
            "E_REGISTRY_TARGET_EXISTS: {} already exists and was not installed by mosio; nothing was written",
            dir.display()
        );
    }
    std::fs::create_dir_all(&base)?;
    let new_paths: BTreeSet<&str> = files.iter().map(|f| f.path.as_str()).collect();
    let mut removed_old = Vec::new();
    if let Some(o) = &old {
        for g in o["agents"].as_array().into_iter().flatten() {
            // the old lock is not trusted: its folder must be `<agent folder>/<name>` and is walked without following links
            let Some(rel) = lock_dir(g, name) else {
                bail!("E_REGISTRY_LOCK: the lock names an unexpected folder {:?}; nothing was written", g["dir"])
            };
            let Some(root) = open_skill(&base, rel)? else { continue };
            for f in o["files"].as_array().into_iter().flatten() {
                let p = f["path"].as_str().unwrap_or("");
                if !new_paths.contains(p) && regns::safe_path(p) && root.remove_file(Path::new(p)).is_ok() {
                    removed_old.push(format!("{rel}/{p}"));
                }
            }
        }
    }
    let large: Vec<&Fetched> = files.iter().filter(|f| f.large).collect();
    for t in &targets {
        let dir = base.join(t);
        for f in &files {
            // an ordinary file with the default mode: never executable
            match &f.cache {
                Some(blob) => {
                    let mut src = std::fs::File::open(blob).with_context(|| format!("E_REGISTRY_FETCH: reading {}", blob.display()))?;
                    let rel = Path::new(t).join(&f.path);
                    crate::safefs::Root::open(&base)?.write_atomic_from(&rel, &mut src, true)?;
                    verify_written(&base, &rel, &f.sha)?;
                }
                None => revision::atomic_write(&base, &dir.join(&f.path), &f.bytes)?,
            }
        }
        if !a.global && !large.is_empty() {
            let mut ig = String::from("# large assets restored from the Mosio cache by `mosio install`; not committed\n");
            for f in &large {
                ig.push_str(&format!("/{}\n", f.path));
            }
            revision::atomic_write(&base, &dir.join(".gitignore"), ig.as_bytes())?;
        }
    }
    let entry = json!({
        "id": full, "version": v["version"], "sha256": v["sha256"], "publisher": v["publisher"], "license": v["license"], "source": v["source"],
        "author": v["author"], "scripts": scripts,
        "agents": chosen.iter().map(|g| json!({ "agent": g, "dir": skill_rel(g) })).collect::<Vec<_>>(),
        "files": files.iter().map(|f| json!({ "path": f.path, "sha256": f.sha, "size": f.size, "large": f.large, "url": f.url })).collect::<Vec<_>>(),
    });
    locked.push(entry);
    write_lock(&base, &locked)?;
    out["written"] = json!(true);
    out["updated"] = json!(old.is_some());
    out["removed_old_files"] = json!(removed_old);
    out["lock"] = json!(lock_path(&base));
    out["next"] = json!(if commands.is_empty() {
        "the skill is installed; your agent picks it up on its next start".to_string()
    } else {
        format!("run these yourself if you use the scripts: {}", commands.join("; "))
    });
    Ok(out)
}

/// Read a file just copied from the cache and compare it with the hash the item (and the lock) promise: the cache is a
/// shared folder, and a copy is only as good as what ended up in the project. A mismatch deletes the copy.
fn verify_written(base: &Path, rel: &Path, want: &str) -> Result<()> {
    let (got, _, _) = regns::hash_file(&base.join(rel))?;
    if got != want {
        let _ = crate::safefs::Root::open(base)?.remove_file(rel);
        bail!("E_REGISTRY_HASH: {} does not match its sha256 after it was copied from the cache; it was removed", rel.display());
    }
    Ok(())
}

fn is_skill_id(id: &str) -> bool {
    id.strip_prefix('@').and_then(|r| r.split_once('/')).is_some()
}

/// `mosio remove @ns/name`: delete the files the lock recorded (not the ones you changed) and the lock entry.
pub fn remove(id: &str, to: &Path, global: bool) -> Result<Value> {
    ensure!(is_skill_id(id), "E_REGISTRY_ID: write the skill as @namespace/name");
    let base = if global { home()? } else { to.to_path_buf() };
    let mut locked = read_lock(&base);
    let at = locked.iter().position(|e| e["id"] == id).with_context(|| {
        format!(
            "E_REGISTRY_NOT_INSTALLED: {id} is not recorded in {}{}",
            lock_path(&base).display(),
            if global { "" } else { " (--global for a global install)" }
        )
    })?;
    let e = locked.remove(at);
    let name = id.rsplit('/').next().unwrap_or("?");
    let (mut removed, mut kept) = (Vec::new(), Vec::new());
    for g in e["agents"].as_array().into_iter().flatten() {
        let Some(rel) = lock_dir(g, name) else {
            bail!("E_REGISTRY_LOCK: the lock names an unexpected folder {:?}; nothing was removed", g["dir"])
        };
        // every file is reached from the project root without following a link; a link anywhere on the way is refused
        let Some(root) = open_skill(&base, rel)? else { continue };
        for f in e["files"].as_array().into_iter().flatten() {
            let p = f["path"].as_str().unwrap_or("");
            ensure!(regns::safe_path(p), "E_REGISTRY_LOCK: the lock names an unsafe path {p:?}");
            match root.read(Path::new(p), MAX_FILE_READ) {
                Ok(Some(b)) if sha_hex(&b) == f["sha256"].as_str().unwrap_or("") => {
                    root.remove_file(Path::new(p))?;
                    removed.push(format!("{rel}/{p}"));
                }
                Ok(Some(_)) => kept.push(format!("{rel}/{p}")),
                Ok(None) => {}
                // a link or a non-regular file where a file was installed: it is not ours any more
                Err(_) => kept.push(format!("{rel}/{p}")),
            }
        }
        let _ = root.remove_file(Path::new(".gitignore"));
        // empty folders, deepest first, up to the skill folder
        let mut dirs: Vec<PathBuf> = e["files"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|f| f["path"].as_str())
            .flat_map(|p| {
                let mut v = Vec::new();
                let mut cur = Path::new(p).parent();
                while let Some(d) = cur.filter(|d| !d.as_os_str().is_empty()) {
                    v.push(d.to_path_buf());
                    cur = d.parent();
                }
                v
            })
            .collect();
        dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
        dirs.dedup();
        for d in dirs {
            let _ = root.remove_dir(&d);
        }
        let _ = crate::safefs::Root::open(&base)?.remove_dir(Path::new(rel));
    }
    write_lock(&base, &locked)?;
    Ok(json!({ "ok": true, "id": id, "removed": removed, "kept_because_changed": kept, "lock": lock_path(&base) }))
}

/// `mosio install`: for every skill the lock records, restore missing files and verify every hash. A file you changed
/// is reported and left alone; a missing file is rebuilt from the cache or downloaded, and must match its sha256.
pub fn restore(to: &Path, global: bool) -> Result<Value> {
    let base = if global { home()? } else { to.to_path_buf() };
    let locked = read_lock(&base);
    ensure!(!locked.is_empty(), "E_REGISTRY_LOCK: {} records no skills", lock_path(&base).display());
    let (mut restored, mut verified, mut modified) = (Vec::new(), 0usize, Vec::new());
    let blobs = std::env::var_os("MOSIO_HOME")
        .map(PathBuf::from)
        .or_else(|| crate::platform::user_home().map(|h| h.join(".mosio")))
        .unwrap_or_default()
        .join("registry/blobs");
    for e in &locked {
        let id = e["id"].as_str().unwrap_or("");
        let name = id.rsplit('/').next().unwrap_or("?");
        // resolved lazily: a restore that finds everything in place or in the cache needs no network
        let mut source: Option<(Ns, Value)> = None;
        for g in e["agents"].as_array().into_iter().flatten() {
            let Some(rel) = lock_dir(g, name) else { bail!("E_REGISTRY_LOCK: the lock names an unsafe folder {:?}", g["dir"]) };
            let root = crate::safefs::Root::open(&base)?;
            for f in e["files"].as_array().into_iter().flatten() {
                let (p, want) = (f["path"].as_str().unwrap_or(""), f["sha256"].as_str().unwrap_or(""));
                ensure!(regns::safe_path(p) && want.len() == 64, "E_REGISTRY_LOCK: a bad entry for {p:?} in {id}");
                let file = Path::new(rel).join(p);
                // hashed in blocks, links refused: a file that is not a plain file here counts as changed
                let present = match open_skill(&base, rel) {
                    Ok(Some(skill)) => {
                        skill.read(Path::new(p), MAX_FILE_READ).map(|o| o.map(|b| sha_hex(&b))).unwrap_or(Some(String::new()))
                    }
                    Ok(None) => None,
                    Err(_) => Some(String::new()),
                };
                match present {
                    Some(h) if h == want => verified += 1,
                    Some(_) => modified.push(format!("{rel}/{p}")),
                    None => {
                        let cache = blobs.join(want);
                        let in_cache = cache.is_file() && regns::hash_file(&cache).is_ok_and(|(h, _, _)| h == want);
                        if in_cache {
                            let head = regns::hash_file(&cache)?.2;
                            if let Some(why) = native_or_archive(&head) {
                                bail!("E_REGISTRY_UNSAFE_FILE: {id} file {p} is {why}");
                            }
                            let mut src = std::fs::File::open(&cache)?;
                            root.write_atomic_from(&file, &mut src, true)?;
                            verify_written(&base, &file, want)?;
                        } else {
                            if source.is_none() {
                                let (ns, name) = regns::resolve(id, Some(to))?;
                                let (doc, _) = regns::item_at(&ns, &name, e["version"].as_str().unwrap_or(""))?;
                                ensure!(
                                    doc["sha256"] == e["sha256"],
                                    "E_REGISTRY_HASH: {id} {} changed in the registry since it was installed; nothing was restored",
                                    e["version"]
                                );
                                source = Some((ns, doc));
                            }
                            let (ns, doc) = source.as_ref().context("E_REGISTRY_FETCH: no source")?;
                            let item = doc["files"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .find(|x| x["path"] == p)
                                .with_context(|| format!("E_REGISTRY_LOCK: {id} has no file {p} any more"))?;
                            if item["url"].is_string() {
                                let (blob, head) = regns::file_cached(ns, item)?;
                                ensure!(
                                    item["sha256"] == want,
                                    "E_REGISTRY_HASH: {id} file {p} does not match the lock; nothing was written for it"
                                );
                                if let Some(why) = native_or_archive(&head) {
                                    bail!("E_REGISTRY_UNSAFE_FILE: {id} file {p} is {why}");
                                }
                                let mut src = std::fs::File::open(&blob)?;
                                root.write_atomic_from(&file, &mut src, true)?;
                                verify_written(&base, &file, want)?;
                            } else {
                                let bytes = regns::file_bytes(ns, item)?;
                                ensure!(
                                    sha_hex(&bytes) == want,
                                    "E_REGISTRY_HASH: {id} file {p} does not match the lock; nothing was written for it"
                                );
                                if let Some(why) = native_or_archive(&bytes) {
                                    bail!("E_REGISTRY_UNSAFE_FILE: {id} file {p} is {why}");
                                }
                                root.write_atomic(&file, &bytes, true)?;
                            }
                        }
                        restored.push(format!("{rel}/{p}"));
                    }
                }
            }
        }
    }
    Ok(json!({ "ok": modified.is_empty(), "restored": restored, "verified": verified, "modified": modified, "lock": lock_path(&base),
              "next": if modified.is_empty() { "all files match the lock" } else { "files you changed were left alone; `mosio add <id>` replaces them" } }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_in_a_printed_command_is_quoted_for_the_shell() {
        assert_eq!(shell_quote(".claude/skills/stick/requirements.txt"), ".claude/skills/stick/requirements.txt");
        assert_eq!(shell_quote("a b"), "'a b'");
        assert_eq!(shell_quote("$(rm -rf ~)"), "'$(rm -rf ~)'");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
        assert_eq!(shell_quote(""), "''");
        let f = |path: &str| Fetched {
            path: path.into(),
            bytes: vec![],
            cache: None,
            head: vec![],
            size: 0,
            sha: String::new(),
            large: false,
            url: None,
        };
        let cmds = dependency_commands(&[f("sub dir/requirements.txt"), f("pkg;x/package.json")], ".claude/skills/s");
        assert_eq!(cmds, ["pip install -r '.claude/skills/s/sub dir/requirements.txt'", "npm install --prefix '.claude/skills/s/pkg;x'"]);
    }

    #[test]
    fn a_lock_folder_must_be_exactly_what_add_writes() {
        let g = |agent: &str, dir: &str| json!({ "agent": agent, "dir": dir });
        assert_eq!(lock_dir(&g("claude", ".claude/skills/stick"), "stick"), Some(".claude/skills/stick"));
        for bad in [
            g("claude", "../../etc"),
            g("claude", ".claude/skills/other"),
            g("codex", ".claude/skills/stick"),
            g("claude", "/etc"),
            g("claude", ".claude/skills/stick/.."),
            g("nobody", ".claude/skills/stick"),
        ] {
            assert_eq!(lock_dir(&bad, "stick"), None, "{bad}");
        }
    }
}
