//! Linux: an NVIDIA card whose driver is there without the file that tells Vulkan of it (an "ICD": a few lines of JSON
//! that name the driver's library), as in many containers. The library is looked for, and such a file is written for the
//! time of this render. The driver's own file names `libGLX_nvidia.so.0`, which needs X; `libEGL_nvidia.so.0` is the same
//! driver without it (the driver's README, "Listing of Installed Components").
use serde_json::json;
use std::ffi::{CString, OsStr, OsString};
use std::io::Read;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// For the tests: a directory that stands for `/` where devices, libraries and ICD files are looked for. With a file
/// `any-driver` in it a driver that draws on the processor counts as a card.
const ROOT: &str = "MNEXT_GL_ROOT";
/// The process whose end is the end of the render, for one that it starts to find out about the card.
pub const OWNER: &str = "MNEXT_GL_OWNER";
const LIB: &str = "libEGL_nvidia.so.0";
/// Where the library is when the system's own search does not know it.
const DIRS: [&str; 7] = ["/usr/lib64-nvidia", "/usr/lib/x86_64-linux-gnu", "/usr/lib/aarch64-linux-gnu", "/usr/lib/x86_64-linux-gnu/nvidia/current", "/usr/lib64", "/usr/local/nvidia/lib64", "/usr/lib"];
/// Where the Vulkan loader finds ICD files.
const ICDS: [&str; 4] = ["/etc/vulkan/icd.d", "/usr/share/vulkan/icd.d", "/usr/local/etc/vulkan/icd.d", "/usr/local/share/vulkan/icd.d"];

pub fn root() -> Option<PathBuf> { std::env::var_os(ROOT).map(Into::into) }
/// `path`, which is absolute, under the root.
pub fn at(root: Option<&Path>, path: &str) -> PathBuf { match root { Some(r) => r.join(&path[1..]), None => path.into() } }

/// Whether the driver can be looked for: the card is there, and nobody named a driver.
pub fn wanted() -> bool {
    at(root().as_deref(), "/dev/nvidiactl").exists() && ["VK_ICD_FILENAMES", "VK_DRIVER_FILES"].iter().all(|k| std::env::var_os(k).is_none())
}
/// The first ICD file of an NVIDIA driver that the Vulkan loader would find.
pub fn icd(root: Option<&Path>) -> Option<PathBuf> {
    ICDS.iter().filter_map(|d| std::fs::read_dir(at(root, d)).ok()).flat_map(|d| d.flatten()).map(|f| f.path()).find(|f| {
        let name = f.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        name.contains("nvidia") && name.ends_with(".json")
    })
}

/// Every copy there is of the library `name`: in the system's cache of libraries (`cache`, what `ldconfig -p` prints), in
/// the directories of LD_LIBRARY_PATH, and in the usual ones.
pub fn find(name: &str, root: Option<&Path>, cache: &str, path: Option<&OsStr>) -> Vec<PathBuf> {
    let cached = cache.lines().filter(|l| l.split_whitespace().next() == Some(name)).filter_map(|l| Some(PathBuf::from(l.split_once(" => ")?.1.trim())));
    let named = path.into_iter().flat_map(std::env::split_paths).filter(|d| d.is_absolute()).map(|d| d.join(name));
    let (mut found, mut seen) = (vec![], vec![]);
    for f in cached.chain(named).chain(DIRS.iter().map(|d| at(root, d).join(name))) {
        // (one file by several names is one)
        let Ok(real) = f.canonicalize() else { continue };
        if real.is_file() && !seen.contains(&real) { seen.push(real); found.push(f); }
    }
    found
}
/// The copies of the driver's library.
pub fn libraries() -> Vec<PathBuf> { copies(LIB) }
fn copies(name: &str) -> Vec<PathBuf> {
    let root = root();
    let cache = if root.is_some() { String::new() } else { cache() };
    find(name, root.as_deref(), &cache, std::env::var_os("LD_LIBRARY_PATH").as_deref())
}
/// The library that an ICD file names, when it is not on this machine. As the Vulkan loader does: a bare name is looked for
/// like any library, a path is that file, from the directory of the ICD file when it is relative.
pub fn missing(icd: &Path) -> Option<String> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(icd).ok()?).ok()?;
    let name = v["ICD"]["library_path"].as_str().filter(|n| !n.is_empty())?;
    let there = if name.contains('/') { icd.parent()?.join(name).exists() } else { !copies(name).is_empty() };
    (!there).then(|| name.to_string())
}
/// What `ldconfig -p` prints; nothing when it is not there or takes over a second.
fn cache() -> String {
    // (not on the PATH of every user)
    for program in ["ldconfig", "/sbin/ldconfig"] {
        let Ok(mut c) = Command::new(program).arg("-p").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else { continue };
        let (mut out, (tx, rx)) = (c.stdout.take().unwrap(), std::sync::mpsc::channel());
        std::thread::spawn(move || { let mut b = vec![]; let _ = out.read_to_end(&mut b); let _ = tx.send(b); });
        let got = rx.recv_timeout(Duration::from_secs(1));
        if got.is_err() { let _ = c.kill(); }
        let _ = c.wait();
        return String::from_utf8_lossy(&got.unwrap_or_default()).into_owned();
    }
    String::new()
}
/// Where `libraries` looks, for a message.
pub fn places() -> String { format!("the system's library cache (ldconfig -p), LD_LIBRARY_PATH, {}", DIRS.join(", ")) }

