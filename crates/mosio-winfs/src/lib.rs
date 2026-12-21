//! Windows file access that never follows a link, shared by the CLI (`safefs`) and the Agent Host (`fsat`).
//!
//! Unix code walks a tree with `openat(O_NOFOLLOW)` from a directory descriptor. The Windows equivalent here opens
//! every component relative to its parent's handle (`NtCreateFile` with `RootDirectory`) and with
//! `FILE_OPEN_REPARSE_POINT`, so a symlink or junction is opened as itself and then refused. Only reparse points that
//! stand for another name ("name surrogates": symlinks, junctions, mount points) are links. Other reparse points
//! (OneDrive placeholders, deduplicated files) are ordinary files to the user: they are opened a second time without
//! the flag and accepted only when the second handle is the same file as the first.
//!
//! Replacing an entry is a rename by handle (`FileRenameInformationEx`, target directory given by handle), removing one is a
//! delete by handle (`FileDispositionInfoEx`), both with POSIX semantics so an open reader does not block them.
//!
//! On other operating systems this crate is empty.
#![cfg(windows)]

use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::Path;

use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows_sys::Wdk::Storage::FileSystem::{
    FILE_OPEN_REPARSE_POINT, FILE_SYNCHRONOUS_IO_NONALERT, FileRenameInformation, FileRenameInformationEx, NtCreateFile,
    NtSetInformationFile,
};
use windows_sys::Win32::Foundation::{
    ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED, HANDLE, OBJ_CASE_INSENSITIVE, RtlNtStatusToDosError, UNICODE_STRING,
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_TAG_INFO, FILE_DISPOSITION_FLAG_DELETE,
    FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_INFO,
    FILE_DISPOSITION_INFO_EX, FILE_FULL_DIR_INFO, FILE_RENAME_INFO, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FileAttributeTagInfo, FileDispositionInfo, FileDispositionInfoEx, FileFullDirectoryInfo, FileFullDirectoryRestartInfo,
    GetFileInformationByHandle, GetFileInformationByHandleEx, SYNCHRONIZE, SetFileInformationByHandle,
};

pub use windows_sys::Wdk::Storage::FileSystem::{FILE_CREATE as CREATE, FILE_OPEN as OPEN, FILE_OPEN_IF as OPEN_IF};
use windows_sys::Wdk::Storage::FileSystem::{FILE_DIRECTORY_FILE, FILE_NON_DIRECTORY_FILE};
use windows_sys::Win32::Storage::FileSystem::FILE_TRAVERSE;
pub use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_GENERIC_READ as READ, FILE_GENERIC_WRITE as WRITE,
    FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES,
};

/// `IsReparseTagNameSurrogate`: the reparse point stands for another named entity (a link of some kind).
const NAME_SURROGATE: u32 = 0x2000_0000;
const FILE_RENAME_FLAG_REPLACE_IF_EXISTS: u32 = 1;
const FILE_RENAME_FLAG_POSIX_SEMANTICS: u32 = 2;
const ERROR_NO_MORE_FILES: i32 = 18;
const SHARE_ALL: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
/// Access for walking and listing a directory.
pub const DIR_ACCESS: u32 = FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES | SYNCHRONIZE;

/// What an entry turned out to be when it was opened without following it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Dir,
    File,
}

/// A name as UTF-16, refused when it holds a NUL or does not fit an NT name.
pub fn wide(s: &OsStr) -> io::Result<Vec<u16>> {
    let w: Vec<u16> = s.encode_wide().collect();
    if w.contains(&0) || w.len() * 2 > u16::MAX as usize {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "a file name with a NUL, or too long"));
    }
    Ok(w)
}

fn os_err(code: u32) -> io::Error {
    io::Error::from_raw_os_error(code as i32)
}

/// A link (symlink, junction, mount point) is refused with this error.
pub fn link_refused() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "a symlink or junction is never followed")
}

