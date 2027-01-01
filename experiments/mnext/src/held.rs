//! A page that is opened once (Linux). `mnext project` has every scene checked before it renders any. The process that
//! opens a page for that keeps it as it is at frame 0, goes through the other frames of the check in a copy of itself,
//! says what was found, and waits: told to go on it renders its scene, and when nobody is there any more it ends.
//! Only a process with one thread can be copied. Where the page left it with more (a graphics card, or WebGL that one
//! worker draws on all cores) it goes through those frames itself and ends, and the page is opened again to be rendered.
use crate::gl::card;
use crate::stop;
use serde_json::{Value, json};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Result, Seek, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::process::{Child, ChildStdout, Command, Output, Stdio};

/// Asks a scene's process to keep its page: "any", or "webgl" for only one that draws with WebGL.
const HOLD: &str = "MNEXT_HOLD";

/// A scene's process as `mnext project` sees it. It ends when this is dropped.
pub(crate) struct Held { child: Child, said: BufReader<ChildStdout>, /* it has checked its page and keeps it */ pub waits: bool }
impl Held {
    /// Starts the render `c`, which checks its page first and then waits. Of `several` scenes only a page with WebGL is
    /// worth it: another is opened again sooner than a process that waits has given its memory back, and where the last
    /// scene is refused that is time lost.
    pub(crate) fn start(mut c: Command, several: bool) -> Result<Held> {
        let mut child = c.env(HOLD, if several { "webgl" } else { "any" }).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn()?;
        let said = BufReader::new(child.stdout.take().unwrap());
        Ok(Held { child, said, waits: false })
    }
    /// What the check found, once it is through; `None` when it did not finish.
    pub(crate) fn found(&mut self) -> Option<Value> {
        let mut line = String::new();
        self.said.read_line(&mut line).ok()?;
        let found: Value = serde_json::from_str(&line).ok()?;
        self.waits = found["kept"] == true;
        Some(found)
    }
    /// Has the scene rendered, with what was found out about the graphics card, and waits for the end. An error when the
    /// process is no longer there.
    pub(crate) fn go(mut self, card: Option<&str>) -> Result<Output> {
        writeln!(self.child.stdin.take().unwrap(), "{}", card.unwrap_or("-"))?;
        let mut stdout = vec![];
        self.said.read_to_end(&mut stdout)?;
        Ok(Output { status: self.child.wait()?, stdout, stderr: vec![] })
    }
}
impl Drop for Held {
    fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); }
}
/// Ends them all at once: giving the memory of a page back takes a while.
pub(crate) fn end(held: impl Iterator<Item = Held>) {
    let mut held: Vec<Held> = held.collect();
    for h in &mut held { let _ = h.child.kill(); }
}

/// The same process from the inside: where it is told to go on, and what it has to say until then, which is for the
/// render alone (the one who checks says nothing but what it found).
pub(crate) struct Waits { /* only for a page with WebGL */ pub webgl: bool, order: File, stderr: File, kept: File }

/// Whether this process is to keep its page. To be asked first of all: a program that is started later must not read from
/// where the order comes.
pub(crate) fn asked() -> Option<Waits> {
    let webgl = std::env::var_os(HOLD)? == "webgl";
    // SAFETY: no other thread is there yet; descriptors that are owned here from now on, or -1, which stops this process
    unsafe {
        std::env::remove_var(HOLD);
        let own = |fd: i32| { assert!(fd >= 0, "{}", std::io::Error::last_os_error()); File::from_raw_fd(fd) };
        let w = Waits { webgl, order: own(libc::fcntl(0, libc::F_DUPFD_CLOEXEC, 3)), stderr: own(libc::fcntl(2, libc::F_DUPFD_CLOEXEC, 3)), kept: own(libc::memfd_create(c"mnext-stderr".as_ptr(), libc::MFD_CLOEXEC)) };
        libc::dup2(own(libc::open(c"/dev/null".as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC)).as_raw_fd(), 0);
        libc::dup2(w.kept.as_raw_fd(), 2);
        Some(w)
    }
}
impl Waits {
    /// Says what the check found and returns when the scene is to be rendered.
    pub(crate) fn wait(mut self, found: &Value, copy: Copy) {
        println!("{found}");
        drop(copy);
        let mut card = String::new();
        if BufReader::new(&self.order).read_line(&mut card).unwrap_or(0) == 0 { std::process::exit(0); }
        // from here on this is the process that renders, which knows what is drawn on and finds out nothing itself
        card::told(Some(card.trim()).filter(|c| *c != "-"));
        // SAFETY: both are open
        unsafe { libc::dup2(self.stderr.as_raw_fd(), 2) };
        let _ = self.kept.rewind().and_then(|()| std::io::copy(&mut self.kept, &mut std::io::stderr()));
    }
}

/// A copy of this process that has said what it had to and ends. Dropping this waits until it has.
pub(crate) struct Copy(libc::pid_t);
impl Drop for Copy {
    fn drop(&mut self) {
        // SAFETY: a child of this process that nothing else waits for
        while unsafe { libc::waitpid(self.0, std::ptr::null_mut(), 0) } < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {}
    }
}

/// What `look` returns in a copy of this process, which ends with it; `None` when the copy did not get that far.
/// This process has to have one thread.
pub(crate) fn in_copy(look: impl FnOnce() -> Value) -> Option<(Value, Copy)> {
    let mut ends = [0; 2];
    // SAFETY: room for two descriptors; both are owned here from now on
    let (from, to) = unsafe {
        if libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) != 0 { return None; }
        (File::from_raw_fd(ends[0]), File::from_raw_fd(ends[1]))
    };
    let this = std::process::id();
    stop::copyable();
    // SAFETY: this process has one thread, so its copy may do what any process may
    match unsafe { libc::fork() } {
        0 => {
            if stop::tie(this, libc::SIGKILL) {
                // SAFETY: what is said in the copy would be said again by the render
                unsafe { let null = libc::open(c"/dev/null".as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC); libc::dup2(null, 2); }
                card::forget();
                let _ = (&to).write_all(format!("{}\n", look()).as_bytes());
            }
            // SAFETY: ends the copy and runs nothing more of this process
            unsafe { libc::_exit(0) }
        }
        -1 => None,
        pid => {
            drop(to);
            let copy = Copy(pid);
            // (a line, not all there is: the end comes only when the copy has given its memory back)
            let mut said = String::new();
            BufReader::new(from).read_line(&mut said).ok()?;
            Some((serde_json::from_str(&said).ok()?, copy))
        }
    }
}

/// What a process says that keeps its page: `own` is what this process found out about the graphics card, if it was the one to look.
pub(crate) fn kept(mut found: Value, own: Value) -> Value {
    if !own.is_null() && found["unsupported"].as_array().is_some_and(|u| u.is_empty()) { found["webgl_probe"] = own; }
    found["kept"] = json!(true);
    found
}
