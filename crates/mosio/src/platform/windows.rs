//! Windows side of `platform`.
//!
//! - **Children die with mosio**: `init` puts mosio itself in a job object with `KILL_ON_JOB_CLOSE`. Every process
//!   mosio starts afterwards (and everything those start) is in that job, so when mosio exits or is killed the last
//!   handle to the job closes and Windows terminates the whole tree. This replaces `PR_SET_PDEATHSIG` and process
//!   groups. `BREAKAWAY_OK` lets a deliberately detached process (opening the user's browser) leave the job.
//! - **Ctrl-C** reaches every process attached to the console. Children are started with `CREATE_NEW_PROCESS_GROUP`,
//!   which turns Ctrl-C off for them, so only mosio sees it and cancels cleanly (as with the Unix process group).
//! - **Chromium's DevTools pipe** (`spawn_with_pipes`): Chromium reads commands from C runtime fd 3 and writes replies
//!   to fd 4 (`_get_osfhandle`). The MSVC runtime of the child builds its fd table from `STARTUPINFO.lpReserved2`, the
//!   same block Node (libuv) writes when it starts Chrome with five stdio slots. The child gets exactly the listed
//!   handles (`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`) and runs in its own nested kill-on-close job, so dropping the
//!   `PipeChild` ends Chromium and every helper it started.

use super::cmdline;
use std::ffi::{OsStr, c_void};
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, STILL_ACTIVE, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::{LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY, LockFileEx};
use windows_sys::Win32::System::IO::OVERLAPPED;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
    DETACHED_PROCESS, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetExitCodeProcess,
    InitializeProcThreadAttributeList, OpenProcess, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute,
    WaitForSingleObject,
};

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(Some(0)).collect()
}

/// A new job object whose processes are all terminated when its last handle closes.
fn kill_on_close_job(breakaway_ok: bool) -> io::Result<OwnedHandle> {
    // SAFETY: both arguments may be null (default security, unnamed job).
    let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if job.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: CreateJobObjectW returned a fresh handle that nothing else owns.
    let job = unsafe { OwnedHandle::from_raw_handle(job as RawHandle) };
    // SAFETY: an all-zero JOBOBJECT_EXTENDED_LIMIT_INFORMATION is a valid "no limits" value.
    let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    info.BasicLimitInformation.LimitFlags =
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | if breakaway_ok { JOB_OBJECT_LIMIT_BREAKAWAY_OK } else { 0 };
    // SAFETY: `info` is the struct this information class expects, with its exact size.
    check(unsafe {
        SetInformationJobObject(
            job.as_raw_handle() as HANDLE,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast::<c_void>(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    })?;
    Ok(job)
}

/// Put mosio in its process-wide kill-on-close job (see the module docs). Idempotent; a failure (e.g. a parent job
/// that forbids nesting, which no supported Windows version has) only loses the cleanup guarantee, so it is ignored.
pub fn init() {
    static JOB: OnceLock<Option<OwnedHandle>> = OnceLock::new();
    JOB.get_or_init(|| {
        let job = kill_on_close_job(true).ok()?;
        // SAFETY: both handles are valid; GetCurrentProcess is a pseudo-handle that needs no closing.
        let ok = unsafe { AssignProcessToJobObject(job.as_raw_handle() as HANDLE, GetCurrentProcess()) };
        // the handle is kept for the life of the process: closing it is what kills the children
        (ok != 0).then_some(job)
    });
}

/// A process that outlives mosio (the render daemon): it leaves mosio's kill-on-close job (the job allows that), gets
/// no console and is in its own process group, so the user's Ctrl-C does not reach it.
pub fn detach_command(cmd: &mut Command) -> &mut Command {
    init();
    cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW | DETACHED_PROCESS | CREATE_BREAKAWAY_FROM_JOB)
}

/// `CREATE_NEW_PROCESS_GROUP` (Ctrl-C goes to mosio only) and `CREATE_NO_WINDOW` (no console window flashes up when
/// mosio itself runs without one). Dying with mosio comes from the job `init` set up.
pub fn harden_command(cmd: &mut Command) -> &mut Command {
    init();
    cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW)
}

/// An exclusive, non-blocking lock on the whole of `f` (released when the handle closes).
pub fn try_lock_exclusive(f: &File) -> bool {
    // SAFETY: a zeroed OVERLAPPED is valid for a synchronous lock starting at offset 0.
    let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
    // SAFETY: the handle is open for the duration of the call; `ov` outlives it.
    unsafe {
        LockFileEx(f.as_raw_handle() as HANDLE, LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY, 0, u32::MAX, u32::MAX, &mut ov) != 0
    }
}

