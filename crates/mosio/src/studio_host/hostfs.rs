//! Project-directory file helpers of the host: focus document, agent heartbeats, template copy.

use super::host::{io_err, random_hex};
use super::hosterr::HostError;
use super::ojson::J;
use std::path::Path;

/// `.mosio/` must be a real directory of the project (never a link out of it); the file is replaced by rename
pub(super) fn write_focus(dir: &str, doc: &J) -> Result<(), HostError> {
    use std::io::Write;
    let state = Path::new(dir).join(".mosio");
    std::fs::create_dir_all(&state).map_err(io_err)?;
    if !std::fs::symlink_metadata(&state).map_err(io_err)?.is_dir() {
        return Err(HostError::new("E_FOCUS_WRITE", "the project's .mosio is not a directory", 409));
    }
    let tmp = state.join(format!(".focus.json.{}.tmp", random_hex(6)));
    let write = || -> std::io::Result<()> {
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        o.open(&tmp)?.write_all(format!("{}\n", doc.pretty()).as_bytes())?;
        std::fs::rename(&tmp, state.join("focus.json"))
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        io_err(e)
    })
}

/// the heartbeat documents of `<project>/.mosio/agents/<pid>.json`: no link is followed, a bad entry hides no other
pub(super) fn read_agent_docs(project: &Path) -> Vec<J> {
    use std::io::Read;
    let mut docs = Vec::new();
    let dir = project.join(".mosio/agents");
    for d in [project.join(".mosio"), dir.clone()] {
        if !std::fs::symlink_metadata(&d).is_ok_and(|m| m.is_dir()) {
            return docs;
        }
    }
    let Ok(rd) = std::fs::read_dir(&dir) else { return docs };
    let names = rd
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.strip_suffix(".json").is_some_and(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())))
        .take(64);
    for name in names {
        let mut o = std::fs::OpenOptions::new();
        o.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        let Ok(f) = o.open(dir.join(&name)) else { continue };
        let Ok(md) = f.metadata() else { continue };
        if !md.is_file() || md.len() > 16 * 1024 {
            continue;
        }
        let mut text = String::new();
        if f.take(16 * 1024).read_to_string(&mut text).is_ok()
            && let Ok(j) = J::parse(&text)
        {
            docs.push(j);
        }
    }
    docs
}

/// `cp(src, dest, { recursive, filter })` without `.mosio` and `out` anywhere below the template
pub(super) fn copy_template(src: &Path, dest: &Path) -> std::io::Result<()> {
    fn walk(from: &Path, to: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            let name = e.file_name();
            if name == ".mosio" || name == "out" {
                continue;
            }
            let (f, t) = (e.path(), to.join(&name));
            let ty = e.file_type()?;
            if ty.is_dir() {
                walk(&f, &t)?;
            } else if ty.is_symlink() {
                #[cfg(unix)]
                {
                    let target = std::fs::read_link(&f)?;
                    let abs = if target.is_absolute() { target } else { from.join(target) };
                    std::os::unix::fs::symlink(abs, &t)?;
                }
            } else {
                std::fs::copy(&f, &t)?;
            }
        }
        Ok(())
    }
    walk(src, dest)
}