/// `NtCreateFile` of `name` relative to the directory `parent`. With `reparse`, a reparse point at `name` is opened
/// as itself (never followed). `want` adds `FILE_DIRECTORY_FILE` / `FILE_NON_DIRECTORY_FILE`.
pub fn nt_open(parent: &File, name: &[u16], access: u32, disposition: u32, want: Option<Kind>, reparse: bool) -> io::Result<File> {
    let us = UNICODE_STRING { Length: (name.len() * 2) as u16, MaximumLength: (name.len() * 2) as u16, Buffer: name.as_ptr() as *mut u16 };
    let oa = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: parent.as_raw_handle() as HANDLE,
        ObjectName: &us,
        Attributes: OBJ_CASE_INSENSITIVE,
        SecurityDescriptor: std::ptr::null(),
        SecurityQualityOfService: std::ptr::null(),
    };
    let type_opt = match want {
        Some(Kind::Dir) => FILE_DIRECTORY_FILE,
        Some(Kind::File) => FILE_NON_DIRECTORY_FILE,
        None => 0,
    };
    let opts = type_opt | FILE_SYNCHRONOUS_IO_NONALERT | if reparse { FILE_OPEN_REPARSE_POINT } else { 0 };
    let mut h: HANDLE = std::ptr::null_mut();
    // SAFETY: an all-zero IO_STATUS_BLOCK is valid; NtCreateFile fills it.
    let mut iosb = unsafe { std::mem::zeroed() };
    // SAFETY: every pointer refers to a live local; `name` outlives the call; the handle is checked before use.
    let st = unsafe {
        NtCreateFile(
            &mut h,
            access | SYNCHRONIZE,
            &oa,
            &mut iosb,
            std::ptr::null(),
            FILE_ATTRIBUTE_NORMAL,
            SHARE_ALL,
            disposition,
            opts,
            std::ptr::null(),
            0,
        )
    };
    if st < 0 {
        // SAFETY: plain status-code translation.
        return Err(os_err(unsafe { RtlNtStatusToDosError(st) }));
    }
    // SAFETY: `h` is a fresh handle that nothing else owns.
    Ok(unsafe { File::from_raw_handle(h as _) })
}

/// `(attributes, reparse tag)` of an open entry.
pub fn attr_tag(f: &File) -> io::Result<(u32, u32)> {
    let mut t = FILE_ATTRIBUTE_TAG_INFO { FileAttributes: 0, ReparseTag: 0 };
    // SAFETY: valid handle and a buffer of the size we pass.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            f.as_raw_handle() as HANDLE,
            FileAttributeTagInfo,
            (&raw mut t).cast(),
            size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
        )
    };
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok((t.FileAttributes, t.ReparseTag)) }
}

fn by_handle(f: &File) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
    // SAFETY: an all-zero BY_HANDLE_FILE_INFORMATION is valid; the call fills it.
    let mut i: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: valid handle and buffer.
    if unsafe { GetFileInformationByHandle(f.as_raw_handle() as HANDLE, &mut i) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(i)
}

/// `(volume serial, file index)`: what `(st_dev, st_ino)` is on Unix.
pub fn file_id(f: &File) -> io::Result<(u64, u64)> {
    let i = by_handle(f)?;
    Ok((u64::from(i.dwVolumeSerialNumber), u64::from(i.nFileIndexHigh) << 32 | u64::from(i.nFileIndexLow)))
}

/// Number of hard links of an open file (`st_nlink`).
pub fn link_count(f: &File) -> io::Result<u32> {
    Ok(by_handle(f)?.nNumberOfLinks)
}

