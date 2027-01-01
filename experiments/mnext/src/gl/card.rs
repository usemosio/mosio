//! Linux: whether WebGL can be drawn on this machine's graphics card. Nothing is taken on trust: a program of its own
//! (`mnext gl-probe <dir>`) opens the machine's Vulkan driver through ANGLE, looks at what it is and draws a triangle.
//! A driver that crashes or hangs ends that program, not the render, which is then drawn on the processor.
//! What was found is a line of JSON: `card`, `what` (the card's name, or a sentence that says why there is none), `ms`, and
//! without a card `case`: `no-device`, `no-driver`, `no-icd` (an NVIDIA card without its Vulkan file, see nvidia.rs),
//! `no-library` (the file is there and the driver it names is not), `software`, `failed` or `timeout`.
use super::{Driver, Gl, NO_DISPLAY, On, nvidia};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// What was found, for the processes this one starts: `gpu` or `cpu`.
pub const FOUND: &str = "MNEXT_GL_FOUND";
/// A file that the first of several checks makes: it alone tries the card, for all of them.
pub const ONCE: &str = "MNEXT_GL_ONCE";
/// A card that has not drawn by then is not used, whatever is tried until then. (A driver that has to wake the card can
/// take a second or two.)
const LIMIT: Duration = Duration::from_secs(5);

struct Probe { child: Child, since: Instant, limit: Duration }
static RUNNING: Mutex<Option<Probe>> = Mutex::new(None);
static VERDICT: Mutex<Option<Value>> = Mutex::new(None);
static LATER: AtomicBool = AtomicBool::new(false);

/// `MNEXT_GL_DEVICE`: `auto` (also when it is not set), `cpu` or `gpu`.
pub fn mode() -> Result<&'static str, String> {
    match std::env::var("MNEXT_GL_DEVICE").as_deref() {
        Err(_) | Ok("" | "auto") => Ok("auto"),
        Ok("cpu") => Ok("cpu"),
        Ok("gpu") => Ok("gpu"),
        Ok(v) => Err(format!("{v:?} is not a device for WebGL: auto, cpu or gpu")),
    }
}

/// This process draws on the processor and only finds out about the card, meanwhile (`--check`).
pub fn later() { LATER.store(true, Ordering::Relaxed); }
/// The end of that, in a process that goes on to render: what `mnext project` found out, if it was asked.
#[cfg(target_os = "linux")]
pub fn told(found: Option<&str>) {
    LATER.store(false, Ordering::Relaxed);
    *VERDICT.lock().unwrap() = None;
    // SAFETY: no other thread is there
    unsafe {
        for k in [ONCE, nvidia::OWNER] { std::env::remove_var(k); }
        if let Some(f) = found { std::env::set_var(FOUND, f); }
    }
}
/// Before this process begins again: what it was to find out, if it was the one, it finds out then.
#[cfg(target_os = "linux")]
pub fn again() {
    if let Some(once) = std::env::var_os(ONCE).filter(|_| RUNNING.lock().unwrap().is_some()) { let _ = std::fs::remove_file(once); }
}
/// In a copy of this process: a test that is running is not the copy's to wait for.
#[cfg(target_os = "linux")]
pub fn forget() { *RUNNING.lock().unwrap() = None; }

/// What the display is opened on, asked when a page makes its first WebGL context.
pub(super) fn choose(dir: &Path) -> On {
    if super::several() && mode() != Ok("cpu") {
        // what the process that started this one draws on, and nothing else
        match std::env::var(FOUND).as_deref() { Ok("gpu") => return On::CardOnly, Ok(_) => return On::Processor, Err(_) => {} }
    }
    match mode() { Ok("gpu") => return On::Card, Ok("auto") => {} _ => return On::Processor }
    match std::env::var(FOUND).as_deref() { Ok("gpu") => return On::Card, Ok(_) => return On::Processor, Err(_) => {} }
    if std::env::var_os(ONCE).is_some_and(|f| std::fs::File::create_new(f).is_err()) { return On::Processor; }
    start(dir);
    if LATER.load(Ordering::Relaxed) { return On::Processor; }
    let v = verdict().unwrap_or_default();
    let card = v["card"] == true;
    // SAFETY: no other thread is there yet (see `Driver::load`)
    unsafe {
        std::env::set_var(FOUND, if card { "gpu" } else { "cpu" });
        if let Some(icd) = v["icd"].as_str() { std::env::set_var("VK_ICD_FILENAMES", icd); }
    }
    if card { On::Card } else { On::Processor }
}