/// An exclusive lock on the whole of `f`, waiting for it (released when the handle closes).
pub fn lock_exclusive(f: &File) -> io::Result<()> {
    // SAFETY: a zeroed OVERLAPPED is valid for a synchronous lock starting at offset 0.
    let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
    // SAFETY: the handle is open for the duration of the call; `ov` outlives it.
    check(unsafe { LockFileEx(f.as_raw_handle() as HANDLE, LOCKFILE_EXCLUSIVE_LOCK, 0, u32::MAX, u32::MAX, &mut ov) })
}

/// Read exactly `buf.len()` bytes at `offset` (Windows moves the file position; callers here never rely on it).
pub fn read_exact_at(f: &File, mut buf: &mut [u8], mut offset: u64) -> io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        match f.seek_read(buf, offset) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                buf = &mut buf[n..];
                offset += n as u64;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Size and modification time of `m`. NTFS has no inode number in `Metadata` and no change time.
/// (volume serial, file index) of an open file: the identity `safefs::Root::ident` reports for a path. `stamp` cannot
/// give it (std's `Metadata` has no file index on stable), so code that compares identities uses this.
pub fn file_id(f: &File) -> io::Result<(u64, u64)> {
    mosio_winfs::file_id(f)
}

/// Hard links of the file at `path` itself; a final symlink or junction is opened as itself, not followed.
pub fn path_link_count(path: &Path) -> io::Result<u64> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    let f = File::options()
        .access_mode(0)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    Ok(u64::from(mosio_winfs::link_count(&f)?))
}

/// Set the modification time of the file at `path`. Windows needs FILE_WRITE_ATTRIBUTES for that, which a read-only
/// open lacks; it is granted even on a read-only file, so blobs keep their read-only attribute.
pub fn set_mtime(path: &Path, t: std::time::SystemTime) -> io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_WRITE_ATTRIBUTES};
    File::options()
        .access_mode(FILE_WRITE_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .open(path)?
        .set_modified(t)
}

/// `p` without the `\\?\` prefix when the plain form is short enough for every program (MAX_PATH) and lossless;
/// otherwise unchanged. Git, FFmpeg and Chromium are handed paths in this form.
pub fn plain_path(p: std::path::PathBuf) -> std::path::PathBuf {
    let Some(s) = p.to_str() else { return p };
    let plain = if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        return p;
    };
    if plain.len() < 260 { std::path::PathBuf::from(plain) } else { p }
}

/// `std::fs::canonicalize` in the plain form ([`plain_path`]) other programs accept.
pub fn canonicalize(p: &Path) -> io::Result<std::path::PathBuf> {
    std::fs::canonicalize(p).map(plain_path)
}

/// Nothing to do: NTFS journals directory changes itself, and a directory handle cannot be flushed.
pub fn sync_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}

pub fn stamp(m: &std::fs::Metadata) -> super::FileStamp {
    let mtime_ns = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as i128);
    super::FileStamp { dev: 0, ino: 0, size: m.len(), mtime_ns, ctime_ns: mtime_ns, nlink: 1 }
}

/// Open `path` for reading without following a final symlink or junction (the reparse point itself is opened and
/// then refused), sharing read, write and delete so a concurrent writer is never blocked.
pub fn open_nofollow_read(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE};
    let f = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    if f.metadata()?.file_type().is_symlink() {
        return Err(io::Error::other("a symlink or junction is never followed"));
    }
    Ok(f)
}

/// The final path of an open file (`\\?\C:\...`, the same form `std::fs::canonicalize` returns).
pub fn path_of(f: &File) -> io::Result<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_NAME_NORMALIZED, GetFinalPathNameByHandleW, VOLUME_NAME_DOS};
    let mut buf = vec![0u16; 512];
    loop {
        // SAFETY: a valid handle and a buffer of the stated length.
        let n = unsafe {
            GetFinalPathNameByHandleW(
                f.as_raw_handle() as HANDLE,
                buf.as_mut_ptr(),
                buf.len() as u32,
                FILE_NAME_NORMALIZED | VOLUME_NAME_DOS,
            )
        } as usize;
        if n == 0 {
            return Err(io::Error::last_os_error());
        }
        if n < buf.len() {
            return Ok(std::ffi::OsString::from_wide(&buf[..n]).into());
        }
        buf.resize(n + 1, 0);
    }
}

