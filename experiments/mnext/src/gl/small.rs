//! A WebGL canvas in a video that is drawn smaller (`--scale`, `--draft`): its drawing buffer is made smaller by the same
//! whole number, and the page does not notice. What a page says in the canvas's own pixels is translated where it draws
//! into the canvas: the viewport and the scissor box, `gl_FragCoord` and `gl_PointSize` (two lines added to the shaders
//! that name them). Framebuffers of the script's own keep the size it gave them.
//!
//! That a picture drawn so small looks like the large one brought down cannot be read off a page (a line or a grain one
//! pixel wide, a texture read without a filter). So `mnext project` has it tried (`--gl-small K:FILE`): the check of a
//! scene draws some frames both ways, compares (src/small.rs) and leaves in FILE which canvases came out alike. That is
//! done after the check has said what it found, so nothing waits for it but a render that comes to draw into a canvas
//! before it is known. The others are drawn whole.
//!
//! A script that reads the canvas back has to see it whole, and what a page drew before the first frame is not in the small
//! buffer, so the first thing drawn there has to be a clear of all of it. Where one of these shows only while rendering,
//! all of the scene is rendered again without small canvases (`Driver::missed`, `join::start_over`).
use super::{Arg, Driver, Gl, Ret, num};
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

/// What the command line says: how many times smaller, and the file that names the canvases.
struct Plan { by: i32, file: String }
/// The canvases that are small, by the number of their context, once that is known.
static NAMED: OnceLock<Vec<u32>> = OnceLock::new();
/// The lock of the check that tries them, which it has until it ends.
static HELD: OnceLock<Option<std::fs::File>> = OnceLock::new();
/// This process renders, and has begun.
static RENDERS: AtomicBool = AtomicBool::new(false);
fn plan() -> Option<&'static Plan> {
    static PLAN: OnceLock<Option<Plan>> = OnceLock::new();
    PLAN.get_or_init(|| {
        let args: Vec<String> = std::env::args().collect();
        let opt = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1));
        // (a render that is made again does without)
        let (k, file) = opt("--gl-small").filter(|_| !crate::workers::straight())?.split_once(':')?;
        Some(Plan { by: k.parse().ok()?, file: file.into() })
    }).as_ref()
}
/// How many times smaller canvases may be here.
pub(crate) fn by() -> Option<i32> { plan().map(|p| p.by) }
/// Whether this check has the lock, and so tries them. (Without it a render could read before the file is written, and
/// another after.)
pub(crate) fn held() -> bool { HELD.get().is_some_and(Option::is_some) }
/// From the check: what came of the trial, for the render.
pub(crate) fn say(tried: &serde_json::Value) {
    let Some(Plan { file, .. }) = plan() else { return };
    let new = format!("{file}.new");
    let _ = std::fs::write(&new, tried.to_string()).and_then(|()| std::fs::rename(&new, file));
}
/// Before the first frame. `looks`: this process is the check, which tries the canvases when it has said what it found,
/// and holds a lock on FILE.lock until it ends. A render does not wait for that: each canvas is made small, if the file
/// names it, at the first thing that is drawn into it or read from it (`named`).
pub(crate) fn settle(gls: &mut HashMap<u32, Gl>, looks: bool) {
    let Some(Plan { file, .. }) = plan() else { return };
    // (what a canvas holds from before the first frame is not there in a buffer of another size)
    for s in gls.values_mut().filter_map(|g| g.small.as_mut()) { (s.early, s.open) = (std::mem::take(&mut s.touched), !looks); }
    if !looks { RENDERS.store(true, SeqCst); return; }
    if gls.is_empty() { return; }
    HELD.get_or_init(|| std::fs::File::create(format!("{file}.lock")).ok().filter(|f| f.lock().is_ok()));
}
/// The canvases that are small in this render. Waits for the check to have tried them: it has the lock until it ends,
/// and where it left no file, none are.
fn named() -> &'static [u32] {
    NAMED.get_or_init(|| {
        let Some(Plan { file, .. }) = plan() else { return vec![] };
        if !std::fs::File::open(format!("{file}.lock")).is_ok_and(|f| f.lock_shared().is_ok()) { return vec![]; }
        let said: serde_json::Value = std::fs::read(file).ok().and_then(|s| serde_json::from_slice(&s).ok()).unwrap_or_default();
        said["canvases"].as_str().unwrap_or("").split(',').filter_map(|c| c.parse().ok()).collect()
    })
}
/// The check has said what it found and goes on to try the canvases: who reads what it says is not to wait for that.
pub(crate) fn told() {
    if plan().is_none() { return; }
    let _ = std::io::Write::flush(&mut std::io::stdout());
    // SAFETY: a name that ends in zero; the file takes the place of the output
    #[cfg(unix)]
    unsafe { let n = libc::open(c"/dev/null".as_ptr(), libc::O_WRONLY); if n >= 0 { libc::dup2(n, 1); libc::close(n); } }
}
/// How many times smaller a draft at `scale` is, if that is a whole number.
pub(crate) fn times(scale: f64) -> Option<i32> {
    let k = (1.0 / scale).round();
    ((2.0..=8.0).contains(&k) && (1.0 / scale - k).abs() < 1e-9).then_some(k as i32)
}

