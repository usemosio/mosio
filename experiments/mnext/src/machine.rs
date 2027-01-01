//! What this process has used of the processor, and how many cores there are to use.

/// Processor time of all threads of this process so far, in milliseconds.
#[cfg(unix)]
pub(crate) fn cpu_ms() -> f64 {
    // SAFETY: getrusage fills in the zeroed structure it is given
    let u = unsafe { let mut u: libc::rusage = std::mem::zeroed(); libc::getrusage(libc::RUSAGE_SELF, &mut u); u };
    let ms = |t: libc::timeval| t.tv_sec as f64 * 1e3 + t.tv_usec as f64 / 1e3;
    ms(u.ru_utime) + ms(u.ru_stime)
}
#[cfg(windows)]
pub(crate) fn cpu_ms() -> f64 {
    use windows_sys::Win32::{Foundation::FILETIME, System::Threading::{GetCurrentProcess, GetProcessTimes}};
    let mut t = [FILETIME::default(); 4];
    let [made, gone, kernel, user] = &mut t;
    // SAFETY: four structures for the call to fill in
    unsafe { GetProcessTimes(GetCurrentProcess(), made, gone, kernel, user) };
    // (in units of 100 ns)
    t[2..].iter().map(|t| ((t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64) as f64 / 1e4).sum()
}

/// The threads this process has now; 0 where the system does not say (only Linux does here).
pub(crate) fn threads() -> usize {
    if cfg!(target_os = "linux") { std::fs::read_dir("/proc/self/task").map_or(0, |d| d.count()) } else { 0 }
}

/// The cores of the processor, not its hardware threads: two threads that draw on one core are each about as slow as
/// if they took turns. All the threads there are when the system does not say.
pub(crate) fn cores() -> usize {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    physical().filter(|&n| n > 0).map_or(threads, |n| n.min(threads))
}
#[cfg(target_os = "linux")]
fn physical() -> Option<usize> {
    let all = std::fs::read_to_string("/proc/cpuinfo").ok()?;
    let ids = |cpu: &str| { let of = |k: &str| cpu.lines().find(|l| l.starts_with(k)).map(str::to_string); Some((of("physical id")?, of("core id")?)) };
    Some(all.split("\n\n").filter_map(ids).collect::<std::collections::HashSet<_>>().len())
}
#[cfg(target_os = "macos")]
fn physical() -> Option<usize> {
    let (mut n, mut size) = (0i32, size_of::<i32>());
    // SAFETY: the name is a C string and the value has the size named
    let ok = unsafe { libc::sysctlbyname(c"hw.physicalcpu".as_ptr(), (&raw mut n).cast(), &mut size, std::ptr::null_mut(), 0) };
    (ok == 0).then_some(n as usize)
}
#[cfg(windows)]
fn physical() -> Option<usize> {
    use windows_sys::Win32::System::SystemInformation::{GetLogicalProcessorInformation, RelationProcessorCore, SYSTEM_LOGICAL_PROCESSOR_INFORMATION as Info};
    let mut size = 0u32;
    // SAFETY: with no room the call only says how much it wants; then it gets that much
    let all = unsafe {
        GetLogicalProcessorInformation(std::ptr::null_mut(), &mut size);
        let mut all: Vec<Info> = Vec::with_capacity(size as usize / size_of::<Info>());
        if GetLogicalProcessorInformation(all.as_mut_ptr(), &mut size) == 0 { return None; }
        all.set_len(size as usize / size_of::<Info>());
        all
    };
    Some(all.iter().filter(|i| i.Relationship == RelationProcessorCore).count())
}
