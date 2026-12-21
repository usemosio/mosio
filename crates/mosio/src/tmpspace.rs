//! Free space in the temp directory, checked before a render writes its working files there.
//!
//! A render keeps its slices, the joined stream and the audio mix in `TMPDIR` (a private directory per render). On a
//! machine whose temp directory is a small tmpfs the mux step used to fail minutes into the render with an FFmpeg
//! `Disk quota exceeded`. The check runs when the work directory is created and again before the mux, and fails with
//! `E_TMP_SPACE` naming the directory and the fix.

use anyhow::{Result, bail};
use std::path::Path;

/// The least free space a render asks for, whatever its size.
pub const MIN_FREE: u64 = 512 << 20;

/// A generous bound of the output size: 0.15 bit per pixel per frame (above a master
/// render's typical 0.05-0.1 at the default CRF).
pub fn expected_output_bytes(width: u32, height: u32, frames: u64) -> u64 {
    (f64::from(width) * f64::from(height) * frames as f64 * 0.15 / 8.0) as u64
}

/// What the working files may need: twice the expected output (the stream and its joined copy), at least [`MIN_FREE`].
pub fn required_bytes(expected_output: u64) -> u64 {
    expected_output.saturating_mul(2).max(MIN_FREE)
}

/// (generic so one line serves both field widths)
#[cfg(unix)]
fn widen(v: impl Into<u64>) -> u64 {
    v.into()
}

/// Free bytes on the file system holding `dir` that an unprivileged process may use. None = unknown.
#[cfg(unix)]
pub fn free_bytes(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    // SAFETY: `c` is a NUL-terminated path and `st` is a zeroed statvfs that the call only writes into.
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: see above; statvfs only reads the path and fills `st`.
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    // f_bavail is u32 on macOS and u64 on Linux
    let free = widen(st.f_bavail).saturating_mul(widen(st.f_frsize));
    Some(free)
}

#[cfg(windows)]
pub fn free_bytes(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut free = 0u64;
    // SAFETY: `wide` is a NUL-terminated UTF-16 path; the two unused out-pointers may be null; `free` is a live u64.
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(free)
}

/// The check with the free space passed in (unit-tested).
pub fn check_with(tmp: &Path, free: Option<u64>, expected_output: u64) -> Result<()> {
    let need = required_bytes(expected_output);
    match free {
        Some(f) if f < need => {
            let var = if cfg!(windows) { "TEMP" } else { "TMPDIR" };
            bail!(
                "E_TMP_SPACE: {} has {} MB free and this render needs about {} MB for its working files; free some space there \
                 or set {var} to a directory with more room (for example {var}=$HOME/.cache/mosio-tmp)",
                tmp.display(),
                f >> 20,
                need >> 20
            )
        }
        _ => Ok(()),
    }
}

/// Fail early when the temp directory cannot hold this render's working files.
pub fn ensure(p: &crate::project::Project) -> Result<()> {
    let tmp = std::env::temp_dir();
    check_with(&tmp, free_bytes(&tmp), expected_output_bytes(p.width, p.height, p.total_frames()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_requirement_is_twice_the_output_and_at_least_512_mb() {
        assert_eq!(required_bytes(10 << 20), 512 << 20);
        assert_eq!(required_bytes(1 << 30), 2 << 30);
        // the reporter's 3072-frame 1080x1920 render: about 100 MB expected, so the floor decides
        assert!(expected_output_bytes(1080, 1920, 3072) < 256 << 20);
    }

    #[test]
    fn too_little_space_fails_with_a_code_the_directory_and_the_fix() {
        let e = check_with(Path::new("/tmp"), Some(100 << 20), 50 << 20).unwrap_err().to_string();
        assert!(e.starts_with("E_TMP_SPACE:"), "{e}");
        assert!(e.contains("/tmp") && e.contains("100 MB free") && e.contains("512 MB"), "{e}");
        assert!(e.contains(if cfg!(windows) { "TEMP" } else { "TMPDIR" }), "{e}");
    }

    #[test]
    fn enough_or_unknown_space_passes() {
        assert!(check_with(Path::new("/tmp"), Some(512 << 20), 50 << 20).is_ok());
        assert!(check_with(Path::new("/tmp"), None, 50 << 20).is_ok());
        assert!(check_with(Path::new("/tmp"), Some(3 << 30), 1 << 30).is_ok());
        assert!(check_with(Path::new("/tmp"), Some((2 << 30) - 1), 1 << 30).is_err());
    }

    #[test]
    fn free_space_of_a_real_directory_is_known() {
        assert!(free_bytes(&std::env::temp_dir()).is_some());
    }
}