/// Files under the user's profile are private through its ACL; Windows has no mode bits to check.
pub fn readable_by_others(_m: &std::fs::Metadata) -> bool {
    false
}

/// Whether `dir` holds `name` as a program `PATH` would find (`name`, or `name` with a `PATHEXT` extension).
pub fn is_executable_in(dir: &Path, name: &str) -> bool {
    let exts = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
    std::iter::once(String::new())
        .chain(exts.split(';').filter(|e| !e.is_empty()).map(str::to_ascii_lowercase))
        .any(|e| dir.join(format!("{name}{e}")).is_file())
}

/// Windows has no permission bits: privacy comes from the ACL of the user's profile.
pub fn set_mode(_path: &Path, _mode: u32) {}

/// Windows cannot replace a process image: run `cmd` with this process's stdio, wait, and exit with its status.
/// It is in mosio's job, so it also ends if mosio is killed. Returns only if it cannot be started.
pub fn exec_replace(cmd: &mut Command) -> io::Error {
    init();
    match cmd.status() {
        Ok(st) => std::process::exit(st.code().unwrap_or(1)),
        Err(e) => e,
    }
}

/// A directory symlink at `link` pointing to `target`. Needs Developer Mode or the symlink privilege; without
/// them the error says so, and callers fall back to copying where they can.
pub fn symlink_dir(target: &Path, link: &Path) -> io::Result<()> {
    std::os::windows::fs::symlink_dir(target, link)
        .map_err(|e| io::Error::new(e.kind(), format!("{e} (directory links need Windows Developer Mode; copy instead of linking)")))
}

/// Windows has no root refusal: Chromium's sandbox runs under an administrator account too.
pub fn is_superuser() -> bool {
    false
}

/// The per-user temp directory (`%TEMP%`) is already private to the user, so ownership is not re-checked.
pub fn owned_by_current_user(_m: &std::fs::Metadata) -> bool {
    true
}

/// Whether a process with this pid is still running.
pub fn pid_alive(pid: u32) -> bool {
    // SAFETY: OpenProcess with a plain pid; a null result means no such process (or no access, treated as alive).
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if h.is_null() {
        return io::Error::last_os_error().raw_os_error() == Some(5); // ERROR_ACCESS_DENIED: exists, not ours
    }
    let mut code = 0u32;
    // SAFETY: `h` is a valid process handle we own and close right after.
    let alive = unsafe { GetExitCodeProcess(h, &mut code) } != 0 && code == STILL_ACTIVE as u32;
    // SAFETY: closing the handle OpenProcess returned.
    unsafe { CloseHandle(h) };
    alive
}

/// Kill the process `pid` outright (TerminateProcess, exit code 1). The caller makes sure the pid is still its own
/// child; a pid that is gone or not ours is ignored.
pub fn kill_pid(pid: u32) {
    use windows_sys::Win32::System::Threading::{PROCESS_TERMINATE, TerminateProcess};
    // SAFETY: OpenProcess with a plain pid; a null handle is checked.
    let h = unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) };
    if !h.is_null() {
        // SAFETY: `h` is a valid process handle we own and close right after.
        unsafe {
            TerminateProcess(h, 1);
            CloseHandle(h);
        }
    }
}

/// Fill `buf` from the system's cryptographic random source.
pub fn fill_random(buf: &mut [u8]) -> io::Result<()> {
    getrandom::fill(buf).map_err(|e| io::Error::other(e.to_string()))
}

/// An anonymous pipe as (read end, write end); neither end is inheritable yet.
fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut r, mut w): (HANDLE, HANDLE) = (std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: valid out-pointers; null security attributes = not inheritable.
    check(unsafe { CreatePipe(&mut r, &mut w, std::ptr::null(), 0) })?;
    // SAFETY: CreatePipe succeeded, so both handles are fresh and owned only by us.
    Ok(unsafe { (OwnedHandle::from_raw_handle(r as RawHandle), OwnedHandle::from_raw_handle(w as RawHandle)) })
}

/// An inheritable duplicate of `h` (the original stays non-inheritable, so other spawns never pick it up).
fn inheritable(h: RawHandle) -> io::Result<OwnedHandle> {
    let mut dup: HANDLE = std::ptr::null_mut();
    // SAFETY: duplicating a valid handle of our own process into our own process.
    check(unsafe { DuplicateHandle(GetCurrentProcess(), h as HANDLE, GetCurrentProcess(), &mut dup, 0, 1, DUPLICATE_SAME_ACCESS) })?;
    // SAFETY: DuplicateHandle succeeded and the duplicate is ours alone.
    Ok(unsafe { OwnedHandle::from_raw_handle(dup as RawHandle) })
}