/// What is known of a context whose canvas is small, or may become so.
pub(super) struct Small {
    /// how many times smaller its buffer is now
    pub by: i32,
    /// what the page set, in its own pixels
    viewport: [i32; 4], scissor: [i32; 4],
    /// the framebuffers it draws into and reads from, and the program
    to: u32, from: u32, program: u32,
    /// what was found of each program since it was linked
    programs: HashMap<u32, Program>,
    /// the page's own text of each shader that was added to
    shaders: HashMap<u32, CString>,
    /// the page does what needs the whole canvas
    pub whole: bool,
    /// drawn into since this was last asked
    touched: bool,
    /// drawn into before the first frame; and since it is small nothing has been drawn into it, so that it still lacks that
    early: bool, lost: bool,
    /// in a render: nothing has been drawn into it or read from it yet, and it is not known whether it is a small one
    open: bool,
}
/// A program: where the uniforms are that were added, which of its active ones they are, and what they hold (for a small
/// canvas, or for what has its own size).
struct Program { at: [i32; 2], own: Vec<u32>, small: Option<bool> }
impl Program {
    fn of(f: &super::Fns, program: u32) -> Program {
        let name = NAMES.map(|n| CString::new(n).unwrap());
        let mut all = 0;
        // SAFETY: names that end in zero, one number out
        let at = unsafe { (f.GetProgramiv)(program, 0x8B86, &mut all); [0, 1].map(|i| (f.GetUniformLocation)(program, name[i].as_ptr())) };
        let own = if at == [-1, -1] { vec![] } else { (0..all.max(0) as u32).filter(|i| NAMES.contains(&uniform(f, program, *i).2.as_str())).collect() };
        Program { at, own, small: None }
    }
    /// The number of a uniform, of those the page knows of, among all.
    fn real(&self, i: u32) -> u32 { self.own.iter().fold(i, |i, o| i + (*o <= i) as u32) }
    /// And back.
    fn page(&self, i: u32) -> u32 { if i == u32::MAX { i } else { i - self.own.iter().filter(|o| **o < i).count() as u32 } }
}
/// The size, the type and the name of an active uniform.
fn uniform(f: &super::Fns, program: u32, i: u32) -> (i32, u32, String) {
    let (mut name, mut len, mut size, mut kind) = ([0u8; 512], 0, 0, 0u32);
    // SAFETY: a buffer of 512 bytes and three numbers out
    unsafe { (f.GetActiveUniform)(program, i, 512, &mut len, &mut size, &mut kind, name.as_mut_ptr() as *mut _) };
    (size, kind, String::from_utf8_lossy(&name[..len as usize]).into_owned())
}
impl Small {
    /// For a new context; none where nothing is to be small (a canvas made after the first frame never is).
    pub fn of(w: i32, h: i32) -> Option<Small> {
        if RENDERS.load(SeqCst) { return None; }
        plan()?;
        let all = [0, 0, w.max(1), h.max(1)];
        Some(Small { by: 1, viewport: all, scissor: all, to: 0, from: 0, program: 0, programs: HashMap::new(), shaders: HashMap::new(), whole: false, touched: false, early: false, lost: false, open: false })
    }
    /// How many times smaller the buffer of a canvas of this size is: only where that is a whole number of pixels.
    pub fn times(&self, w: i32, h: i32) -> i32 { if w % self.by == 0 && h % self.by == 0 { self.by } else { 1 } }
}

