//! A render that is stopped leaves nothing behind: no process, no file.
//!
//! A render is several processes (one per scene, one per worker, FFmpeg), and any of them can be ended alone, also in a
//! way it cannot answer (`kill -9`, no memory left). So nothing here is done by the process that ends:
//! - What a process starts ends with it. On Linux the system sees to it (`PR_SET_PDEATHSIG`). macOS has no such thing:
//!   an mnext that another one started looks whether that one is still there, and an encoder or a decoder ends with its
//!   pipe. Windows: `src/job.rs`.
//! - All files are made in one folder beside the output, which gets the video when it is whole. A small process that does
//!   nothing else waits until every process of the render is gone and takes the folder away. It is in a session of its
//!   own, so that what stops the render, Ctrl-C or a signal to its process group, does not stop it. (Not on Windows.)
use std::io::{Error, Result};
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

/// Tells an mnext the process that started it. One without it was started by the user.
const PARENT: &str = "MNEXT_PARENT";

/// A program that ends when this process does.
pub(crate) fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut c = Command::new(program);
    c.env(PARENT, std::process::id().to_string());
    #[cfg(target_os = "linux")]
    with_me(&mut c, libc::SIGKILL);
    c
}
/// The renderer that takes over (`--fallback`): it is asked to end, and can put away what it made.
pub(crate) fn fallback(program: &str) -> Command {
    #[cfg_attr(not(target_os = "linux"), expect(unused_mut, reason = "only Linux ties it to this process"))]
    let mut c = Command::new(program);
    #[cfg(target_os = "linux")]
    with_me(&mut c, libc::SIGTERM);
    c
}
#[cfg(target_os = "linux")]
fn with_me(c: &mut Command, signal: i32) {
    use std::os::unix::process::CommandExt;
    let parent = std::process::id();
    // SAFETY: between fork and exec only `tie`, which makes two system calls and allocates nothing
    unsafe { c.pre_exec(move || if tie(parent, signal) { Ok(()) } else { Err(Error::from_raw_os_error(libc::ESRCH)) }) };
}
/// Ends this process with `signal` when the thread of `parent` that started it ends. False when that has happened already.
#[cfg(target_os = "linux")]
pub(crate) fn tie(parent: u32, signal: i32) -> bool {
    // SAFETY: two system calls that touch no memory of this process
    unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, signal as libc::c_ulong) == 0 && libc::getppid() as u32 == parent }
}

/// To be called before this process is copied: V8 marks its memory MADV_DONTFORK, so a copy would not have the heap. That
/// is turned off for every mapping there is now. (MADV_DONTFORK is Linux's alone.)
#[cfg(target_os = "linux")]
pub(crate) fn copyable() {
    for l in std::fs::read_to_string("/proc/self/maps").unwrap().lines() {
        let (x, y) = l.split(' ').next().unwrap().split_once('-').unwrap();
        let (x, y) = (usize::from_str_radix(x, 16).unwrap(), usize::from_str_radix(y, 16).unwrap());
        // SAFETY: changes what a fork does with a mapping of this process, not the mapping
        unsafe { libc::madvise(x as *mut libc::c_void, y - x, libc::MADV_DOFORK) };
    }
}

/// Whether the user started this process, not another mnext.
pub(crate) fn first() -> bool { std::env::var_os(PARENT).is_none() }

/// Called once, when an mnext begins: ends it soon after the one that started it.
#[cfg(all(unix, not(target_os = "linux")))]
pub(crate) fn follow_parent() {
    let Some(parent) = std::env::var(PARENT).ok().and_then(|p| p.parse::<u32>().ok()) else { return };
    std::thread::spawn(move || {
        while std::os::unix::process::parent_id() == parent { std::thread::sleep(std::time::Duration::from_millis(200)); }
        // SAFETY: ends the process and runs nothing of it
        unsafe { libc::_exit(1) }
    });
}