/// The `lpReserved2` block the MSVC runtime reads its inherited fd table from: a 32-bit count, one flag byte per fd,
/// then one HANDLE per fd, packed without padding.
fn crt_fd_block(fds: &[(u8, HANDLE)]) -> Vec<u8> {
    let mut b = Vec::with_capacity(4 + fds.len() * (1 + size_of::<usize>()));
    b.extend_from_slice(&(fds.len() as u32).to_le_bytes());
    b.extend(fds.iter().map(|(flags, _)| *flags));
    for (_, h) in fds {
        b.extend_from_slice(&(*h as usize).to_ne_bytes());
    }
    b
}

/// C runtime fd flags (`FOPEN`, `FPIPE`, `FDEV`).
const FOPEN: u8 = 0x01;
const FPIPE: u8 = 0x08;
const FDEV: u8 = 0x40;

/// A child started by `spawn_with_pipes`, held in its own kill-on-close job.
pub struct PipeChild {
    process: OwnedHandle,
    /// closing it terminates the child and every process it started
    _job: Option<OwnedHandle>,
}

impl PipeChild {
    /// `Some(exit code)` once the process has exited.
    pub fn try_wait(&mut self) -> io::Result<Option<u32>> {
        // SAFETY: a valid process handle; a zero timeout only polls.
        if unsafe { WaitForSingleObject(self.process.as_raw_handle() as HANDLE, 0) } != WAIT_OBJECT_0 {
            return Ok(None);
        }
        let mut code = 0u32;
        // SAFETY: a valid process handle and out-pointer.
        check(unsafe { GetExitCodeProcess(self.process.as_raw_handle() as HANDLE, &mut code) })?;
        Ok(Some(code))
    }

    pub fn kill(&mut self) -> io::Result<()> {
        // SAFETY: a valid process handle; terminating an already exited process fails harmlessly.
        unsafe { TerminateProcess(self.process.as_raw_handle() as HANDLE, 1) };
        Ok(())
    }

    pub fn wait(&mut self) -> io::Result<u32> {
        // SAFETY: a valid process handle; INFINITE wait.
        unsafe { WaitForSingleObject(self.process.as_raw_handle() as HANDLE, u32::MAX) };
        self.try_wait().map(|c| c.unwrap_or(1))
    }
}