/// The names of what is added to a shader: page pixels to a pixel drawn, and its inverse.
const NAMES: [&str; 2] = ["mnext_apart", "mnext_near"];

fn word(c: char) -> bool { c.is_alphanumeric() || c == '_' }
/// `text` with the word `name` replaced.
fn replaced(text: &str, name: &str, by: &str) -> String {
    let (mut out, mut at) = (String::with_capacity(text.len() + 64), 0);
    for (i, _) in text.match_indices(name) {
        if text[..i].chars().next_back().is_some_and(word) || text[i + name.len()..].chars().next().is_some_and(word) { continue; }
        out.push_str(&text[at..i]);
        out.push_str(by);
        at = i + name.len();
    }
    out + &text[at..]
}
/// The shader with its pixels translated; none when it has nothing to translate.
fn translated(text: &str, fragment: bool) -> Option<String> {
    if !text.contains(if fragment { "gl_FragCoord" } else { "gl_PointSize" }) { return None; }
    // a declaration can only stand after `#version` and every `#extension`, and not where an #if may leave it out
    let (mut depth, mut open, mut at, mut end) = (0, false, 0, 0);
    for line in text.split_inclusive('\n') {
        end += line.len();
        let l = line.trim_start().strip_prefix('#').unwrap_or("").trim_start();
        if l.starts_with("if") { depth += 1; }
        if l.starts_with("endif") { depth -= 1; }
        open |= l.starts_with("version") || l.starts_with("extension");
        if open && depth == 0 { (at, open) = (end, false); }
    }
    let (head, rest) = text.split_at(at);
    let nl = if head.is_empty() || head.ends_with('\n') { "" } else { "\n" };
    let [apart, near] = NAMES;
    Some(if fragment {
        // the middle of the pixel, in the page's
        format!("{head}{nl}uniform highp float {apart};\n{}", replaced(rest, "gl_FragCoord", &format!("(vec4(gl_FragCoord.xy*{apart},gl_FragCoord.zw))")))
    } else {
        // (whatever way `main` ends)
        format!("{head}{nl}uniform highp float {near};\n{}\nvoid main(){{mnext_main();gl_PointSize*={near};}}\n", replaced(rest, "main", "mnext_main"))
    })
}