/// The ICD file for a library: the fields of NVIDIA's own `nvidia_icd.json`, in the first version of the format, which
/// every loader reads. The Vulkan loader takes from `api_version` only whether it is under 1.1 (then it treats the
/// driver as a Vulkan 1.0 one, which ANGLE does not draw with) and asks the library itself for the version it has. So it
/// says 1.1.0, which is true of any driver that ANGLE can use, and not a newer one that an older driver may not have.
pub fn manifest(library: &Path) -> String {
    json!({ "file_format_version": "1.0.0", "ICD": { "library_path": library.to_string_lossy(), "api_version": "1.1.0" } }).to_string()
}
/// LD_LIBRARY_PATH with the library's directory: the driver's other libraries are beside it, and are looked for by name.
pub fn beside(library: &Path, path: Option<&OsStr>) -> OsString {
    let dir = library.parent().unwrap_or(Path::new("/")).to_path_buf();
    let have: Vec<PathBuf> = path.into_iter().flat_map(std::env::split_paths).collect();
    if have.contains(&dir) { return path.unwrap_or_default().into(); }
    std::env::join_paths(std::iter::once(dir.clone()).chain(have)).unwrap_or(dir.into_os_string())
}

/// The ICD file, in a new directory in the temporary one that only this user can open. It is there as long as the
/// render: a small process (`mnext gl-keep`) waits for the end of the process that the user started, however it ends,
/// and takes the directory away.
pub struct Temporary { dir: PathBuf, pub file: PathBuf }
impl Temporary {
    pub fn new() -> std::io::Result<Temporary> {
        let mut name = CString::new(std::env::temp_dir().join("mnext-icd-XXXXXX").into_os_string().into_vec())?.into_bytes_with_nul();
        // SAFETY: a string of our own that ends in a zero, which mkdtemp fills in
        if unsafe { libc::mkdtemp(name.as_mut_ptr().cast()) }.is_null() { return Err(std::io::Error::last_os_error()); }
        name.pop();
        let dir = std::path::absolute(OsStr::from_bytes(&name))?;
        let made = Temporary { file: dir.join("nvidia_icd.json"), dir };
        let owner = std::env::var(OWNER).ok().and_then(|p| p.parse().ok()).unwrap_or(std::process::id());
        // (in a process group of its own: what stops a render ends the whole group of it)
        let keeper = std::env::current_exe().and_then(|exe| Command::new(exe).arg("gl-keep").arg(owner.to_string()).arg(&made.dir)
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).current_dir("/").process_group(0).spawn());
        if let Err(e) = keeper { made.remove(); return Err(e); }
        Ok(made)
    }
    pub fn write(&self, library: &Path) -> std::io::Result<()> { std::fs::write(&self.file, manifest(library)) }
    pub fn remove(self) { let _ = std::fs::remove_dir_all(&self.dir); }
}
/// `mnext gl-keep <process> <directory>`: takes the directory away when the process has ended.
pub fn keep(owner: i32, dir: &Path) -> ! {
    // SAFETY: plain calls; the descriptor stays open until this process ends. ESRCH: it has ended already
    let fd = unsafe { libc::signal(libc::SIGHUP, libc::SIG_IGN); libc::syscall(libc::SYS_pidfd_open, owner, 0) } as i32;
    let known = fd >= 0;
    let mut gone = !known && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
    // (the directory is not there any more when the driver was of no use)
    while !gone && dir.exists() {
        if known {
            let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
            // SAFETY: one descriptor, which `p` holds
            gone = unsafe { libc::poll(&mut p, 1, 500) } > 0;
        } else {
            // a system without pidfd_open
            std::thread::sleep(Duration::from_millis(200));
            // SAFETY: signal 0 only asks whether the process is there
            gone = unsafe { libc::kill(owner, 0) } != 0;
        }
    }
    let _ = std::fs::remove_dir_all(dir);
    std::process::exit(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mnext-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn library(dir: PathBuf) -> PathBuf { std::fs::create_dir_all(&dir).unwrap(); let f = dir.join(LIB); std::fs::write(&f, dir.to_string_lossy().as_bytes()).unwrap(); f }

    #[test]
    fn the_library_is_found_in_the_cache_the_path_and_the_usual_places_once_each() {
        let d = tree("find");
        assert!(find(LIB, Some(&d), "", None).is_empty());
        let (cached, named, usual) = (library(d.join("cached")), library(d.join("named")), library(d.join("usr/lib64-nvidia")));
        std::fs::create_dir_all(d.join("usr/lib64")).unwrap();
        std::os::unix::fs::symlink(&usual, d.join("usr/lib64").join(LIB)).unwrap();
        let cache = format!("2 libs found in cache `/etc/ld.so.cache'\n\tlibEGL.so.1 (libc6,x86-64) => /x/libEGL.so.1\n\t{LIB} (libc6,x86-64) => {}\n\t{LIB} (libc6) => /gone/{LIB}\n", cached.display());
        let path = std::env::join_paths([Path::new("relative"), named.parent().unwrap(), cached.parent().unwrap()]).unwrap();
        assert_eq!(find(LIB, Some(&d), &cache, Some(&path)), [cached, named, usual]);
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn an_icd_file_of_nvidia_is_told_from_others() {
        let d = tree("icd");
        assert_eq!(icd(Some(&d)), None);
        let dir = d.join("usr/share/vulkan/icd.d");
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["lvp_icd.json", "nvidia_icd.json.off"] { std::fs::write(dir.join(f), "{}").unwrap(); }
        assert_eq!(icd(Some(&d)), None);
        std::fs::write(dir.join("nvidia_icd.x86_64.json"), "{}").unwrap();
        assert_eq!(icd(Some(&d)), Some(dir.join("nvidia_icd.x86_64.json")));
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn a_library_that_an_icd_file_names_and_is_not_there_is_named() {
        let d = tree("missing");
        let icd = d.join("nvidia_icd.json");
        let says = |name: &str| { std::fs::write(&icd, json!({ "ICD": { "library_path": name } }).to_string()).unwrap(); missing(&icd) };
        std::fs::write(d.join("here.so"), "").unwrap();
        for gone in ["libmnext_no_such_driver.so.0", "/no/such/driver.so", "./gone.so"] { assert_eq!(says(gone).as_deref(), Some(gone)); }
        for there in ["./here.so", d.join("here.so").to_str().unwrap()] { assert_eq!(says(there), None, "{there}"); }
        std::fs::write(&icd, "no JSON").unwrap();
        assert_eq!(missing(&icd), None);
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn the_icd_file_has_what_the_loader_needs() {
        let v: serde_json::Value = serde_json::from_str(&manifest(Path::new("/usr/lib64-nvidia/libEGL_nvidia.so.0"))).unwrap();
        assert_eq!(v, json!({ "file_format_version": "1.0.0", "ICD": { "library_path": "/usr/lib64-nvidia/libEGL_nvidia.so.0", "api_version": "1.1.0" } }));
    }
    #[test]
    fn the_libraries_beside_the_driver_are_found_too() {
        let lib = Path::new("/usr/lib64-nvidia/libEGL_nvidia.so.0");
        assert_eq!(beside(lib, None), "/usr/lib64-nvidia");
        assert_eq!(beside(lib, Some(OsStr::new("/a:/b"))), "/usr/lib64-nvidia:/a:/b");
        assert_eq!(beside(lib, Some(OsStr::new("/a:/usr/lib64-nvidia"))), "/a:/usr/lib64-nvidia");
    }
}