/// A CreateProcessW environment block (UTF-16, `NAME=value` each NUL-terminated, sorted by name without case, ended by
/// one more NUL).
fn environment_block(env: &[(std::ffi::OsString, std::ffi::OsString)]) -> Vec<u16> {
    let mut vars: Vec<&(std::ffi::OsString, std::ffi::OsString)> = env.iter().collect();
    vars.sort_by_key(|(k, _)| k.to_string_lossy().to_uppercase());
    let mut block = Vec::new();
    for (k, v) in vars {
        block.extend(k.encode_wide());
        block.push(u16::from(b'='));
        block.extend(v.encode_wide());
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    block
}

/// The pipes of a launched child: mosio writes `to_child` (the child's fd 3) and reads `from_child` (its fd 4).
pub struct ChildPipes {
    pub to_child: File,
    pub from_child: File,
}

/// Start `program` with `args`, stdin/stdout on `NUL`, stderr to `stderr`, and two pipes as the child's C runtime
/// fds 3 (read) and 4 (write), and the environment `env` (nothing of mosio's own). Nothing else is inherited.
pub fn spawn_with_pipes(
    program: &Path,
    args: &[String],
    stderr: &File,
    env: &[(std::ffi::OsString, std::ffi::OsString)],
) -> io::Result<(PipeChild, ChildPipes)> {
    init();
    let (in_r, in_w) = pipe()?; // child reads commands from in_r
    let (out_r, out_w) = pipe()?; // child writes replies to out_w
    let null = File::options().read(true).write(true).open("NUL")?;
    // the child's copies: inheritable duplicates, closed in this process once the child has started
    let child_null = inheritable(null.as_raw_handle())?;
    let child_err = inheritable(stderr.as_raw_handle())?;
    let child_in = inheritable(in_r.as_raw_handle())?;
    let child_out = inheritable(out_w.as_raw_handle())?;
    drop((in_r, out_w, null));
    let h = |o: &OwnedHandle| o.as_raw_handle() as HANDLE;
    let mut fds = crt_fd_block(&[
        (FOPEN | FDEV, h(&child_null)),
        (FOPEN | FDEV, h(&child_null)),
        (FOPEN, h(&child_err)),
        (FOPEN | FPIPE, h(&child_in)),
        (FOPEN | FPIPE, h(&child_out)),
    ]);
    let inherit = [h(&child_null), h(&child_err), h(&child_in), h(&child_out)];

    // attribute list with the explicit handle list
    let mut size = 0usize;
    // SAFETY: the documented size query (null list); it fails with ERROR_INSUFFICIENT_BUFFER and sets `size`.
    unsafe { InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size) };
    let mut attr_buf = vec![0u64; size.div_ceil(8)];
    let attrs = attr_buf.as_mut_ptr().cast::<c_void>();
    // SAFETY: `attrs` points at `size` writable, 8-aligned bytes.
    check(unsafe { InitializeProcThreadAttributeList(attrs, 1, 0, &mut size) })?;
    struct AttrList(*mut c_void);
    impl Drop for AttrList {
        fn drop(&mut self) {
            // SAFETY: the list was initialised and is deleted once, before its buffer is freed.
            unsafe { DeleteProcThreadAttributeList(self.0) }
        }
    }
    let _attrs_guard = AttrList(attrs);
    // SAFETY: `inherit` outlives CreateProcessW below; the size is that of the whole array.
    check(unsafe {
        UpdateProcThreadAttribute(
            attrs,
            0,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
            inherit.as_ptr().cast::<c_void>(),
            size_of_val(&inherit),
            std::ptr::null_mut(),
            std::ptr::null(),
        )
    })?;

    // SAFETY: an all-zero STARTUPINFOEXW is valid; the fields used are set below.
    let mut si: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
    si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    si.StartupInfo.hStdInput = h(&child_null);
    si.StartupInfo.hStdOutput = h(&child_null);
    si.StartupInfo.hStdError = h(&child_err);
    si.StartupInfo.cbReserved2 = u16::try_from(fds.len()).map_err(io::Error::other)?;
    si.StartupInfo.lpReserved2 = fds.as_mut_ptr();
    si.lpAttributeList = attrs;

    let prog = program.to_str().ok_or_else(|| io::Error::other("program path is not valid Unicode"))?;
    let mut line: Vec<u16> = wide(OsStr::new(&cmdline::quote(prog, args.iter().map(String::as_str))));
    let app = wide(program.as_os_str());
    let env_block = environment_block(env);
    // SAFETY: an all-zero PROCESS_INFORMATION is a valid out-value.
    let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: every pointer refers to a live, NUL-terminated (strings) or fully initialised (structs) value that
    // outlives the call; the command-line buffer is mutable as CreateProcessW requires.
    check(unsafe {
        CreateProcessW(
            app.as_ptr(),
            line.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW,
            env_block.as_ptr().cast(),
            std::ptr::null(),
            (&raw const si).cast(),
            &mut pi,
        )
    })?;
    // SAFETY: CreateProcessW succeeded, so both handles are fresh and ours.
    let (process, thread) =
        unsafe { (OwnedHandle::from_raw_handle(pi.hProcess as RawHandle), OwnedHandle::from_raw_handle(pi.hThread as RawHandle)) };
    // a job of its own (nested in mosio's), joined while still suspended so no helper process can start outside it
    let job = kill_on_close_job(false).ok().filter(|j| {
        // SAFETY: both handles are valid.
        unsafe { AssignProcessToJobObject(j.as_raw_handle() as HANDLE, h(&process)) != 0 }
    });
    // SAFETY: the primary thread handle of the suspended child.
    if unsafe { ResumeThread(h(&thread)) } == u32::MAX {
        let e = io::Error::last_os_error();
        // SAFETY: terminating the child we just created.
        unsafe { TerminateProcess(h(&process), 1) };
        return Err(e);
    }
    drop((child_null, child_err, child_in, child_out, thread));
    let child = PipeChild { process, _job: job };
    Ok((child, ChildPipes { to_child: File::from(in_w), from_child: File::from(out_r) }))
}

/// Clear the FILE_ATTRIBUTE_TEMPORARY a `tempfile` staged file is created with, so a published output is an ordinary
/// file. `path` is passed as is (give a `\\?\` verbatim path for one past 259 characters); best effort.
pub fn clear_temporary_attr(path: &Path) {
    use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_NORMAL, SetFileAttributesW};
    let w: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: `w` is a NUL-terminated wide string that outlives the call
    unsafe {
        SetFileAttributesW(w.as_ptr(), FILE_ATTRIBUTE_NORMAL);
    }
}
