//! Linux: whether WebGL can be drawn on this machine's graphics card. Nothing is taken on trust: a program of its own
//! (`mnext gl-probe <dir>`) opens the machine's Vulkan driver through ANGLE, looks at what it is and draws a triangle.
//! A driver that crashes or hangs ends that program, not the render, which is then drawn on the processor.
use super::{Driver, Gl, On};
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
/// A card that has not drawn by then is not used. (A driver that has to wake the card can take a second or two.)
const LIMIT: Duration = Duration::from_secs(5);

struct Probe { child: Child, since: Instant }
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

/// What the display is opened on, asked when a page makes its first WebGL context.
pub(super) fn choose(dir: &Path) -> On {
    match mode() { Ok("gpu") => return On::Card, Ok("auto") => {} _ => return On::Processor }
    match std::env::var(FOUND).as_deref() { Ok("gpu") => return On::Card, Ok(_) => return On::Processor, Err(_) => {} }
    if std::env::var_os(ONCE).is_some_and(|f| std::fs::File::create_new(f).is_err()) { return On::Processor; }
    start(dir);
    if LATER.load(Ordering::Relaxed) { return On::Processor; }
    let card = verdict().is_some_and(|v| v["card"] == true);
    // SAFETY: no other thread is there yet (see `Driver::load`)
    unsafe { std::env::set_var(FOUND, if card { "gpu" } else { "cpu" }) };
    if card { On::Card } else { On::Processor }
}

/// Whether there is anything to ask: a card has a device file. A driver that the environment names is asked in any case.
fn has_device() -> bool {
    ["VK_ICD_FILENAMES", "VK_DRIVER_FILES"].iter().any(|k| std::env::var_os(k).is_some())
        || ["/dev/nvidiactl", "/dev/dxg", "/dev/kgsl-3d0", "/dev/mali0"].iter().any(|f| Path::new(f).exists())
        || std::fs::read_dir("/dev/dri").is_ok_and(|d| d.flatten().any(|f| f.file_name().to_string_lossy().starts_with("renderD")))
}

fn no(why: String, since: Instant) -> Value { json!({ "card": false, "what": why, "ms": since.elapsed().as_secs_f64() * 1e3 }) }

fn start(dir: &Path) {
    let since = Instant::now();
    let failed = if !has_device() { "no graphics device".to_string() } else {
        let quiet = if std::env::var_os("MNEXT_GL_INFO").is_some() { Stdio::inherit() } else { Stdio::null() };
        let own = std::env::current_exe().and_then(|exe| Command::new(exe).arg("gl-probe").arg(dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(quiet).spawn());
        match own { Ok(child) => { *RUNNING.lock().unwrap() = Some(Probe { child, since }); return } Err(e) => format!("the test did not start: {e}") }
    };
    *VERDICT.lock().unwrap() = Some(no(failed, since));
}

/// What the test found, once it has ended or its time is up; `None` when nothing asked for WebGL.
pub fn verdict() -> Option<Value> {
    if let Some(mut p) = RUNNING.lock().unwrap().take() {
        let v = loop {
            match p.child.try_wait() {
                Ok(Some(s)) if s.success() => {
                    // (one line, written before it ended; not to the end of the pipe, which a helper of the driver may still hold)
                    let mut line = String::new();
                    let _ = p.child.stdout.take().map(|o| BufReader::new(o).read_line(&mut line));
                    break serde_json::from_str(&line).unwrap_or_else(|_| no("the test said nothing".into(), p.since));
                }
                Ok(Some(s)) => break no(format!("the driver failed the test ({s})"), p.since),
                Ok(None) if p.since.elapsed() < LIMIT => std::thread::sleep(Duration::from_millis(2)),
                // (not waited for: a process stuck inside its driver may not even end when it is killed)
                _ => { let _ = p.child.kill(); break no(format!("the driver did not draw within {} s", LIMIT.as_secs()), p.since); }
            }
        };
        *VERDICT.lock().unwrap() = Some(v);
    }
    VERDICT.lock().unwrap().clone()
}

/// The program that asks the driver: one line of JSON.
pub fn child(dir: &Path) -> ! {
    // SAFETY: plain calls; the alarm ends this process when the one that waits for it is gone, and a crash leaves no core file
    unsafe { libc::alarm(2 * LIMIT.as_secs() as u32); libc::setrlimit(libc::RLIMIT_CORE, &libc::rlimit { rlim_cur: 0, rlim_max: 0 }); }
    let since = Instant::now();
    let v = match draws(dir) { Ok(what) => json!({ "card": true, "what": what, "ms": since.elapsed().as_secs_f64() * 1e3 }), Err(why) => no(why, since) };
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

/// Opens the driver as a page would, and draws half a square over a plain colour. The name of what drew it.
fn draws(dir: &Path) -> Result<String, String> {
    const SIZE: usize = 64;
    let mut d = Driver::open(dir, On::CardOnly)?;
    let mut g = Gl::new(&mut d, 1, 2, SIZE as i32, SIZE as i32, true, true, false, true, true)?;
    if d.renderer.is_empty() || software(&d.renderer) { return Err(format!("not a graphics card: {}", d.renderer)); }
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
    let px = g.pixels(&mut d, true);
    let ramp = |i: usize| ((i as f32 + 0.5) / SIZE as f32 * 255.0).round() as u8;
    for (x, y) in [(4, 4), (40, 8), (8, 40), (24, 24), (60, 60), (40, 50)] {
        let want = if x + y < SIZE { [ramp(x), ramp(y), 153, 255] } else { [51, 102, 204, 255] };
        let got = &px[((SIZE - 1 - y) * SIZE + x) * 4..][..4];
        if want.iter().zip(got).any(|(a, b)| a.abs_diff(*b) > 2) { return Err(format!("{}: drew {got:?} where {want:?} belongs", d.renderer)); }
    }
    // Skia draws on the card too, on a page with WebGL: a driver that falls over there does it here
    let _ = d.skia();
    Ok(d.renderer.clone())
}
