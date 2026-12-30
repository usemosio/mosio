//! Windows: what this process starts ends with it. A render is several processes (one per scene, one per worker,
//! FFmpeg), and Windows has no process groups to stop together: who stops mnext stops one of them, and the others
//! would draw on to the end. So each mnext is in a job of its own, and what it starts is in it too. Only this process
//! holds the job, and Windows ends whatever is left in one when nothing holds it any more, however this process ended.
//! (On Unix all of them are in the process group mnext was started in, which Ctrl-C and Mosio stop as a whole.)
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// Called once, before anything is started. Where a job cannot be had, only the ending together is lost.
pub(crate) fn end_together() {
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    // (a process that asks to leave the job may: the fallback of `mnext project` can start one meant to stay)
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
    // SAFETY: plain calls with a structure of the kind and size they name. The job's handle is not inherited, and it is
    // never closed here: Windows does that when the process is gone, which is the point
    let ok = unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        !job.is_null()
            && SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32) != 0
            && AssignProcessToJobObject(job, GetCurrentProcess()) != 0
    };
    if !ok { eprintln!("mnext: its workers would outlive it: {}", std::io::Error::last_os_error()); }
}