/// For `mnext gl-info`: what `auto` finds out, asked now; nothing when the device is not `auto`'s to choose.
pub(super) fn ask(dir: &Path) -> Option<Value> {
    if mode() != Ok("auto") || std::env::var_os(FOUND).is_some() { return None; }
    start(dir);
    let v = verdict()?;
    // SAFETY: as in `choose`
    unsafe { std::env::set_var(FOUND, if v["card"] == true { "gpu" } else { "cpu" }) };
    Some(v)
}
/// What was found, for a report: without the temporary file, which is gone when the report is read.
pub fn shown(mut v: Value) -> Value { if let Some(o) = v.as_object_mut() { o.remove("icd"); } v }

/// The device files of graphics cards.
fn devices(root: Option<&Path>) -> Vec<String> {
    let mut all: Vec<String> = ["/dev/nvidiactl", "/dev/dxg", "/dev/kgsl-3d0", "/dev/mali0"].iter().filter(|f| nvidia::at(root, f).exists()).map(|f| f.to_string()).collect();
    let dri = std::fs::read_dir(nvidia::at(root, "/dev/dri")).into_iter().flatten().flatten().map(|f| f.file_name().to_string_lossy().into_owned());
    all.extend(dri.filter(|n| n.starts_with("renderD")).map(|n| format!("/dev/dri/{n}")));
    all
}
/// The driver that the environment names; it is asked in any case.
fn named() -> Option<&'static str> { ["VK_DRIVER_FILES", "VK_ICD_FILENAMES"].into_iter().find(|k| std::env::var_os(k).is_some()) }

fn no(case: &str, why: String, since: Instant) -> Value { json!({ "card": false, "case": case, "what": why, "ms": since.elapsed().as_secs_f64() * 1e3 }) }

