//! How many threads SwiftShader draws with (Linux).
//!
//! It starts one for each core, and they look for work for a while before they sleep. With a worker for each core that is 64
//! threads on eight cores, and a third of the processor's time goes into looking. SwiftShader takes another number only from
//! a file `SwiftShader.ini`, which is read where ANGLE's libraries are, when the first context is made. So these are loaded
//! from a folder of links to them that has such a file, and that is taken away again as soon as the context is there.
use std::path::PathBuf;
#[cfg(target_os = "linux")]
pub(crate) use linux::{Folder, folder};

/// Tells the workers this process starts.
pub(crate) const ENV: &str = "MNEXT_GL_THREADS";

/// The threads each of `n` workers gets that share `frames` frames, where that is not as many as there are cores: in a
/// short video some workers are soon done, and the others need the cores.
pub(crate) fn each(n: u32, frames: u32, fps: u32) -> Option<usize> {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let threads = (cores / n.max(1) as usize).max(1);
    (cfg!(target_os = "linux") && n > 1 && threads < cores && crate::share::Runs::many(frames, 0, 2 * fps, n)).then_some(threads)
}
/// To be called before the page's scripts run, which ask for a context: so many threads, with the folder made as `at`.
/// `shared`: only if the page can be left to copies; of another this process may draw all.
pub(crate) fn want(threads: usize, at: PathBuf, shared: bool) {
    #[cfg(target_os = "linux")]
    { *linux::WANT.lock().unwrap() = Some(linux::Want { threads, at, shared }); }
    #[cfg(not(target_os = "linux"))]
    let _ = (threads, at, shared);
}

#[cfg(target_os = "linux")]
mod linux {
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    pub(super) struct Want { pub threads: usize, pub at: PathBuf, pub shared: bool }
    pub(super) static WANT: Mutex<Option<Want>> = Mutex::new(None);

    /// A folder that is there as long as this is.
    pub(crate) struct Folder(pub PathBuf);
    impl Drop for Folder { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
    /// The folder to load ANGLE's libraries from in place of `dir`, where a number of threads is wanted.
    pub(crate) fn folder(dir: &Path) -> Option<Folder> {
        let want = WANT.lock().unwrap().take()?;
        if want.shared && crate::workers::timed() { return None; }
        links(dir, want)
    }
    fn links(dir: &Path, want: Want) -> Option<Folder> {
        // (where somebody has such a file already, that one counts)
        if dir.join("SwiftShader.ini").exists() { return None; }
        std::fs::create_dir(&want.at).ok()?;
        let made = Folder(want.at.canonicalize().unwrap_or(want.at));
        for f in std::fs::read_dir(dir.canonicalize().ok()?).ok()? { let f = f.ok()?; std::os::unix::fs::symlink(f.path(), made.0.join(f.file_name())).ok()?; }
        std::fs::write(made.0.join("SwiftShader.ini"), format!("[Processor]\nThreadCount={}\n", want.threads)).ok()?;
        Some(made)
    }
}