impl Gl {
    /// Every call of a context that `Small` is about, before it is made. What it returns, if anything, is the answer.
    pub(super) fn small_call(&mut self, d: &mut Driver, op: &str, a: &[Arg], draws: bool) -> Option<Ret> {
        let n = |i: usize| num(a.get(i));
        let at = |i: usize| n(i) as i64 as u32;
        let s = self.small.as_mut()?;
        // a canvas that is read, or copied into, as it is
        let whole = match op { "readPixels" | "copyTexImage2D" | "copyTexSubImage2D" => s.from == 0, "blitFramebuffer" => s.from == 0 || s.to == 0, _ => false };
        if s.open && (whole || draws && s.to == 0) {
            s.open = false;
            let id = self.id;
            if let (Some(by), true) = (by(), named().contains(&id)) { self.shrink(d, by); }
        }
        let s = self.small.as_mut()?;
        let f = &d.f;
        let list = |v: Vec<i32>| Ret::Str(v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","));
        if whole { s.whole = true; if self.bw != self.w { d.missed = true; } }
        if draws {
            s.touched |= s.to == 0;
            if s.lost && s.to == 0 {
                s.lost = false;
                // SAFETY: each asks for one setting, or four numbers
                let covers = op == "clear" && at(0) & 0x4000 != 0 && unsafe {
                    let mut mask = [0i32; 4];
                    (f.GetIntegerv)(0x0C23, mask.as_mut_ptr());
                    (f.IsEnabled)(0x0C11) == 0 && !mask.contains(&0) && (at(0) & 0x100 != 0 || (f.IsEnabled)(0x0B71) == 0)
                };
                // what was drawn before the first frame is drawn on: that is gone with the whole buffer
                if !covers { s.whole = true; d.missed = true; }
            }
            if op.contains("raw") {
                let small = s.to == 0 && self.bw != self.w;
                let program = s.program;
                let p = s.programs.entry(program).or_insert_with(|| Program::of(f, program));
                if p.small != Some(small) {
                    let by = if small { self.w as f32 / self.bw as f32 } else { 1.0 };
                    // SAFETY: uniforms of the program that is in use
                    for (at, v) in p.at.into_iter().zip([by, 1.0 / by]) { if at >= 0 { unsafe { (f.Uniform1f)(at, v) }; } }
                    p.small = Some(small);
                }
            }
            return None;
        }
        match op {
            "viewport" => { s.viewport = [0, 1, 2, 3].map(|i| at(i) as i32); self.small_boxes(d); return Some(Ret::None); }
            "scissor" => { s.scissor = [0, 1, 2, 3].map(|i| at(i) as i32); self.small_boxes(d); return Some(Ret::None); }
            "getInts" if at(0) == 0x0BA2 => return Some(list(s.viewport.to_vec())),
            "getInts" if at(0) == 0x0C10 => return Some(list(s.scissor.to_vec())),
            "bindFramebuffer" => {
                // FRAMEBUFFER is both
                if at(0) != 0x8CA8 { s.to = at(1); }
                if at(0) != 0x8CA9 { s.from = at(1); }
                // SAFETY: two numbers
                unsafe { (f.BindFramebuffer)(at(0), at(1)) };
                self.small_boxes(d);
                return Some(Ret::None);
            }
            // (a framebuffer that is deleted is no longer bound)
            "delete" if at(0) == 1 && at(1) != 0 => {
                if s.from == at(1) { s.from = 0; }
                if s.to == at(1) {
                    s.to = 0;
                    // SAFETY: two numbers
                    unsafe { (f.BindFramebuffer)(if self.two { 0x8CA9 } else { 0x8D40 }, 0) };
                    self.small_boxes(d);
                }
            }
            "useProgram" => s.program = at(0),
            "linkProgram" => { s.programs.remove(&at(0)); }
            "shaderSource" => {
                s.shaders.remove(&at(0));
                let Some(Arg::Str(text)) = a.get(1) else { return None };
                let mut kind = 0;
                // SAFETY: one number out
                unsafe { (f.GetShaderiv)(at(0), 0x8B4F, &mut kind) };
                let text = text.replace('\0', "");
                let new = CString::new(translated(&text, kind == 0x8B30)?).unwrap();
                // SAFETY: one string that ends in zero
                unsafe { (f.ShaderSource)(at(0), 1, &new.as_ptr(), std::ptr::null()) };
                s.shaders.insert(at(0), CString::new(text).unwrap());
                return Some(Ret::None);
            }
            "compileShader" => {
                let text = s.shaders.get(&at(0))?;
                let mut ok = 0;
                // SAFETY: as above
                unsafe {
                    (f.CompileShader)(at(0));
                    (f.GetShaderiv)(at(0), 0x8B81, &mut ok);
                    if ok == 0 {
                        // not with what was added: as the page wrote it
                        (f.ShaderSource)(at(0), 1, &text.as_ptr(), std::ptr::null());
                        (f.CompileShader)(at(0));
                        s.whole = true;
                        if self.bw != self.w { d.missed = true; }
                    }
                }
                return Some(Ret::None);
            }
            // the uniforms that were added are not the page's: what it is told leaves them out (0x8B86: ACTIVE_UNIFORMS)
            "getProgramParameter" | "getActiveUniform" | "getUniformIndices" | "getActiveUniforms" | "getActiveUniformBlockParameter" if op != "getProgramParameter" || at(1) == 0x8B86 => {
                if s.shaders.is_empty() { return None; }
                let p = s.programs.entry(at(0)).or_insert_with(|| Program::of(f, at(0)));
                if p.own.is_empty() { return None; }
                match op {
                    "getProgramParameter" => {
                        let mut all = 0;
                        // SAFETY: one number out
                        unsafe { (f.GetProgramiv)(at(0), 0x8B86, &mut all) };
                        return Some(Ret::Num((all - p.own.len() as i32) as f64));
                    }
                    "getActiveUniform" => { let (size, kind, name) = uniform(f, at(0), p.real(at(1))); return Some(Ret::Str(format!("{size},{kind},{name}"))); }
                    "getActiveUniforms" => {
                        let of: Vec<u32> = (2..a.len()).map(|i| p.real(at(i))).collect();
                        let mut out = vec![0i32; of.len()];
                        // SAFETY: as many numbers out as in
                        unsafe { (f.GetActiveUniformsiv)(at(0), of.len() as i32, of.as_ptr(), at(1), out.as_mut_ptr()) };
                        return Some(list(out));
                    }
                    // (0x8A43: UNIFORM_BLOCK_ACTIVE_UNIFORM_INDICES)
                    "getActiveUniformBlockParameter" if at(2) != 0x8A43 => {}
                    _ => {
                        // asked as ever, and then translated
                        let held = self.small.take();
                        let all = self.call(d, op, a, &mut |_| None);
                        self.small = held;
                        let (Ret::Str(all), Some(p)) = (all, self.small.as_ref().and_then(|s| s.programs.get(&at(0)))) else { return None };
                        return Some(list(all.split(',').filter_map(|i| i.parse::<i64>().ok()).map(|i| p.page(i as u32) as i32).collect()));
                    }
                }
            }
            _ => {}
        }
        None
    }
    /// The viewport and the scissor box as they are for what is drawn into now.
    pub(super) fn small_boxes(&self, d: &Driver) {
        let Some(s) = &self.small else { return };
        let by = if s.to == 0 { self.w / self.bw } else { 1 };
        // (the edges go to the nearest pixel, so that boxes side by side stay so)
        let at = |v: i32| if by == 1 { v } else { (v as f64 / by as f64).round() as i32 };
        let of = |b: [i32; 4]| [at(b[0]), at(b[1]), at(b[0].saturating_add(b[2])) - at(b[0]), at(b[1].saturating_add(b[3])) - at(b[1])];
        let (v, c) = if by == 1 { (s.viewport, s.scissor) } else { (of(s.viewport), of(s.scissor)) };
        // SAFETY: numbers
        unsafe { (d.f.Viewport)(v[0], v[1], v[2], v[3]); (d.f.Scissor)(c[0], c[1], c[2], c[3]); }
    }

    /// While it is tried: whether the canvas was drawn into since this was last asked.
    pub(crate) fn touched(&mut self) -> bool { self.small.as_mut().is_some_and(|s| std::mem::take(&mut s.touched)) }
    /// Whether the page does what needs the whole canvas.
    pub(crate) fn wants_whole(&self) -> bool { self.small.as_ref().is_none_or(|s| s.whole) }
    /// Makes the canvas small; false if its size does not allow that.
    pub(crate) fn shrink(&mut self, d: &mut Driver, by: i32) -> bool {
        let Some(s) = self.small.as_mut() else { return false };
        s.by = by;
        if s.times(self.w, self.h) != by { s.by = 1; return false; }
        let (w, h) = (self.w, self.h);
        // (so that the buffer is made anew)
        self.w = 0;
        self.resize(d, w, h);
        if let Some(s) = self.small.as_mut() { s.lost = s.early; }
        true
    }
}