/// Open `name` below `parent` without following a link. A non-link reparse point (cloud placeholder, dedup) is opened
/// a second time normally and accepted only when it is still the same file. `want` refuses the other kind.
pub fn open_at(parent: &File, name: &[u16], access: u32, disposition: u32, want: Option<Kind>) -> io::Result<(File, Kind)> {
    let f = nt_open(parent, name, access | FILE_READ_ATTRIBUTES, disposition, want, true)?;
    let (attrs, tag) = attr_tag(&f)?;
    let kind = if attrs & FILE_ATTRIBUTE_DIRECTORY != 0 { Kind::Dir } else { Kind::File };
    if attrs & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
        return Ok((f, kind));
    }
    if tag & NAME_SURROGATE != 0 {
        return Err(link_refused());
    }
    let again = nt_open(parent, name, access | FILE_READ_ATTRIBUTES, OPEN, want, false)?;
    if file_id(&again)? != file_id(&f)? {
        return Err(io::Error::other("the entry changed while it was opened"));
    }
    Ok((again, kind))
}

/// Walk `comps` below `root` one directory at a time, no link followed; `create` makes missing directories.
pub fn walk(root: &File, comps: &[Vec<u16>], create: bool) -> io::Result<File> {
    let mut cur = root.try_clone()?;
    for name in comps {
        cur = open_at(&cur, name, DIR_ACCESS, if create { OPEN_IF } else { OPEN }, Some(Kind::Dir))?.0;
    }
    Ok(cur)
}

fn set_info<T>(f: &File, class: i32, v: *const T, len: usize) -> io::Result<()> {
    // SAFETY: valid handle; `v` points to at least `len` readable bytes (the callers' contract).
    if unsafe { SetFileInformationByHandle(f.as_raw_handle() as HANDLE, class, v.cast(), len as u32) } == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// `NtSetInformationFile`: unlike `SetFileInformationByHandle`, which turns a rename target into a full DOS path,
/// it takes the name as given, so a name relative to `RootDirectory` works.
fn nt_set_info<T>(f: &File, class: i32, v: *const T, len: usize) -> io::Result<()> {
    // SAFETY: an all-zero IO_STATUS_BLOCK is valid; the call fills it.
    let mut iosb = unsafe { std::mem::zeroed() };
    // SAFETY: valid handle; `v` points to at least `len` readable bytes (the callers' contract).
    let st = unsafe { NtSetInformationFile(f.as_raw_handle() as HANDLE, &mut iosb, v.cast(), len as u32, class) };
    if st < 0 {
        // SAFETY: plain status-code translation.
        return Err(os_err(unsafe { RtlNtStatusToDosError(st) }));
    }
    Ok(())
}

fn unsupported(e: &io::Error) -> bool {
    matches!(e.raw_os_error().map(|c| c as u32), Some(ERROR_INVALID_PARAMETER | ERROR_NOT_SUPPORTED))
}

/// Rename the open entry `f` (opened with `DELETE`) to `name` inside the directory `dir`, replacing an existing entry
/// (the entry itself: a link there is replaced, never followed).
pub fn rename_handle(f: &File, dir: &File, name: &[u16]) -> io::Result<()> {
    // FILE_RENAME_INFO is variable-length: header, then the name; the u64 buffer keeps it aligned
    let head = std::mem::offset_of!(FILE_RENAME_INFO, FileName);
    // NtSetInformationFile wants at least the whole struct, even when a short name ends inside its padding
    let len = (head + name.len() * 2).max(size_of::<FILE_RENAME_INFO>());
    let mut buf = vec![0u64; len.div_ceil(8) + 1];
    let p = buf.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    let attempt = |ex: bool| -> io::Result<()> {
        // SAFETY: `buf` holds the header plus the name and is aligned for FILE_RENAME_INFO.
        unsafe {
            (*p).Anonymous.Flags = if ex { FILE_RENAME_FLAG_REPLACE_IF_EXISTS | FILE_RENAME_FLAG_POSIX_SEMANTICS } else { 1 };
            (*p).RootDirectory = dir.as_raw_handle() as HANDLE;
            (*p).FileNameLength = (name.len() * 2) as u32;
            std::ptr::copy_nonoverlapping(name.as_ptr(), (&raw mut (*p).FileName).cast::<u16>(), name.len());
        }
        nt_set_info(f, if ex { FileRenameInformationEx } else { FileRenameInformation }, p, len)
    };
    match attempt(true) {
        // FAT/exFAT and older systems have no FileRenameInformationEx (ReplaceIfExists = 1 is the same first byte)
        Err(e) if unsupported(&e) => attempt(false),
        r => r,
    }
}

/// Delete the open entry `f` (opened with `DELETE`): gone from its directory now (POSIX semantics) or, where the
/// filesystem cannot do that, when the last handle closes.
pub fn delete_handle(f: &File) -> io::Result<()> {
    let ex = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
    };
    match set_info(f, FileDispositionInfoEx, &raw const ex, size_of::<FILE_DISPOSITION_INFO_EX>()) {
        Err(e) if unsupported(&e) => {
            let d = FILE_DISPOSITION_INFO { DeleteFile: true };
            set_info(f, FileDispositionInfo, &raw const d, size_of::<FILE_DISPOSITION_INFO>())
        }
        r => r,
    }
}