/// Starts the test, with the driver of an ICD file when one is given.
fn test(what: &str, dir: &Path, icd: Option<(&Path, &Path)>) -> std::io::Result<Child> {
    let mut c = Command::new(std::env::current_exe()?);
    if let Some((file, library)) = icd { c.env("VK_ICD_FILENAMES", file).env("LD_LIBRARY_PATH", nvidia::beside(library, std::env::var_os("LD_LIBRARY_PATH").as_deref())); }
    let quiet = if std::env::var_os("MNEXT_GL_INFO").is_some() { Stdio::inherit() } else { Stdio::null() };
    c.arg(what).arg(dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(quiet).spawn()
}
fn start(dir: &Path) {
    let since = Instant::now();
    let failed = if named().is_none() && devices(nvidia::root().as_deref()).is_empty() {
        no("no-device", "no graphics card device (/dev/dri/renderD*, /dev/nvidiactl, /dev/dxg, /dev/kgsl-3d0, /dev/mali0)".into(), since)
    } else {
        // (more than one test may be needed with an NVIDIA card: a process of its own makes them, beside what this one draws)
        let (what, limit) = if nvidia::wanted() { ("gl-find", LIMIT + Duration::from_secs(2)) } else { ("gl-probe", LIMIT) };
        match test(what, dir, None) { Ok(child) => { *RUNNING.lock().unwrap() = Some(Probe { child, since, limit }); return } Err(e) => no("failed", format!("the test of the graphics driver did not start: {e}"), since) }
    };
    say(&failed);
    *VERDICT.lock().unwrap() = Some(failed);
}
/// What a test says, once it has ended or the time is up.
fn wait(child: &mut Child, since: Instant, limit: Duration) -> Value {
    loop {
        match child.try_wait() {
            Ok(Some(s)) if s.success() => {
                // (one line, written before it ended; not to the end of the pipe, which a helper of the driver may still hold)
                let mut line = String::new();
                let _ = child.stdout.take().map(|o| BufReader::new(o).read_line(&mut line));
                return serde_json::from_str(&line).unwrap_or_else(|_| no("failed", "the graphics driver failed the test: it said nothing".into(), since));
            }
            Ok(Some(s)) => return no("failed", format!("the graphics driver failed the test ({s})"), since),
            Ok(None) if since.elapsed() < limit => std::thread::sleep(Duration::from_millis(2)),
            // (not waited for: a process stuck inside its driver may not even end when it is killed)
            _ => { let _ = child.kill(); return no("timeout", format!("the graphics driver did not draw within {} s", limit.as_secs()), since); }
        }
    }
}

/// What was found, once the test has ended or its time is up; `None` when nothing asked for WebGL.
pub fn verdict() -> Option<Value> {
    if let Some(mut p) = RUNNING.lock().unwrap().take() {
        let v = wait(&mut p.child, p.since, p.limit);
        say(&v);
        *VERDICT.lock().unwrap() = Some(v);
    }
    VERDICT.lock().unwrap().clone()
}
/// `mnext gl-find <dir>`: the test with an NVIDIA card. When Vulkan does not find it, the test again with an ICD file of
/// our own for each library of the driver there is; when one draws, `icd` is that file and `library` the driver. All of it
/// in the time of one test, and a second more where `ldconfig` hangs.
pub fn find(dir: &Path) -> ! {
    let since = Instant::now();
    let mut v = match test("gl-probe", dir, None) { Ok(mut c) => wait(&mut c, since, LIMIT), Err(e) => no("failed", format!("the test of the graphics driver did not start: {e}"), since) };
    // (a machine can have a driver that draws on the processor and lack the card's)
    if matches!(v["case"].as_str(), Some("no-driver" | "software")) { v = without_icd(dir, since, &v); }
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{v}").and_then(|_| out.flush());
    std::process::exit(0)
}
fn without_icd(dir: &Path, since: Instant, first: &Value) -> Value {
    let mut tried = vec![];
    let libraries = nvidia::libraries();
    if !libraries.is_empty() {
        match nvidia::Temporary::new() {
            Err(e) => tried.push(format!("a temporary ICD file could not be made: {e}")),
            Ok(t) => {
                for l in &libraries {
                    if since.elapsed() >= LIMIT { tried.push(format!("{} was not tried: the time was up", l.display())); break; }
                    let mut v = match t.write(l).and_then(|_| test("gl-probe", dir, Some((&t.file, l)))) { Ok(mut c) => wait(&mut c, since, LIMIT), Err(e) => no("failed", e.to_string(), since) };
                    if v["card"] == true {
                        (v["icd"], v["library"], v["ms"]) = (json!(t.file), json!(l), json!(since.elapsed().as_secs_f64() * 1e3));
                        return v;
                    }
                    let why = if v["case"] == "no-driver" { "it does not start" } else { v["what"].as_str().unwrap_or("?") };
                    tried.push(format!("{} through a temporary ICD file: {why}", l.display()));
                }
                t.remove();
            }
        }
    }
    let icd = nvidia::icd(nvidia::root().as_deref());
    // (a machine that has the driver for computing alone can have its ICD file all the same)
    if let Some(name) = icd.as_deref().filter(|_| libraries.is_empty()).and_then(nvidia::missing) { return no("no-library", no_library(&name), since); }
    let (case, why) = no_icd(icd.as_deref(), &tried, (first["case"] == "software").then(|| first["what"].as_str()).flatten());
    no(case, why, since)
}
fn no_library(name: &str) -> String {
    format!("NVIDIA card found, but its graphics driver ({name}) is not installed here: this machine has only the compute part of the driver (CUDA), so WebGL is drawn on the processor")
}
fn no_icd(file: Option<&Path>, tried: &[String], software: Option<&str>) -> (&'static str, String) {
    let tried = if tried.is_empty() { format!("libEGL_nvidia.so.0 is not in {}", nvidia::places()) } else { format!("tried {}", tried.join("; ")) };
    let also = software.map(|s| format!(" ({s})")).unwrap_or_default();
    match file {
        Some(f) => ("no-driver", format!("NVIDIA card found, but its Vulkan driver ({}) does not start{also}; {tried}. The driver's libraries have to be of the kernel driver's version; in a container, start it with NVIDIA_DRIVER_CAPABILITIES=all", f.display())),
        None => ("no-icd", format!("NVIDIA card found, but no Vulkan driver file (ICD){also}; {tried}. To fix it, install the Vulkan part of the NVIDIA driver, or in a container start it with NVIDIA_DRIVER_CAPABILITIES=all; or name an ICD file in VK_ICD_FILENAMES")),
    }
}
/// With MNEXT_GL_INFO, on stderr.
pub fn say(v: &Value) {
    // (of several checks nobody reads what they say: `mnext project` says it)
    if std::env::var_os("MNEXT_GL_INFO").is_none() || v.is_null() || LATER.load(Ordering::Relaxed) { return; }
    eprintln!("mnext: graphics card: {}{}", v["what"].as_str().unwrap_or("?"), v["library"].as_str().map(|l| format!(" ({l}, through a temporary ICD file)")).unwrap_or_default());
}
/// For the processes of a render on the card that was found: the ICD file made for it, if one was.
pub fn use_found(c: &mut Command, found: &Value) {
    if let (Some(icd), Some(l)) = (found["icd"].as_str(), found["library"].as_str()) {
        c.env("VK_ICD_FILENAMES", icd).env("LD_LIBRARY_PATH", nvidia::beside(Path::new(l), std::env::var_os("LD_LIBRARY_PATH").as_deref()));
    }
}

/// The program that asks the driver: one line of JSON.
pub fn child(dir: &Path) -> ! {
    // SAFETY: plain calls; the alarm ends this process when the one that waits for it is gone, and a crash leaves no core file
    unsafe { libc::alarm(2 * LIMIT.as_secs() as u32); libc::setrlimit(libc::RLIMIT_CORE, &libc::rlimit { rlim_cur: 0, rlim_max: 0 }); }
    let since = Instant::now();
    let v = match draws(dir) { Ok(what) => json!({ "card": true, "what": what, "ms": since.elapsed().as_secs_f64() * 1e3 }), Err((case, why)) => no(case, why, since) };
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{v}").and_then(|_| out.flush());
    // SAFETY: ends here, without what the driver would do on the way out
    unsafe { libc::_exit(0) }
}

/// Drivers that draw on the processor, by what they call themselves.
pub(super) fn software(renderer: &str) -> bool {
    let r = renderer.to_ascii_lowercase();
    ["swiftshader", "llvmpipe", "lavapipe", "softpipe", "swrast", "microsoft basic render"].iter().any(|s| r.contains(s))
}

/// The name of what drew, or which case it is and a sentence.
fn draws(dir: &Path) -> Result<String, (&'static str, String)> {
    let mut d = Driver::open(dir, On::CardOnly).map_err(|e| if e == NO_DISPLAY { ("no-driver", no_driver()) } else { ("failed", e) })?;
    triangle(&mut d).map_err(|e| ("failed", format!("the graphics driver failed the test: {e}")))?;
    // (a driver for the tests: see nvidia.rs)
    if software(&d.renderer) && !nvidia::root().is_some_and(|r| r.join("any-driver").exists()) { return Err(("software", format!("the Vulkan driver draws on the processor: {}", d.renderer))); }
    // Skia draws on the card too, on a page with WebGL: a driver that falls over there does it here
    let _ = d.skia();
    Ok(d.renderer.clone())
}
fn no_driver() -> String {
    // (one that was just made is not the user's)
    match named() {
        Some(k) => format!("the Vulkan driver that {k} names does not start"),
        None => format!("graphics card found ({}), but no Vulkan driver for it starts; install one (Mesa: mesa-vulkan-drivers)", devices(nvidia::root().as_deref()).join(", ")),
    }
}
/// Opens a context as a page would, and draws half a square over a plain colour.
fn triangle(d: &mut Driver) -> Result<(), String> {
    const SIZE: usize = 64;
    let mut g = Gl::new(d, 1, 2, SIZE as i32, SIZE as i32, true, true, false, true, true)?;
    if d.renderer.is_empty() { return Err("it has no name".into()); }
    let f = &d.f;
    let corners: [f32; 6] = [-1.0, -1.0, 1.0, -1.0, -1.0, 1.0];
    // SAFETY: GL calls in the context `Gl::new` left current, with pointers that live through each call
    unsafe {
        let program = (f.CreateProgram)();
        for (kind, src) in [
            (0x8B31, c"#version 300 es\nlayout(location=0) in vec2 p; out vec2 q; void main() { q = p * .5 + .5; gl_Position = vec4(p, 0., 1.); }"),
            (0x8B30, c"#version 300 es\nprecision highp float; in vec2 q; uniform float b; out vec4 c; void main() { c = vec4(q, b, 1.); }"),
        ] {
            let shader = (f.CreateShader)(kind);
            (f.ShaderSource)(shader, 1, &src.as_ptr(), std::ptr::null());
            (f.CompileShader)(shader);
            (f.AttachShader)(program, shader);
        }
        (f.LinkProgram)(program);
        let mut linked = 0;
        (f.GetProgramiv)(program, 0x8B82, &mut linked);
        if linked == 0 { return Err(format!("{}: a shader does not compile", d.renderer)); }
        let mut buffer = 0;
        (f.GenBuffers)(1, &mut buffer);
        (f.BindBuffer)(0x8892, buffer);
        (f.BufferData)(0x8892, std::mem::size_of_val(&corners) as isize, corners.as_ptr().cast(), 0x88E4);
        (f.VertexAttribPointer)(0, 2, 0x1406, 0, 0, std::ptr::null());
        (f.EnableVertexAttribArray)(0);
        (f.Viewport)(0, 0, SIZE as i32, SIZE as i32);
        (f.ClearColor)(0.2, 0.4, 0.8, 1.0);
        (f.Clear)(0x4000);
        (f.UseProgram)(program);
        (f.Uniform1f)((f.GetUniformLocation)(program, c"b".as_ptr()), 0.6);
        (f.DrawArrays)(4, 0, 3);
        let e = (f.GetError)();
        if e != 0 { return Err(format!("{}: error {e:#x} while drawing", d.renderer)); }
    }
    let px = g.pixels(d, true);
    let ramp = |i: usize| ((i as f32 + 0.5) / SIZE as f32 * 255.0).round() as u8;
    for (x, y) in [(4, 4), (40, 8), (8, 40), (24, 24), (60, 60), (40, 50)] {
        let want = if x + y < SIZE { [ramp(x), ramp(y), 153, 255] } else { [51, 102, 204, 255] };
        let got = &px[((SIZE - 1 - y) * SIZE + x) * 4..][..4];
        if want.iter().zip(got).any(|(a, b)| a.abs_diff(*b) > 2) { return Err(format!("{}: drew {got:?} where {want:?} belongs", d.renderer)); }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_nvidia_card_without_its_file_is_said_plainly() {
        let (case, why) = no_icd(None, &[], None);
        assert!(case == "no-icd" && why.starts_with("NVIDIA card found, but no Vulkan driver file (ICD); libEGL_nvidia.so.0 is not in "), "{why}");
        for w in ["ldconfig", "LD_LIBRARY_PATH", "/usr/lib64-nvidia", "VK_ICD_FILENAMES", "NVIDIA_DRIVER_CAPABILITIES=all"] { assert!(why.contains(w), "{w}: {why}"); }
        let (case, why) = no_icd(None, &["/x/libEGL_nvidia.so.0 through a temporary ICD file: it does not start".into()], Some("the Vulkan driver draws on the processor: llvmpipe"));
        assert!(case == "no-icd" && why.contains("(ICD) (the Vulkan driver draws on the processor: llvmpipe); tried /x/libEGL_nvidia.so.0 through"), "{why}");
        // with a file the driver is there, and does not work
        let (case, why) = no_icd(Some(Path::new("/etc/vulkan/icd.d/nvidia_icd.json")), &[], None);
        assert!(case == "no-driver" && why.starts_with("NVIDIA card found, but its Vulkan driver (/etc/vulkan/icd.d/nvidia_icd.json) does not start; "), "{why}");
    }
    #[test]
    fn a_card_for_computing_alone_is_said_plainly() {
        assert!(no_library("libGLX_nvidia.so.0").starts_with("NVIDIA card found, but its graphics driver (libGLX_nvidia.so.0) is not installed here: "));
    }
    #[test]
    fn a_driver_on_the_processor_is_known_by_its_name() {
        assert!(software("ANGLE (Mesa, Vulkan 1.4 (llvmpipe (LLVM 20.1.2, 256 bits)), llvmpipe)") && software("SwiftShader Device (Subzero)"));
        assert!(!software("ANGLE (NVIDIA, Vulkan 1.4 (NVIDIA Tesla T4 (0x00001EB8)), NVIDIA)"));
    }
}
