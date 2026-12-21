//! Resident memory of a process tree (a process and every descendant), in MiB. Sampled every 250 ms during renders
//! for the report's `peak_rss_mb`. A failed or unsupported read counts as 0, never panics.
//!
//! What each OS reports, so the number compares across machines:
//! - Linux: the sum of RSS (`/proc/<pid>/stat` field 24, in 4 KiB pages).
//! - macOS: the sum of `pti_resident_size` (resident memory, `proc_pidinfo(PROC_PIDTASKINFO)`).
//! - Windows: the sum of working sets (`WorkingSetSize`, the RSS equivalent, not commit), found by a Toolhelp32
//!   walk of parent pids. Not the Job Object: callers name an arbitrary root, and a breakaway child leaves the job.

#[cfg(any(target_os = "linux", windows))]
use std::collections::HashMap;

#[cfg(any(target_os = "linux", windows))]
/// Whether `pid`'s parent chain (`ppid`) reaches `root` (`root` itself included).
fn in_tree(pid: u32, root: u32, ppid: &HashMap<u32, u32>) -> bool {
    let mut p = pid;
    for _ in 0..64 {
        if p == root {
            return true;
        }
        match ppid.get(&p) {
            Some(&q) if q != 0 && q != p => p = q,
            _ => return false,
        }
    }
    false
}

#[cfg(any(target_os = "linux", windows))]
/// Sums `rss` over every pid in the tree below `root`.
fn tree_sum(root: u32, ppid: &HashMap<u32, u32>, rss: &HashMap<u32, u64>) -> u64 {
    rss.iter().filter(|&(&pid, _)| in_tree(pid, root, ppid)).map(|(_, &r)| r).sum()
}

#[cfg(target_os = "linux")]
pub(crate) fn rss_tree_mb(root: u32) -> f64 {
    let mut ppid: HashMap<u32, u32> = HashMap::new();
    let mut rss: HashMap<u32, u64> = HashMap::new();
    if let Ok(rd) = std::fs::read_dir("/proc") {
        for e in rd.flatten() {
            let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else { continue };
            if let Ok(st) = std::fs::read_to_string(format!("/proc/{pid}/stat"))
                && let Some(after) = st.rfind(')').map(|i| &st[i + 2..])
            {
                let f: Vec<&str> = after.split(' ').collect();
                if f.len() > 21 {
                    ppid.insert(pid, f[1].parse().unwrap_or(0));
                    rss.insert(pid, f[21].parse::<u64>().unwrap_or(0) * 4096);
                }
            }
        }
    }
    tree_sum(root, &ppid, &rss) as f64 / 1048576.0
}

#[cfg(target_os = "macos")]
pub(crate) fn rss_tree_mb(root: u32) -> f64 {
    // Walks down from `root` with proc_listchildpids, so only the tree is touched (not every process on the machine).
    let mut total = 0u64;
    let mut stack = vec![root as libc::pid_t];
    let mut seen = std::collections::HashSet::new();
    let mut kids = vec![0 as libc::pid_t; 1024];
    while let Some(pid) = stack.pop() {
        if !seen.insert(pid) || seen.len() > 4096 {
            continue;
        }
        // SAFETY: proc_taskinfo is a plain C struct of integers; all-zero is a valid value.
        let mut ti: libc::proc_taskinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::proc_taskinfo>() as libc::c_int;
        // SAFETY: `ti` is a valid, writable proc_taskinfo of `size` bytes for the duration of the call.
        let n = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTASKINFO, 0, (&raw mut ti).cast(), size) };
        if n == size {
            total += ti.pti_resident_size;
        }
        kids.iter_mut().for_each(|k| *k = 0);
        let bytes = (kids.len() * std::mem::size_of::<libc::pid_t>()) as libc::c_int;
        // SAFETY: `kids` is a valid, writable buffer of `bytes` bytes for the duration of the call.
        let n = unsafe { libc::proc_listchildpids(pid, kids.as_mut_ptr().cast(), bytes) };
        // The return value is a count on current macOS (bytes on some older ones): clamp to the buffer and skip the
        // zeroed tail either way.
        let n = (n.max(0) as usize).min(kids.len());
        stack.extend(kids[..n].iter().copied().filter(|&k| k > 0));
    }
    total as f64 / 1048576.0
}

#[cfg(windows)]
pub(crate) fn rss_tree_mb(root: u32) -> f64 {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    let mut ppid: HashMap<u32, u32> = HashMap::new();
    // SAFETY: plain call; the returned handle is checked and closed below.
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE || snap.is_null() {
        return 0.0;
    }
    // SAFETY: PROCESSENTRY32W is a plain C struct of integers and a u16 array; all-zero is a valid value.
    let mut pe: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    // SAFETY: `snap` is a live snapshot handle and `pe` a writable PROCESSENTRY32W with dwSize set.
    let mut ok = unsafe { Process32FirstW(snap, &mut pe) };
    while ok != 0 {
        ppid.insert(pe.th32ProcessID, pe.th32ParentProcessID);
        // SAFETY: as above.
        ok = unsafe { Process32NextW(snap, &mut pe) };
    }
    // SAFETY: `snap` is a handle this function owns and closes once.
    unsafe { CloseHandle(snap) };

    // Pid reuse: a stale parent pid can name a newer, unrelated process. Only the tree below our own `root` is
    // summed, so at worst a process whose real parent died is counted; the walk is bounded either way.
    let mut rss: HashMap<u32, u64> = HashMap::new();
    for &pid in ppid.keys() {
        if !in_tree(pid, root, &ppid) {
            continue;
        }
        // SAFETY: plain call; a null handle (no access, process gone) is skipped.
        let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if h.is_null() {
            continue;
        }
        let mut pmc = PROCESS_MEMORY_COUNTERS { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
        // SAFETY: `h` is a live process handle and `pmc` a writable PROCESS_MEMORY_COUNTERS of `cb` bytes.
        if unsafe { K32GetProcessMemoryInfo(h, &mut pmc, pmc.cb) } != 0 {
            rss.insert(pid, pmc.WorkingSetSize as u64);
        }
        // SAFETY: `h` was opened above and is closed once.
        unsafe { CloseHandle(h) };
    }
    tree_sum(root, &ppid, &rss) as f64 / 1048576.0
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub(crate) fn rss_tree_mb(_root: u32) -> f64 {
    0.0
}

/// Free memory in MB: `MemAvailable` on Linux, the available physical memory (GlobalMemoryStatusEx) on Windows.
#[cfg(not(windows))]
pub(crate) fn available_mb() -> Option<f64> {
    let m = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kb = m.lines().find(|l| l.starts_with("MemAvailable:"))?.split_whitespace().nth(1)?.parse::<f64>().ok()?;
    Some(kb / 1024.0)
}

#[cfg(windows)]
pub(crate) fn available_mb() -> Option<f64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: MEMORYSTATUSEX is plain integers, so all zeroes is a valid value
    let mut s: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    s.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: `s` is a live MEMORYSTATUSEX with dwLength set, which GlobalMemoryStatusEx only writes into
    let ok = unsafe { GlobalMemoryStatusEx(&mut s) } != 0;
    ok.then(|| s.ullAvailPhys as f64 / (1024.0 * 1024.0))
}

#[cfg(test)]
mod tests {
    #[test]
    fn own_process_has_resident_memory() {
        if cfg!(any(target_os = "linux", target_os = "macos", windows)) {
            assert!(super::rss_tree_mb(std::process::id()) > 0.0);
        }
    }
}