/// A picture as what is compared of it: the lightness of each pixel over a middle grey, `by` by `by` of them as one.
pub(crate) struct Look { w: usize, h: usize, light: Vec<f32> }
impl Look {
    /// Of premultiplied RGBA8.
    pub fn of(px: &[u8], w: usize, h: usize, by: usize) -> Look {
        let (sw, sh) = (w / by, h / by);
        let mut light = vec![0f32; sw * sh];
        for y in 0..sh * by { for x in 0..sw * by {
            let p = &px[(y * w + x) * 4..][..4];
            light[y / by * sw + x / by] += p[0] as f32 * 0.299 + p[1] as f32 * 0.587 + p[2] as f32 * 0.114 + (255 - p[3]) as f32 * 0.5;
        } }
        let n = (by * by) as f32;
        light.iter_mut().for_each(|l| *l /= n);
        Look { w: sw, h: sh, light }
    }
    /// How alike two pictures of one size are: the structural similarity (SSIM) of windows of 8 by 8 pixels, 4 apart.
    pub fn like(&self, other: &Look) -> f64 {
        if (self.w, self.h) != (other.w, other.h) { return 0.0; }
        let (mut sum, mut n) = (0.0, 0u32);
        let starts = |l: usize| (0..=l.saturating_sub(8)).step_by(4);
        for y in starts(self.h) { for x in starts(self.w) {
            let (mut a, mut b, mut aa, mut bb, mut ab, mut m) = (0f64, 0f64, 0f64, 0f64, 0f64, 0f64);
            for j in y..(y + 8).min(self.h) { for i in x..(x + 8).min(self.w) {
                let (p, q) = (self.light[j * self.w + i] as f64, other.light[j * self.w + i] as f64);
                a += p; b += q; aa += p * p; bb += q * q; ab += p * q; m += 1.0;
            } }
            (a, b) = (a / m, b / m);
            let (va, vb, c) = (aa / m - a * a, bb / m - b * b, ab / m - a * b);
            sum += (2.0 * a * b + 6.5025) * (2.0 * c + 58.5225) / ((a * a + b * b + 6.5025) * (va + vb + 58.5225));
            n += 1;
        } }
        sum / n.max(1) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::{Look, times, translated};

    #[test]
    fn only_whole_numbers_of_times() {
        assert_eq!([0.5, 0.25, 1.0, 0.4, 2.0].map(times), [Some(2), Some(4), None, None, None]);
        assert_eq!(times(1.0 / 3.0), Some(3));
    }
    #[test]
    fn what_is_added_to_a_shader() {
        assert_eq!(translated("void main(){gl_FragColor=vec4(1.);}", true), None);
        assert_eq!(translated("void main(){gl_Position=vec4(1.);}", false), None);
        let f = translated("#version 300 es\n#ifdef A\n#extension B : enable\n#endif\nprecision mediump float;\nvoid main(){ vec2 p = gl_FragCoord.xy; my_gl_FragCoord; }", true).unwrap();
        assert_eq!(f, "#version 300 es\n#ifdef A\n#extension B : enable\n#endif\nuniform highp float mnext_apart;\nprecision mediump float;\nvoid main(){ vec2 p = (vec4(gl_FragCoord.xy*mnext_apart,gl_FragCoord.zw)).xy; my_gl_FragCoord; }");
        let v = translated("void main(void) { remain(); gl_PointSize = 4.; }", false).unwrap();
        assert_eq!(v, "uniform highp float mnext_near;\nvoid mnext_main(void) { remain(); gl_PointSize = 4.; }\nvoid main(){mnext_main();gl_PointSize*=mnext_near;}\n");
    }
    #[test]
    fn how_alike_pictures_are() {
        let (w, h) = (64, 48);
        let px = |f: &dyn Fn(usize, usize) -> u8| -> Vec<u8> { (0..w * h).flat_map(|i| { let v = f(i % w, i / w); [v, v, v, 255] }).collect() };
        // a slope is the same picture brought down; a grain one pixel wide is not
        let slope = Look::of(&px(&|x, y| (x * 2 + y) as u8), w, h, 2);
        assert!(slope.like(&Look::of(&px(&|x, y| (x * 2 + y) as u8), w, h, 2)) > 0.9999);
        let grain = Look::of(&px(&|x, y| if (x * 7 + y * 13) % 5 < 2 { 200 } else { 20 }), w, h, 2);
        assert!(slope.like(&grain) < 0.5);
        assert_eq!(slope.like(&Look::of(&px(&|_, _| 0), w, h, 4)), 0.0);
    }
}