/// Entries of the open directory `d` as `(name, attributes)`, without `.` and `..`.
pub fn list_handle(d: &File) -> io::Result<Vec<(String, u32)>> {
    let mut out = Vec::new();
    let mut buf = vec![0u64; 8192];
    let mut class = FileFullDirectoryRestartInfo;
    loop {
        // SAFETY: valid directory handle and a buffer of the size we pass.
        let ok =
            unsafe { GetFileInformationByHandleEx(d.as_raw_handle() as HANDLE, class, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32) };
        if ok == 0 {
            let e = io::Error::last_os_error();
            return if e.raw_os_error() == Some(ERROR_NO_MORE_FILES) { Ok(out) } else { Err(e) };
        }
        class = FileFullDirectoryInfo;
        let mut off = 0usize;
        loop {
            // SAFETY: the kernel wrote a chain of FILE_FULL_DIR_INFO records into `buf`; `off` follows NextEntryOffset.
            let rec = unsafe { &*buf.as_ptr().cast::<u8>().add(off).cast::<FILE_FULL_DIR_INFO>() };
            // SAFETY: FileName holds FileNameLength bytes right after the header, inside `buf`.
            let name = unsafe { std::slice::from_raw_parts((&raw const rec.FileName).cast::<u16>(), rec.FileNameLength as usize / 2) };
            let s = String::from_utf16_lossy(name);
            if s != "." && s != ".." {
                out.push((s, rec.FileAttributes));
            }
            if rec.NextEntryOffset == 0 {
                break;
            }
            off += rec.NextEntryOffset as usize;
        }
    }
}

/// Open the directory at `p` by path (links on the way are followed: it is a root the caller chose).
pub fn open_dir_path(p: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS;
    let f = File::options().read(true).share_mode(SHARE_ALL).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(p)?;
    if !f.metadata()?.is_dir() {
        return Err(io::Error::new(io::ErrorKind::NotADirectory, "not a directory"));
    }
    Ok(f)
}

/// Open `path` for reading without following a final link; any other directory link on the way is followed.
pub fn open_nofollow(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT};
    let f = File::options()
        .read(true)
        .share_mode(SHARE_ALL)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    let (attrs, tag) = attr_tag(&f)?;
    if attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 && tag & NAME_SURROGATE != 0 {
        return Err(link_refused());
    }
    if attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        // a cloud placeholder or dedup file: open it normally, it must still be the same file
        let again = File::options().read(true).share_mode(SHARE_ALL).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(path)?;
        if file_id(&again)? != file_id(&f)? {
            return Err(io::Error::other("the entry changed while it was opened"));
        }
        return Ok(again);
    }
    Ok(f)
}

