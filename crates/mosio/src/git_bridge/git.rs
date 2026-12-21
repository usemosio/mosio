//! The git plumbing (`git` and a long-lived `cat-file`), the generated `.gitattributes` block and LFS pointers.

use super::*;

// ---------------------------------------------------------------------------------------------------- git

pub(super) struct Git {
    pub(super) bin: OsString,
}

impl Git {
    pub(super) fn detect() -> Result<Git> {
        Git::with(std::env::var_os("MOSIO_GIT").unwrap_or_else(|| "git".into()))
    }

    pub(super) fn with(bin: OsString) -> Result<Git> {
        let shown = bin.to_string_lossy().into_owned();
        match Command::new(&bin).arg("--version").stdin(Stdio::null()).output() {
            Ok(o) if o.status.success() => Ok(Git { bin }),
            Ok(_) => bail!("E_GIT_MISSING: `{shown} --version` failed; the git bridge needs a working git on PATH (or MOSIO_GIT)"),
            Err(e) => bail!("E_GIT_MISSING: cannot run `{shown}` ({e}); install git, or point MOSIO_GIT at it"),
        }
    }

    pub(super) fn cmd(&self, repo: Option<&Path>) -> Command {
        let mut c = Command::new(&self.bin);
        for v in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_OBJECT_DIRECTORY",
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            "GIT_NAMESPACE",
            "GIT_COMMON_DIR",
            "GIT_PREFIX",
        ] {
            c.env_remove(v);
        }
        // the bridge's result must not depend on the user's git configuration (filters, hooks, identities)
        c.env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_TERMINAL_PROMPT", "0").env("LC_ALL", "C");
        if let Some(r) = repo {
            c.arg("-C").arg(r);
        }
        c.args(["-c", "core.autocrlf=false", "-c", "core.hooksPath=/dev/null", "-c", "core.quotepath=off", "-c", "gc.auto=0"]);
        c
    }

    pub(super) fn fail(args: &[&str], stderr: &[u8]) -> anyhow::Error {
        let msg = String::from_utf8_lossy(stderr);
        let msg: String = msg.trim().chars().take(600).collect();
        anyhow::anyhow!("E_GIT_FAILED: git {} failed: {msg}", args.first().copied().unwrap_or(""))
    }

    pub(super) fn out(&self, repo: Option<&Path>, args: &[&str]) -> Result<Vec<u8>> {
        let o = self.cmd(repo).args(args).stdin(Stdio::null()).output().with_context(|| "E_GIT_MISSING: cannot run git")?;
        ensure!(o.status.success(), Git::fail(args, &o.stderr));
        Ok(o.stdout)
    }

    pub(super) fn text(&self, repo: Option<&Path>, args: &[&str]) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.out(repo, args)?).trim().to_string())
    }

    /// `git cat-file --batch-check` over `inputs`: `(oid, type)` for each, `None` for a name that does not resolve.
    pub(super) fn batch_check(&self, repo: &Path, inputs: &[String]) -> Result<Vec<Option<(String, String)>>> {
        if inputs.is_empty() {
            return Ok(Vec::new());
        }
        let mut child = self
            .cmd(Some(repo))
            .args(["cat-file", "--batch-check=%(objectname) %(objecttype)"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("E_GIT_MISSING: cannot run git")?;
        let mut stdin = child.stdin.take().context("git stdin")?;
        let lines: Vec<String> = inputs.to_vec();
        let writer = std::thread::spawn(move || {
            let mut w = BufWriter::new(&mut stdin);
            for l in &lines {
                if writeln!(w, "{l}").is_err() {
                    break;
                }
            }
            let _ = w.flush();
        });
        let mut out = Vec::new();
        for line in BufReader::new(child.stdout.take().context("git stdout")?).lines() {
            let line = line?;
            let mut it = line.split(' ');
            let (a, b) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
            out.push(if b == "missing" || b.is_empty() { None } else { Some((a.to_string(), b.to_string())) });
        }
        let _ = writer.join();
        let o = child.wait_with_output()?;
        ensure!(o.status.success() || out.len() == inputs.len(), Git::fail(&["cat-file"], &o.stderr));
        ensure!(out.len() == inputs.len(), "E_GIT_FAILED: git cat-file answered {} of {} names", out.len(), inputs.len());
        Ok(out)
    }
}

/// A long-running `git cat-file --batch`.
pub(super) struct CatFile {
    pub(super) child: Child,
    pub(super) stdin: ChildStdin,
    pub(super) out: BufReader<ChildStdout>,
}

impl CatFile {
    pub(super) fn new(git: &Git, repo: &Path) -> Result<CatFile> {
        let mut child = git
            .cmd(Some(repo))
            .args(["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("E_GIT_MISSING: cannot run git")?;
        let stdin = child.stdin.take().context("git stdin")?;
        let out = BufReader::new(child.stdout.take().context("git stdout")?);
        Ok(CatFile { child, stdin, out })
    }

    pub(super) fn get(&mut self, oid: &str) -> Result<(String, Vec<u8>)> {
        writeln!(self.stdin, "{oid}")?;
        self.stdin.flush()?;
        let mut line = String::new();
        self.out.read_line(&mut line)?;
        let parts: Vec<&str> = line.trim_end().split(' ').collect();
        ensure!(parts.len() == 3, "E_GIT_FAILED: git cat-file cannot read object {oid}");
        let size: u64 = parts[2].parse().context("E_GIT_FAILED: git cat-file size")?;
        ensure!(size <= MAX_IMPORT_BLOB, "E_GIT_BLOB_TOO_LARGE: object {oid} is {size} bytes; the import reads at most {MAX_IMPORT_BLOB}");
        let mut buf = vec![0u8; size as usize];
        self.out.read_exact(&mut buf)?;
        let mut nl = [0u8; 1];
        self.out.read_exact(&mut nl)?;
        Ok((parts[1].to_string(), buf))
    }
}

impl Drop for CatFile {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// --------------------------------------------------------------------------------------------- generated blocks

/// `user` with the generated `body` appended between markers (separated from the user's text by one empty line).
pub(super) fn with_block(user: &str, body: &str) -> String {
    let sep = if user.is_empty() { "" } else { "\n" };
    format!("{user}{sep}{BLOCK_BEGIN}\n{body}{BLOCK_END}\n")
}

/// `text` without the generated block (and the one newline [`with_block`] put before it); `None` when there is none.
pub(super) fn strip_block(text: &str) -> Option<String> {
    let start = text.find(BLOCK_BEGIN)?;
    if start != 0 && text.as_bytes()[start - 1] != b'\n' {
        return None;
    }
    let end = text[start..].find(BLOCK_END)? + start + BLOCK_END.len();
    let after = text[end..].strip_prefix('\n').unwrap_or(&text[end..]);
    let mut before = &text[..start];
    if !before.is_empty() {
        before = before.strip_suffix('\n').unwrap_or(before);
    }
    Some(format!("{before}{after}"))
}

pub(super) fn lfs_pointer(oid: &str, size: u64) -> String {
    format!("{}\noid sha256:{oid}\nsize {size}\n", placeholder::LFS_HEADER)
}

/// `(oid, size)` of a git-lfs pointer file, `None` when `bytes` is not one.
pub(super) fn parse_pointer(bytes: &[u8]) -> Option<(String, u64)> {
    if bytes.len() > 1024 {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let mut lines = text.lines();
    if lines.next()? != placeholder::LFS_HEADER {
        return None;
    }
    let (mut oid, mut size) = (None, None);
    for l in lines {
        if let Some(o) = l.strip_prefix("oid sha256:") {
            oid = Some(o.to_string()).filter(|o| o.len() == 64 && o.bytes().all(|b| b.is_ascii_hexdigit()));
        } else if let Some(s) = l.strip_prefix("size ") {
            size = s.parse().ok();
        }
    }
    Some((oid?, size?))
}

pub(super) fn lfs_object_path(git_dir: &Path, oid: &str) -> PathBuf {
    git_dir.join("lfs/objects").join(&oid[..2]).join(&oid[2..4]).join(oid)
}
