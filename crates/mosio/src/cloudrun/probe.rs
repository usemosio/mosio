//! What the container sees (CPUs, cgroup limits, /tmp) and the optional check of the output video.

use serde_json::{Value, json};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

fn read(p: &str) -> Option<String> {
    std::fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

pub fn cgroup_peak() -> Option<u64> {
    ["/sys/fs/cgroup/memory.peak", "/sys/fs/cgroup/memory/memory.max_usage_in_bytes"].iter().find_map(|p| read(p)?.parse().ok())
}

/// CPUs this container may use: cgroup v2 `cpu.max`, then v1 CFS quota, else the affinity mask. (Cloud Run gen2 shows
/// the VM's CPUs; the quota is what the instance really gets.)
pub fn cpu_limit() -> u64 {
    if let Some(text) = read("/sys/fs/cgroup/cpu.max") {
        let mut it = text.split_whitespace();
        if let (Some(q), Some(p)) = (it.next(), it.next())
            && let (Ok(q), Ok(p)) = (q.parse::<u64>(), p.parse::<u64>())
            && p > 0
        {
            return q.div_ceil(p).max(1);
        }
    }
    if let (Some(q), Some(p)) = (read("/sys/fs/cgroup/cpu/cpu.cfs_quota_us"), read("/sys/fs/cgroup/cpu/cpu.cfs_period_us"))
        && let (Ok(q), Ok(p)) = (q.parse::<i64>(), p.parse::<i64>())
        && q > 0
        && p > 0
    {
        return (q as u64).div_ceil(p as u64).max(1);
    }
    std::thread::available_parallelism().map(|n| n.get() as u64).unwrap_or(1)
}

/// `(total, used, free)` bytes of the file system holding `path`.
pub fn disk_usage(path: &str) -> Option<(u64, u64, u64)> {
    let c = std::ffi::CString::new(path).ok()?;
    let mut s = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `c` is a valid NUL-terminated path and `s` points to writable storage for one `statvfs`.
    let rc = unsafe { libc::statvfs(c.as_ptr(), s.as_mut_ptr()) };
    if rc != 0 {
        return None;
    }
    // SAFETY: statvfs returned 0, so the struct is initialised.
    let s = unsafe { s.assume_init() };
    let (frsize, blocks) = (s.f_frsize, s.f_blocks);
    Some((blocks * frsize, blocks.saturating_sub(s.f_bfree) * frsize, s.f_bavail * frsize))
}

/// Peak use of /tmp while rendering (on Cloud Run /tmp lives in memory and counts against the instance limit).
pub struct TmpWatch {
    stop: Arc<AtomicBool>,
    peak: Arc<AtomicU64>,
    handle: Option<JoinHandle<()>>,
}

impl TmpWatch {
    pub fn start() -> TmpWatch {
        let (stop, peak) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU64::new(0)));
        let (s, p) = (stop.clone(), peak.clone());
        let handle = std::thread::spawn(move || {
            while !s.load(Ordering::Relaxed) {
                if let Some((_, used, _)) = disk_usage("/tmp") {
                    p.fetch_max(used, Ordering::Relaxed);
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        });
        TmpWatch { stop, peak, handle: Some(handle) }
    }

    pub fn finish(mut self) -> u64 {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        self.peak.load(Ordering::Relaxed)
    }
}

impl Drop for TmpWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn tool_output(cmd: &str, args: &[&str]) -> Option<(bool, String, String)> {
    let o = Command::new(cmd).args(args).output().ok()?;
    Some((o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned()))
}

fn tail(s: &str, n: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    chars[chars.len().saturating_sub(n)..].iter().collect()
}

/// `MOSIO_VERIFY=1`: ffprobe the MP4 (codec, size, fps, frames), decode every frame, and look for single-frame flashes (a
/// frame whose mean luma differs by more than 40 from both neighbours, which are close to each other).
pub fn verify_output(path: &Path) -> Value {
    let p = path.to_string_lossy();
    let show = "stream=codec_name,width,height,avg_frame_rate,nb_read_frames,pix_fmt:format=duration";
    let probe =
        tool_output("ffprobe", &["-v", "error", "-count_frames", "-select_streams", "v:0", "-show_entries", show, "-of", "json", &p]);
    let (_, out, err) = probe.unwrap_or_default();
    let parsed: Option<Value> = serde_json::from_str(&out).ok();
    let info = parsed.as_ref().and_then(|j| {
        let st = j.pointer("/streams/0")?;
        let (num, den) = st["avg_frame_rate"].as_str()?.split_once('/').unwrap_or((st["avg_frame_rate"].as_str()?, "1"));
        let (num, den): (f64, f64) = (num.parse().ok()?, den.parse().ok().filter(|d: &f64| *d != 0.0).unwrap_or(1.0));
        Some(json!({
            "codec": st["codec_name"], "width": st["width"], "height": st["height"], "pix_fmt": st["pix_fmt"],
            "fps": super::ctx::round(num / den, 3), "frames": st["nb_read_frames"].as_str()?.parse::<u64>().ok()?,
            "duration_s": super::ctx::round(j.pointer("/format/duration")?.as_str()?.parse().ok()?, 3),
        }))
    });
    let Some(mut info) = info else {
        return json!({"decodable": false, "probe_error": tail(if err.is_empty() { &out } else { &err }, 300)});
    };
    let vf = "scale=96:-2,signalstats,metadata=print:key=lavfi.signalstats.YAVG:file=-";
    let (ok, dout, derr) = tool_output("ffmpeg", &["-v", "error", "-nostats", "-i", &p, "-vf", vf, "-f", "null", "-"]).unwrap_or_default();
    let y: Vec<f64> = dout.lines().filter_map(|l| l.split_once("YAVG=")?.1.trim().parse().ok()).collect();
    let flashes = (1..y.len().saturating_sub(1))
        .filter(|&i| (y[i] - (y[i - 1] + y[i + 1]) / 2.0).abs() > 40.0 && (y[i - 1] - y[i + 1]).abs() < 15.0)
        .count();
    if let Some(o) = info.as_object_mut() {
        o.insert("decodable".into(), json!(ok && derr.trim().is_empty()));
        o.insert("flash_frames".into(), json!(flashes));
    }
    info
}

fn rd(p: &str) -> String {
    match std::fs::read_to_string(p) {
        Ok(s) => s.trim().chars().take(300).collect(),
        Err(e) => format!("unreadable: {e}"),
    }
}

/// What the container sees. Used to check a Cloud Run configuration.
pub fn info_data() -> Value {
    let mounts = rd("/proc/mounts");
    let (total, used, free) = disk_usage("/tmp").unwrap_or((0, 0, 0));
    let env: serde_json::Map<String, Value> = std::env::vars()
        .filter(|(k, _)| ["K_", "CLOUD_RUN", "MOSIO_"].iter().any(|p| k.starts_with(p)))
        .map(|(k, v)| (k, json!(v)))
        .collect();
    let uname =
        ["ostype", "hostname", "osrelease", "version"].iter().map(|f| rd(&format!("/proc/sys/kernel/{f}"))).collect::<Vec<_>>().join(" ");
    json!({
        "cpu_limit_used": cpu_limit(), "affinity": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
        "cpu.max": rd("/sys/fs/cgroup/cpu.max"), "memory.max": rd("/sys/fs/cgroup/memory.max"), "cgroup": rd("/proc/self/cgroup"),
        "cpu_quota_v1": rd("/sys/fs/cgroup/cpu/cpu.cfs_quota_us"), "cpu_period_v1": rd("/sys/fs/cgroup/cpu/cpu.cfs_period_us"),
        "cpu_shares_v1": rd("/sys/fs/cgroup/cpu/cpu.shares"),
        "meminfo_total_kb": rd("/proc/meminfo").lines().next().unwrap_or(""),
        "tmp_fs": mounts.lines().filter(|l| l.contains(" /tmp ") || l.contains(" / ")).collect::<Vec<_>>(),
        "tmp_disk": {"total": total, "used": used, "free": free}, "uname": uname,
        "max_user_namespaces": rd("/proc/sys/user/max_user_namespaces"),
        // SAFETY: getuid has no preconditions and cannot fail.
        "uid": unsafe { libc::getuid() }, "env": env,
    })
}