/// Take the exclusive whole-file lock on `f` without waiting (`LockFileEx`): `Ok(false)` when another handle holds it.
pub fn try_lock(f: &File) -> io::Result<bool> {
    use windows_sys::Win32::Foundation::ERROR_LOCK_VIOLATION;
    use windows_sys::Win32::Storage::FileSystem::{LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY, LockFileEx};
    // SAFETY: an all-zero OVERLAPPED (offset 0) is valid for a synchronous lock request.
    let mut ov = unsafe { std::mem::zeroed() };
    // SAFETY: valid handle; the OVERLAPPED lives across the call (the request completes or fails at once).
    let ok = unsafe {
        LockFileEx(f.as_raw_handle() as HANDLE, LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY, 0, u32::MAX, u32::MAX, &mut ov)
    };
    if ok != 0 {
        return Ok(true);
    }
    let e = io::Error::last_os_error();
    if e.raw_os_error() == Some(ERROR_LOCK_VIOLATION as i32) { Ok(false) } else { Err(e) }
}

/// Mark `f` inheritable (or not) by child processes. Rust's `Command` starts children with handle inheritance on, so
/// an inheritable handle reaches every child spawned while the flag is set.
pub fn set_inheritable(f: &File, on: bool) -> io::Result<()> {
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    // SAFETY: valid handle; only the inherit flag changes.
    if unsafe { SetHandleInformation(f.as_raw_handle() as HANDLE, HANDLE_FLAG_INHERIT, if on { HANDLE_FLAG_INHERIT } else { 0 }) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Open (creating them if needed) `<project>/.mosio/lock` without following a link in `.mosio` or `lock`.
pub fn open_lock_file(project: &Path) -> io::Result<File> {
    let root = open_dir_path(project)?;
    let dir = walk(&root, &[wide(OsStr::new(".mosio"))?], true)?;
    Ok(open_at(&dir, &wide(OsStr::new("lock"))?, READ | WRITE, OPEN_IF, Some(Kind::File))?.0)
}

/// The lock a parent process handed over (`MOSIO_LOCK_FD=<handle value>`, an inherited handle): it must be this
/// project's `.mosio/lock`. Windows locks belong to a process, so a child cannot see that its parent holds the lock;
/// it checks that someone does, or takes it through the inherited handle when nobody does.
pub fn check_inherited_lock(project: &Path, value: &str) -> io::Result<()> {
    let raw: usize = value.parse().map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "not a handle value"))?;
    // the handle stays the parent's: borrowed, never closed here
    // SAFETY: the value names a handle this process inherited; before any other use it must be this project's lock
    // file (GetFileInformationByHandle on a wrong handle only fails).
    let inherited = std::mem::ManuallyDrop::new(unsafe { File::from_raw_handle(raw as _) });
    let want = file_id(&open_lock_file(project)?)?;
    if file_id(&inherited)? != want {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "the handle is not this project's .mosio/lock"));
    }
    // true: nobody held it, and this process holds it now through the handle until it exits; false: someone holds
    // it, and the parent that handed it over says that is the parent
    try_lock(&inherited).map(drop)
}