/// The folder a render makes its files in.
struct Work { dir: String, video: String, out: String, /* who takes it away, and what tells it that a process is there */ #[cfg(unix)] cleaner: Option<(libc::pid_t, std::os::fd::OwnedFd)> }
static WORK: Mutex<Option<Work>> = Mutex::new(None);

/// Makes the folder for the video that is to be `out`: its path, and that of the video in it. To be called while this
/// process has one thread, and before it starts any that make files.
pub(crate) fn begin(out: &str) -> Result<(String, String)> {
    let dir = format!("{out}.{}.parts", std::process::id());
    // (FFmpeg goes by the ending)
    let video = Path::new(&dir).join("video").with_extension(Path::new(out).extension().unwrap_or_default()).to_string_lossy().into_owned();
    // one that an earlier process of this number could not take away
    let _ = std::fs::remove_dir_all(&dir);
    #[cfg(unix)]
    let cleaner = cleaner(&dir);
    let made = std::fs::create_dir_all(&dir);
    *WORK.lock().unwrap() = Some(Work { dir: dir.clone(), video: video.clone(), out: out.into(), #[cfg(unix)] cleaner });
    named(out, made).map(|()| (dir, video))
}

/// Starts the process that takes `dir` away. Every process of the render has the writing end of a pipe, which nobody
/// writes to: this one's children get it too, and the system closes it however a process ends. The pipe ends with the last.
#[cfg(unix)]
fn cleaner(dir: &str) -> Option<(libc::pid_t, std::os::fd::OwnedFd)> {
    use std::os::fd::FromRawFd;
    let mut ends = [0; 2];
    // SAFETY: room for two descriptors; both are owned here from now on
    let (gone, here) = unsafe {
        if libc::pipe(ends.as_mut_ptr()) != 0 { return None; }
        (std::fs::File::from_raw_fd(ends[0]), std::os::fd::OwnedFd::from_raw_fd(ends[1]))
    };
    // SAFETY: this process has one thread, so its copy may do what any process may
    match unsafe { libc::fork() } {
        0 => {
            drop(here);
            // SAFETY: plain system calls. Who reads what mnext prints must not wait for this process
            unsafe {
                libc::setsid();
                let null = libc::open(c"/dev/null".as_ptr(), libc::O_RDWR);
                for fd in 0..3 { libc::dup2(null, fd); }
            }
            // (an interrupted read is repeated)
            let _ = std::io::Read::read_to_end(&mut &gone, &mut vec![]);
            let _ = std::fs::remove_dir_all(dir);
            // SAFETY: ends the copy and runs nothing more of this process
            unsafe { libc::_exit(0) }
        }
        -1 => None,
        pid => Some((pid, here)),
    }
}

/// The video is whole: it goes where the user wants it, and the folder goes away. Nothing to do in a process that another
/// mnext started.
pub(crate) fn publish() -> Result<()> {
    let moved = WORK.lock().unwrap().as_ref().map_or(Ok(()), |w| named(&w.out, patiently(|| std::fs::rename(&w.video, &w.out))));
    end();
    moved
}

/// Ends a render whose video cannot be where it was asked for.
pub(crate) fn no_output(e: &Error) -> ! {
    eprintln!("mnext: not rendered: the output cannot be written: {e}");
    println!("{}", serde_json::json!({ "rendered": false, "unsupported": [format!("output: {e}")] }));
    end();
    std::process::exit(4)
}
fn named(file: &str, r: Result<()>) -> Result<()> { r.map_err(|e| Error::new(e.kind(), format!("{file}: {e}"))) }

/// Takes the folder away, once every process this one started is gone: so not where one of them waits for this process.
pub(crate) fn end() {
    let Some(w) = WORK.lock().unwrap().take() else { return };
    #[cfg(unix)]
    if let Some((pid, here)) = w.cleaner {
        drop(here);
        // SAFETY: a child of this process that nothing else waits for
        while unsafe { libc::waitpid(pid, std::ptr::null_mut(), 0) } < 0 && Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {}
    }
    let _ = patiently(|| if Path::new(&w.dir).exists() { std::fs::remove_dir_all(&w.dir) } else { Ok(()) });
}

/// The same for a process that ends now and may still have encoders and decoders, which end with it: the cleaner comes after.
pub(crate) fn leave() { if cfg!(windows) { end(); } }

/// Windows does not move or take away a file that another process, a virus scanner too, still has open.
fn patiently(mut what: impl FnMut() -> Result<()>) -> Result<()> {
    let mut left = if cfg!(windows) { 20 } else { 0 };
    loop {
        match what() {
            Err(_) if left > 0 => { left -= 1; std::thread::sleep(std::time::Duration::from_millis(50)); }
            done => return done,
        }
    }
}