/// Process handles for stopping a child by handle, never by a pid that may have been reused.
pub mod process {
    use std::io;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcess, PROCESS_TERMINATE, TerminateProcess};

    /// An open process handle: the process cannot be replaced by another one with the same pid while it is held.
    pub struct Proc(HANDLE);

    // SAFETY: a process handle may be used and closed from any thread.
    unsafe impl Send for Proc {}

    impl Proc {
        /// Open `pid` for termination; `None` when it is gone or not ours.
        pub fn open(pid: u32) -> Option<Proc> {
            // SAFETY: OpenProcess with a plain pid; a null handle is checked.
            let h = unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) };
            (!h.is_null()).then_some(Proc(h))
        }

        /// End the process at once (exit code 1). One that already exited is left alone.
        pub fn terminate(&self) {
            // SAFETY: a valid process handle we own.
            unsafe { TerminateProcess(self.0, 1) };
        }
    }

    impl Drop for Proc {
        fn drop(&mut self) {
            // SAFETY: closing the handle OpenProcess returned, once.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// Put this process in a job that kills every process in it when the last handle closes, i.e. when this process
    /// exits: the Windows counterpart of `PR_SET_PDEATHSIG` for every child started afterwards.
    pub fn kill_children_on_exit() -> io::Result<()> {
        // SAFETY: an unnamed job with default security.
        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: an all-zero limit structure is valid; only the flags below are set.
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        // SAFETY: valid job handle and a buffer of the stated size; the process handle is the current-process pseudo handle.
        let ok = unsafe {
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            ) != 0
                && AssignProcessToJobObject(job, GetCurrentProcess()) != 0
        };
        if !ok {
            let e = io::Error::last_os_error();
            // SAFETY: closing the job we created and could not use.
            unsafe { CloseHandle(job) };
            return Err(e);
        }
        // the handle is kept open for the life of the process on purpose: closing it would kill the job
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn tmp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("mosio-winfs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn w(s: &str) -> Vec<u16> {
        wide(OsStr::new(s)).unwrap()
    }

    /// Junctions need no privilege, unlike symlinks, so they are what a test can plant on any Windows machine.
    fn junction(link: &Path, target: &Path) -> bool {
        std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(link).arg(target).output().is_ok_and(|o| o.status.success())
    }

    #[test]
    fn create_rename_list_delete_by_handle() {
        let d = tmp("ops");
        let root = open_dir_path(&d).unwrap();
        let sub = walk(&root, &[w("a"), w("b")], true).unwrap();
        let mut f = nt_open(&sub, &w(".tmp-1"), READ | WRITE | DELETE, CREATE, Some(Kind::File), true).unwrap();
        f.write_all(b"one").unwrap();
        assert!(nt_open(&sub, &w(".tmp-1"), READ, CREATE, Some(Kind::File), true).is_err(), "CREATE must not replace");
        // a reader holding the target open does not block the replace
        std::fs::write(d.join("a/b/x.txt"), b"old").unwrap();
        let held = File::open(d.join("a/b/x.txt")).unwrap();
        rename_handle(&f, &sub, &w("x.txt")).unwrap();
        drop((f, held));
        assert_eq!(std::fs::read_to_string(d.join("a/b/x.txt")).unwrap(), "one");
        let names: Vec<String> = list_handle(&sub).unwrap().into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, vec!["x.txt".to_string()]);
        // a one-letter name ends inside the struct's padding: the call still gets the whole struct
        let t = nt_open(&sub, &w(".tmp-2"), READ | WRITE | DELETE, CREATE, Some(Kind::File), true).unwrap();
        rename_handle(&t, &sub, &w("t")).unwrap();
        drop(t);
        assert!(d.join("a/b/t").is_file());
        std::fs::remove_file(d.join("a/b/t")).unwrap();
        let (g, kind) = open_at(&sub, &w("x.txt"), READ | DELETE, OPEN, None).unwrap();
        assert_eq!(kind, Kind::File);
        assert_eq!(link_count(&g).unwrap(), 1);
        let mut s = String::new();
        (&g).read_to_string(&mut s).unwrap();
        assert_eq!(s, "one");
        delete_handle(&g).unwrap();
        drop(g);
        assert!(!d.join("a/b/x.txt").exists());
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn a_junction_is_opened_as_itself_and_refused() {
        let d = tmp("junction");
        std::fs::create_dir_all(d.join("outside")).unwrap();
        std::fs::write(d.join("outside/secret"), b"s").unwrap();
        if !junction(&d.join("link"), &d.join("outside")) {
            eprintln!("mklink /J unavailable; skipped");
            return;
        }
        let root = open_dir_path(&d).unwrap();
        assert!(walk(&root, &[w("link")], false).is_err());
        assert!(open_at(&root, &w("link"), READ, OPEN, None).is_err());
        assert!(open_nofollow(&d.join("link")).is_err());
        // the link itself can be removed, and that never touches its target
        let l = nt_open(&root, &w("link"), DELETE, OPEN, None, true).unwrap();
        delete_handle(&l).unwrap();
        drop(l);
        assert!(d.join("outside/secret").exists());
        std::fs::remove_dir_all(&d).ok();
    }
}
