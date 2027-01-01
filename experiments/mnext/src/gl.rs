//! WebGL on ANGLE, the library Chromium itself draws WebGL with (from an ANGLE build: libEGL.so, libGLESv2.so and
//! libvk_swiftshader.so, or on macOS and Windows libEGL and libGLESv2 alone). The page's context (webgl.js) calls `Gl::call` once per WebGL call.
#![allow(non_snake_case)]
pub mod adapter;
pub mod info;
use libloading::Library;
use std::ffi::{c_char, c_void, CStr, CString};

#[cfg(not(any(target_os = "macos", windows)))]
pub mod card;
#[cfg(not(any(target_os = "macos", windows)))]
pub mod nvidia;

pub enum Arg { Num(f64), Str(String), Bytes(*mut u8, usize), Null }
pub enum Ret { None, Num(f64), Str(String) }

/// How the system ends the name of a shared library.
#[cfg(not(any(target_os = "macos", windows)))]
macro_rules! dll { () => { ".so" } }
#[cfg(target_os = "macos")]
macro_rules! dll { () => { ".dylib" } }
#[cfg(windows)]
macro_rules! dll { () => { ".dll" } }

trait FromArg { fn from(a: Option<&Arg>) -> Self; }
fn num(a: Option<&Arg>) -> f64 { match a { Some(Arg::Num(n)) => *n, _ => 0.0 } }
impl FromArg for u32 { fn from(a: Option<&Arg>) -> Self { num(a) as i64 as u32 } }
impl FromArg for i32 { fn from(a: Option<&Arg>) -> Self { num(a) as i64 as i32 } }
impl FromArg for f32 { fn from(a: Option<&Arg>) -> Self { num(a) as f32 } }
impl FromArg for u8 { fn from(a: Option<&Arg>) -> Self { (num(a) != 0.0) as u8 } }
impl FromArg for isize { fn from(a: Option<&Arg>) -> Self { num(a) as isize } }
impl FromArg for *const c_void { fn from(a: Option<&Arg>) -> Self { match a { Some(Arg::Bytes(p, _)) => *p as *const c_void, Some(Arg::Num(n)) => *n as usize as *const c_void, _ => std::ptr::null() } } }

type P = *const c_void;
macro_rules! gl_fns {
    ($( fn $name:ident($($t:ty),*) $(-> $r:ty)?; )*) => {
        struct Fns { $( $name: unsafe extern "C" fn($($t),*) $(-> $r)?, )* }
        impl Fns {
            // SAFETY: the names are GLES entry points with these C signatures
            unsafe fn load(lib: &Library) -> Result<Self, String> { unsafe { Ok(Fns { $( $name: *lib.get(concat!("gl", stringify!($name), "\0").as_bytes()).map_err(|_| concat!("libGLESv2", dll!(), " has no gl", stringify!($name), " (a Chrome download has only stubs of ANGLE; a full ANGLE build is needed)"))?, )* }) } }
        }
    };
}
gl_fns! {
    fn ActiveTexture(u32); fn AttachShader(u32, u32); fn BindAttribLocation(u32, u32, *const c_char); fn BindBuffer(u32, u32); fn BindFramebuffer(u32, u32);
    fn BindRenderbuffer(u32, u32); fn BindTexture(u32, u32); fn BlendColor(f32, f32, f32, f32); fn BlendEquation(u32); fn BlendEquationSeparate(u32, u32);
    fn BlendFunc(u32, u32); fn BlendFuncSeparate(u32, u32, u32, u32); fn BufferData(u32, isize, P, u32); fn BufferSubData(u32, isize, isize, P);
    fn CheckFramebufferStatus(u32) -> u32; fn Clear(u32); fn ClearColor(f32, f32, f32, f32); fn ClearDepthf(f32); fn ClearStencil(i32); fn ColorMask(u8, u8, u8, u8);
    fn CompileShader(u32); fn CopyTexImage2D(u32, i32, u32, i32, i32, i32, i32, i32); fn CopyTexSubImage2D(u32, i32, i32, i32, i32, i32, i32, i32);
    fn CreateProgram() -> u32; fn CreateShader(u32) -> u32; fn CullFace(u32); fn DeleteBuffers(i32, *const u32); fn DeleteFramebuffers(i32, *const u32); fn DeleteProgram(u32);
    fn DeleteRenderbuffers(i32, *const u32); fn DeleteShader(u32); fn DeleteTextures(i32, *const u32); fn DepthFunc(u32); fn DepthMask(u8); fn DepthRangef(f32, f32);
    fn DetachShader(u32, u32); fn Disable(u32); fn DisableVertexAttribArray(u32); fn DrawArrays(u32, i32, i32); fn DrawElements(u32, i32, u32, P); fn Enable(u32);
    fn EnableVertexAttribArray(u32); fn Finish(); fn Flush(); fn FramebufferRenderbuffer(u32, u32, u32, u32); fn FramebufferTexture2D(u32, u32, u32, u32, i32); fn FrontFace(u32);
    fn GenBuffers(i32, *mut u32); fn GenFramebuffers(i32, *mut u32); fn GenRenderbuffers(i32, *mut u32); fn GenTextures(i32, *mut u32); fn GenerateMipmap(u32);
    fn GetActiveAttrib(u32, u32, i32, *mut i32, *mut i32, *mut u32, *mut c_char); fn GetActiveUniform(u32, u32, i32, *mut i32, *mut i32, *mut u32, *mut c_char);
    fn GetAttribLocation(u32, *const c_char) -> i32; fn GetError() -> u32; fn GetFloatv(u32, *mut f32); fn GetIntegerv(u32, *mut i32); fn GetProgramiv(u32, u32, *mut i32);
    fn GetProgramInfoLog(u32, i32, *mut i32, *mut c_char); fn GetShaderiv(u32, u32, *mut i32); fn GetShaderInfoLog(u32, i32, *mut i32, *mut c_char);
    fn GetShaderPrecisionFormat(u32, u32, *mut i32, *mut i32); fn GetString(u32) -> *const c_char; fn GetUniformLocation(u32, *const c_char) -> i32; fn Hint(u32, u32);
    fn IsEnabled(u32) -> u8; fn LineWidth(f32); fn LinkProgram(u32); fn PixelStorei(u32, i32); fn PolygonOffset(f32, f32); fn ReadPixels(i32, i32, i32, i32, u32, u32, *mut c_void);
    fn RenderbufferStorage(u32, u32, i32, i32); fn SampleCoverage(f32, u8); fn Scissor(i32, i32, i32, i32); fn ShaderSource(u32, i32, *const *const c_char, *const i32);
    fn StencilFunc(u32, i32, u32); fn StencilFuncSeparate(u32, u32, i32, u32); fn StencilMask(u32); fn StencilMaskSeparate(u32, u32); fn StencilOp(u32, u32, u32);
    fn StencilOpSeparate(u32, u32, u32, u32); fn TexImage2D(u32, i32, i32, i32, i32, i32, u32, u32, P); fn TexParameterf(u32, u32, f32); fn TexParameteri(u32, u32, i32);
    fn TexSubImage2D(u32, i32, i32, i32, i32, i32, u32, u32, P); fn Uniform1f(i32, f32); fn Uniform2f(i32, f32, f32); fn Uniform3f(i32, f32, f32, f32); fn Uniform4f(i32, f32, f32, f32, f32);
    fn Uniform1i(i32, i32); fn Uniform2i(i32, i32, i32); fn Uniform3i(i32, i32, i32, i32); fn Uniform4i(i32, i32, i32, i32, i32);
    fn Uniform1fv(i32, i32, P); fn Uniform2fv(i32, i32, P); fn Uniform3fv(i32, i32, P); fn Uniform4fv(i32, i32, P); fn Uniform1iv(i32, i32, P); fn Uniform2iv(i32, i32, P);
    fn Uniform3iv(i32, i32, P); fn Uniform4iv(i32, i32, P); fn UniformMatrix2fv(i32, i32, u8, P); fn UniformMatrix3fv(i32, i32, u8, P); fn UniformMatrix4fv(i32, i32, u8, P);
    fn UseProgram(u32); fn ValidateProgram(u32); fn VertexAttrib1f(u32, f32); fn VertexAttrib2f(u32, f32, f32); fn VertexAttrib3f(u32, f32, f32, f32); fn VertexAttrib4f(u32, f32, f32, f32, f32);
    fn VertexAttribPointer(u32, i32, u32, u8, i32, P); fn Viewport(i32, i32, i32, i32);
    fn BindVertexArray(u32); fn GenVertexArrays(i32, *mut u32); fn DeleteVertexArrays(i32, *const u32); fn DrawArraysInstanced(u32, i32, i32, i32);
    fn DrawElementsInstanced(u32, i32, u32, P, i32); fn MultiDrawArraysANGLE(u32, P, P, i32); fn MultiDrawElementsANGLE(u32, P, u32, P, i32);
    fn MultiDrawArraysInstancedANGLE(u32, P, P, P, i32); fn MultiDrawElementsInstancedANGLE(u32, P, u32, P, P, i32); fn VertexAttribDivisor(u32, u32); fn VertexAttribIPointer(u32, i32, u32, i32, P); fn DrawBuffers(i32, P); fn ReadBuffer(u32);
    fn BlitFramebuffer(i32, i32, i32, i32, i32, i32, i32, i32, u32, u32); fn RenderbufferStorageMultisample(u32, i32, u32, i32, i32); fn TexStorage2D(u32, i32, u32, i32, i32);
    fn TexStorage3D(u32, i32, u32, i32, i32, i32); fn TexImage3D(u32, i32, i32, i32, i32, i32, i32, u32, u32, P); fn TexSubImage3D(u32, i32, i32, i32, i32, i32, i32, i32, u32, u32, P);
    fn FramebufferTextureLayer(u32, u32, u32, i32, i32); fn BindBufferBase(u32, u32, u32); fn BindBufferRange(u32, u32, u32, isize, isize);
    fn GetUniformBlockIndex(u32, *const c_char) -> u32; fn UniformBlockBinding(u32, u32, u32); fn GetActiveUniformBlockiv(u32, u32, u32, *mut i32);
    fn GetActiveUniformBlockName(u32, u32, i32, *mut i32, *mut c_char); fn GetUniformIndices(u32, i32, *const *const c_char, *mut u32); fn GetActiveUniformsiv(u32, i32, *const u32, u32, *mut i32);
    fn Uniform1ui(i32, u32); fn Uniform2ui(i32, u32, u32); fn Uniform3ui(i32, u32, u32, u32); fn Uniform4ui(i32, u32, u32, u32, u32);
    fn Uniform1uiv(i32, i32, P); fn Uniform2uiv(i32, i32, P); fn Uniform3uiv(i32, i32, P); fn Uniform4uiv(i32, i32, P);
    fn ClearBufferfv(u32, i32, P); fn ClearBufferiv(u32, i32, P); fn ClearBufferuiv(u32, i32, P); fn ClearBufferfi(u32, i32, f32, i32); fn InvalidateFramebuffer(u32, i32, P);
    fn GenSamplers(i32, *mut u32); fn DeleteSamplers(i32, *const u32); fn BindSampler(u32, u32);
    fn GenTransformFeedbacks(i32, *mut u32); fn DeleteTransformFeedbacks(i32, *const u32); fn BindTransformFeedback(u32, u32); fn BeginTransformFeedback(u32); fn EndTransformFeedback(); fn PauseTransformFeedback(); fn ResumeTransformFeedback();
    fn TransformFeedbackVaryings(u32, i32, *const *const c_char, u32); fn GetTransformFeedbackVarying(u32, u32, i32, *mut i32, *mut i32, *mut u32, *mut c_char);
    fn SamplerParameteri(u32, u32, i32); fn SamplerParameterf(u32, u32, f32);
    fn CopyBufferSubData(u32, u32, isize, isize, isize); fn DrawRangeElements(u32, u32, u32, i32, u32, P); fn GetFramebufferAttachmentParameteriv(u32, u32, u32, *mut i32);
    fn GetInternalformativ(u32, u32, u32, i32, *mut i32); fn GetFragDataLocation(u32, *const c_char) -> i32; fn RequestExtensionANGLE(*const c_char);
}

macro_rules! egl_fns {
    ($( fn $name:ident($($t:ty),*) -> $r:ty; )*) => {
        struct Egl { $( $name: unsafe extern "C" fn($($t),*) -> $r, )* }
        impl Egl {
            // SAFETY: the names are EGL entry points with these C signatures
            unsafe fn load(lib: &Library) -> Result<Self, String> { unsafe { Ok(Egl { $( $name: *lib.get(concat!("egl", stringify!($name), "\0").as_bytes()).map_err(|_| concat!("libEGL", dll!(), " has no egl", stringify!($name), " (a Chrome download has only stubs of ANGLE; a full ANGLE build is needed)"))?, )* }) } }
        }
    };
}
type H = *mut c_void;

/// The displays to ask ANGLE for on this system, in order: what to call it, and what follows EGL_PLATFORM_ANGLE_TYPE_ANGLE
/// in the list (values of ANGLE's eglext_angle.h). Linux has its own way in `load`: Vulkan, on SwiftShader or a card.
#[cfg(target_os = "macos")]
fn displays(_: Option<&adapter::Adapter>) -> Vec<(String, Vec<isize>)> {
    // EGL_PLATFORM_ANGLE_TYPE_METAL_ANGLE: the only one with no choice of device
    vec![("Metal".into(), vec![0x3489])]
}
#[cfg(windows)]
fn displays(card: Option<&adapter::Adapter>) -> Vec<(String, Vec<isize>)> {
    // EGL_PLATFORM_ANGLE_TYPE_D3D11_ANGLE, with EGL_PLATFORM_ANGLE_DEVICE_TYPE_ANGLE: HARDWARE, or D3D_WARP (Windows'
    // own rasterizer on the processor)
    let (hardware, warp) = (vec![0x3208, 0x3209, 0x320A], ("Direct3D 11 on the processor (WARP)".into(), vec![0x3208, 0x3209, 0x320B]));
    // --gl-adapter: that card or none, by EGL_PLATFORM_ANGLE_D3D_LUID_HIGH_ANGLE and _LOW_ANGLE
    if let Some(a) = card { return vec![(format!("Direct3D 11 on {}", a.name), [hardware, vec![0x34A0, a.luid.0 as isize, 0x34A1, a.luid.1 as isize]].concat())]; }
    // MNEXT_GL_DEVICE=cpu: not on the graphics card, whatever there is
    if std::env::var("MNEXT_GL_DEVICE").is_ok_and(|v| v == "cpu") { vec![warp] } else { vec![("Direct3D 11".into(), hardware), warp] }
}
/// The first of `displays` that starts, and whether it is one on a graphics card.
#[cfg(any(target_os = "macos", windows))]
fn open_display(egl: &Egl, dir: &std::path::Path, card: Option<&adapter::Adapter>) -> Result<(H, bool), String> {
    let mut failed = vec![];
    for (name, how) in displays(card) {
        // EGL_PLATFORM_ANGLE_ANGLE; EGL_PLATFORM_ANGLE_TYPE_ANGLE, the rest and EGL_NONE
        let how = [vec![0x3203], how, vec![0x3038]].concat();
        let (mut major, mut minor) = (0, 0);
        // SAFETY: valid attribute lists ending in EGL_NONE; dpy came from EGL
        let dpy = unsafe { (egl.GetPlatformDisplay)(0x3202, std::ptr::null_mut(), how.as_ptr()) };
        // SAFETY: as above
        if !dpy.is_null() && unsafe { (egl.Initialize)(dpy, &mut major, &mut minor) } != 0 {
            eprintln!("mnext: WebGL is drawn with ANGLE on {name} (EGL {major}.{minor}, {})", dir.display());
            return Ok((dpy, !name.contains("WARP")));
        }
        // SAFETY: takes nothing
        failed.push(format!("{name}: {}, EGL error {:#x}", if dpy.is_null() { "no display" } else { "does not start" }, unsafe { (egl.GetError)() }));
    }
    Err(format!("ANGLE: {}", failed.join("; ")))
}

egl_fns! {
    fn GetPlatformDisplay(u32, H, *const isize) -> H; fn Initialize(H, *mut i32, *mut i32) -> u32; fn ChooseConfig(H, *const i32, *mut H, i32, *mut i32) -> u32;
    fn CreatePbufferSurface(H, H, *const i32) -> H; fn DestroySurface(H, H) -> u32; fn BindAPI(u32) -> u32; fn CreateContext(H, H, H, *const i32) -> H;
    fn MakeCurrent(H, H, H, H) -> u32; fn SwapBuffers(H, H) -> u32; fn GetError() -> i32; fn GetProcAddress(*const c_char) -> *const c_void;
}

/// ANGLE on SwiftShader (Linux), Metal (macOS) or Direct3D 11 (Windows), loaded once.
pub struct Driver { egl: Egl, f: Fns, dpy: H, current: u32, /* on the graphics card, not on the processor */ pub gpu: bool, /* what ANGLE says it draws with, once there is a WebGL context */ pub renderer: String, /* the card stopped answering or ran out of memory: what it drew since is not a picture */ pub lost: bool, /* the card asked for */ card: Option<adapter::Adapter>, /* the frame is gone through and not shown: see `Gl::left_out` */ pub skim: bool, /* what was left out was needed */ pub missed: bool, /* the script draws into framebuffers of its own */ pub passes: bool, _libs: (Library, Library) }
/// What a display is opened on. `Card`: the processor when the machine has no driver that starts.
#[cfg(not(any(target_os = "macos", windows)))]
#[derive(PartialEq)]
enum On { Processor, Card, CardOnly }
/// ANGLE found no Vulkan device.
#[cfg(not(any(target_os = "macos", windows)))]
const NO_DISPLAY: &str = "ANGLE: no display";
impl Driver {
    pub fn load(dir: &std::path::Path) -> Result<Self, String> {
        #[cfg(any(target_os = "macos", windows))]
        return Self::open(dir);
        #[cfg(not(any(target_os = "macos", windows)))]
        {
            let on = card::choose(dir);
            let (asked, only) = (on == On::Card, on == On::CardOnly);
            let d = Self::open(dir, on).map_err(|e| if only { format!("the graphics card does not open for this process ({e})") } else { e })?;
            // (the processes this one starts are to draw as it does)
            // SAFETY: as in `open`
            if asked && (!d.gpu || several()) { unsafe { std::env::set_var(card::FOUND, if d.gpu { "gpu" } else { "cpu" }) }; }
            Ok(d)
        }
    }
    fn open(dir: &std::path::Path, #[cfg(not(any(target_os = "macos", windows)))] on: On) -> Result<Self, String> {
        // SAFETY: setting the environment before any other thread exists; the Vulkan loader reads it to find SwiftShader
        // (Linux) on a card: the machine's own Vulkan driver in place of SwiftShader, which is what is used when there is none
        #[cfg(not(any(target_os = "macos", windows)))]
        let mut gpu = on != On::Processor;
        #[cfg(not(any(target_os = "macos", windows)))]
        let icds = std::env::var_os("VK_ICD_FILENAMES");
        // MNEXT_ICD: the description of another Vulkan driver that draws on the processor (Mesa's lavapipe), used in
        // place of SwiftShader when it is there and starts
        #[cfg(not(any(target_os = "macos", windows)))]
        let mut icd = std::env::var_os("MNEXT_ICD").filter(|f| std::path::Path::new(f).is_file());
        // What the system says of a missing library is long and no help, so it is said here. The page is refused with
        // this line: webgl.js reports it, and the checker stops the render.
        #[cfg(any(target_os = "macos", windows))]
        for f in [concat!("libEGL", dll!()), concat!("libGLESv2", dll!())] {
            if !dir.join(f).is_file() { return Err(format!("no {f} in {} (WebGL is drawn with ANGLE's libraries; MNEXT_GL or --gl names their folder; a Chrome or Chromium install has none, ANGLE is inside its own binary)", dir.display())); }
        }
        // SAFETY: ANGLE's libraries from an ANGLE build; loading them runs their initializers
        let (le, lg) = unsafe { (Library::new(dir.join(concat!("libEGL", dll!()))).map_err(|e| e.to_string())?, Library::new(dir.join(concat!("libGLESv2", dll!()))).map_err(|e| e.to_string())?) };
        // SAFETY: see the load functions
        let (egl, f) = unsafe { (Egl::load(&le)?, Fns::load(&lg)?) };
        let card = adapter::chosen()?;
        #[cfg(any(target_os = "macos", windows))]
        let (dpy, gpu) = open_display(&egl, dir, card.as_ref())?;
        #[cfg(not(any(target_os = "macos", windows)))]
        let dpy = loop {
            // (a card draws by itself, and ANGLE compiles its shaders and cleans up on threads, as it does everywhere else)
            // SAFETY: as below
            if gpu && std::env::var_os("MNEXT_GL_THREADS").is_none() { unsafe { std::env::set_var("MNEXT_GL_THREADS", "1") }; }
            // SAFETY: setting the environment before the Vulkan loader reads it to find its driver
            unsafe { if gpu { match &icds { Some(v) => std::env::set_var("VK_ICD_FILENAMES", v), None => std::env::remove_var("VK_ICD_FILENAMES") } } else { /* (which the loader prefers) */ std::env::remove_var("VK_DRIVER_FILES"); std::env::set_var("VK_ICD_FILENAMES", icd.clone().unwrap_or_else(|| dir.join("vk_swiftshader_icd.json").into())) } };
            // EGL_PLATFORM_ANGLE_ANGLE; type: Vulkan; device type: SwiftShader, as Chromium's software WebGL
            let how: [isize; 5] = if gpu || icd.is_some() { [0x3203, 0x3450, 0x3038, 0, 0] } else { [0x3203, 0x3450, 0x3209, 0x3487, 0x3038] };
            // SAFETY: valid attribute list ending in EGL_NONE
            let dpy = unsafe { (egl.GetPlatformDisplay)(0x3202, std::ptr::null_mut(), how.as_ptr()) };
            // SAFETY: dpy came from EGL
            if !dpy.is_null() && unsafe { (egl.Initialize)(dpy, std::ptr::null_mut(), std::ptr::null_mut()) } != 0 { break dpy; }
            if !gpu && icd.take().is_some() { eprintln!("mnext: the driver of MNEXT_ICD does not start; drawing with SwiftShader"); continue; }
            if !gpu || on == On::CardOnly { return Err(NO_DISPLAY.into()); }
            eprintln!("mnext: no graphics card to draw with; drawing on the processor");
            gpu = false;
        };
        Ok(Driver { egl, f, dpy, current: 0, gpu, renderer: String::new(), lost: false, card, skim: false, missed: false, passes: false, _libs: (le, lg) })
    }
}

impl Driver {
    /// For a report: what draws in one word, and the name ANGLE gives it (empty before there is a WebGL context).
    pub fn drew(&self) -> (&str, &str) {
        let r = self.renderer.as_str();
        (if self.gpu { "gpu" } else if r.contains("llvmpipe") { "lavapipe" } else if r.is_empty() || r.contains("SwiftShader") { "swiftshader" } else { r }, r)
    }
}
/// MNEXT_GL_CARD_WORKERS=1, an experiment on Linux: `--workers auto` may start several processes on a card, they take pieces that
/// are compared where they meet, as on the processor, and each draws on the card or fails. (Without it a worker that cannot
/// open the card draws on the processor, and the video is of both.)
pub fn several() -> bool { cfg!(target_os = "linux") && std::env::var("MNEXT_GL_CARD_WORKERS").is_ok_and(|v| v == "1") }
/// Where ANGLE's libraries are: `--gl`, `MNEXT_GL`, or `gl` beside this program.
pub fn dir(asked: Option<String>) -> std::path::PathBuf {
    asked.or(std::env::var("MNEXT_GL").ok()).map(Into::into).unwrap_or_else(|| std::env::current_exe().unwrap().parent().unwrap().join("gl"))
}
/// Puts what drew WebGL into a report: `webgl` and, when a page used it, `webgl_renderer`. A process that drew none
/// itself (`drew`) leaves what its workers said.
pub fn report(stats: &mut serde_json::Value, drew: Option<(&str, &str)>) {
    match drew {
        Some((_, "")) | None if stats["webgl_renderer"].is_string() => {}
        Some((what, name)) => { stats["webgl"] = what.into(); if !name.is_empty() { stats["webgl_renderer"] = name.into(); } }
        None => stats["webgl"] = "none".into(),
    }
}

/// A context of its own for Skia to draw the page with: plain GLES 3, not a WebGL one.
pub struct SkiaGl { pub ctx: skia_safe::gpu::DirectContext, egl: H, surf: H }
impl Driver {
    /// macOS: the Skia that is linked there draws on the card through Metal only, not through ANGLE.
    #[cfg(target_os = "macos")]
    pub fn skia(&mut self) -> Result<SkiaGl, String> { Err("Skia does not draw through ANGLE on macOS".into()) }
    #[cfg(not(target_os = "macos"))]
    pub fn skia(&mut self) -> Result<SkiaGl, String> {
        let want = [0x3033, 0x0001, 0x3024, 8, 0x3023, 8, 0x3022, 8, 0x3021, 8, 0x3040, 0x0040, 0x3038];
        let (mut cfg, mut n): (H, i32) = (std::ptr::null_mut(), 0);
        // SAFETY: EGL calls with a valid display and EGL_NONE-terminated lists
        unsafe {
            (self.egl.ChooseConfig)(self.dpy, want.as_ptr(), &mut cfg, 1, &mut n);
            if n == 0 { return Err("ANGLE: no config for Skia".into()); }
            (self.egl.BindAPI)(0x30A0);
            let egl = (self.egl.CreateContext)(self.dpy, cfg, std::ptr::null_mut(), [0x3098, 3, 0x30FB, 0, 0x3038].as_ptr());
            if egl.is_null() { return Err(format!("ANGLE: no context for Skia (EGL error {:#x})", (self.egl.GetError)())); }
            let surf = (self.egl.CreatePbufferSurface)(self.dpy, cfg, [0x3057, 1, 0x3056, 1, 0x3038].as_ptr());
            (self.egl.MakeCurrent)(self.dpy, surf, surf, egl);
            self.current = u32::MAX;
            let get = self.egl.GetProcAddress;
            #[cfg_attr(windows, allow(unused_mut))]
            let mut iface = skia_safe::gpu::gl::Interface::new_load_with(|name| { let c = CString::new(name).unwrap(); get(c.as_ptr()) }).ok_or("Skia: no GL interface")?;
            // Blend modes of a card's own (mix-blend-mode): with Mesa's lavapipe what is drawn with one is not there at
            // all, though the driver says it has them. Without this Skia blends in its shaders, the same on every driver.
            #[cfg(target_os = "linux")]
            for e in ["GL_KHR_blend_equation_advanced", "GL_KHR_blend_equation_advanced_coherent"] { iface.extensions_mut().remove(e); }
            let ctx = skia_safe::gpu::direct_contexts::make_gl(iface, None).ok_or("Skia: no GL context")?;
            if std::env::var("MNEXT_GL_INFO").is_ok() { let p = (self.f.GetString)(0x1F01); if !p.is_null() { eprintln!("skia renderer: {}", CStr::from_ptr(p).to_string_lossy()); } }
            Ok(SkiaGl { ctx, egl, surf })
        }
    }
    /// Makes Skia's context the current one; WebGL contexts take it back when they are called.
    pub fn use_skia(&mut self, s: &SkiaGl) {
        if self.current != u32::MAX {
            // SAFETY: valid handles
            unsafe { (self.egl.MakeCurrent)(self.dpy, s.surf, s.surf, s.egl) };
            self.current = u32::MAX;
        }
    }
}

pub struct Gl { ctx: H, surf: H, cfg: H, pub w: i32, pub h: i32, alpha: bool, premul: bool, flip_y: bool, premul_upload: bool, pub dirty: bool, pub id: u32, two: bool, /* the buffers that drawings are missing from, as the bits of `clear` */ gone: u32 }

/// The buffers of a canvas, as `clear` names them.
const COLORS: u32 = 0x4000;
const DEPTHS: u32 = 0x100;
const STENCILS: u32 = 0x400;

impl Gl {
    /// `version` 1 or 2 (WebGL 1 is GLES 2, WebGL 2 is GLES 3), in ANGLE's WebGL compatibility mode.
    pub fn new(d: &mut Driver, id: u32, version: u32, w: i32, h: i32, alpha: bool, depth: bool, stencil: bool, antialias: bool, premul: bool) -> Result<Self, String> {
        let attribs = |samples: i32| [0x3033, 0x0001, 0x3024, 8, 0x3023, 8, 0x3022, 8, 0x3021, 8, 0x3025, if depth { 24 } else { 0 }, 0x3026, if stencil || depth { 8 } else { 0 },
            0x3040, if version == 2 { 0x0040 } else { 0x0004 }, 0x3032, (samples > 0) as i32, 0x3031, samples, 0x3038];
        let mut cfg: H = std::ptr::null_mut();
        let mut n = 0;
        for samples in if antialias { vec![4, 0] } else { vec![0] } {
            // SAFETY: attribute list ends in EGL_NONE; one config slot
            unsafe { (d.egl.ChooseConfig)(d.dpy, attribs(samples).as_ptr(), &mut cfg, 1, &mut n) };
            if n > 0 { break; }
        }
        if n == 0 { return Err("ANGLE: no config".into()); }
        // SAFETY: plain EGL calls with valid handles and EGL_NONE-terminated lists
        unsafe {
            (d.egl.BindAPI)(0x30A0);
            // major version, minor 0, EGL_CONTEXT_WEBGL_COMPATIBILITY_ANGLE, EGL_ROBUST_RESOURCE_INITIALIZATION_ANGLE
            // (a texture or renderbuffer made without data is all zeros, as WebGL says, not what the memory held)
            let ctx = (d.egl.CreateContext)(d.dpy, cfg, std::ptr::null_mut(), [0x3098, if version == 2 { 3 } else { 2 }, 0x30FB, 0, 0x33AC, 1, 0x3453, 1, 0x3038].as_ptr());
            if ctx.is_null() { return Err(format!("ANGLE: no context (EGL error {:#x})", (d.egl.GetError)())); }
            let mut g = Gl { ctx, surf: std::ptr::null_mut(), cfg, w: 0, h: 0, alpha, premul, flip_y: false, premul_upload: false, dirty: true, id, two: version == 2, gone: 0 };
            g.resize(d, w, h);
            if d.renderer.is_empty() {
                (d.egl.MakeCurrent)(d.dpy, g.surf, g.surf, g.ctx); d.current = id;
                let p = (d.f.GetString)(0x1F01);
                if !p.is_null() { d.renderer = CStr::from_ptr(p).to_string_lossy().into_owned(); }
                // Windows without a graphics card gives its rasterizer on the processor as the "hardware"
                if cfg!(windows) && d.renderer.contains("Microsoft Basic Render") { d.gpu = false; }
                // (ANGLE takes its default for a card it does not find)
                if let Some(a) = d.card.as_ref().filter(|a| !adapter::is(a, &d.renderer)) { return Err(format!("ANGLE draws on {} and not on {}, which was asked for", std::mem::take(&mut d.renderer), a.name)); }
                if std::env::var("MNEXT_GL_INFO").is_ok() {
                    eprintln!("gl renderer: {}", d.renderer);
                    let v = (d.f.GetString)(0x1F02);
                    if cfg!(any(target_os = "macos", windows)) && !v.is_null() { eprintln!("gl version: {}", CStr::from_ptr(v).to_string_lossy()); }
                }
            }
            Ok(g)
        }
    }
    pub fn resize(&mut self, d: &mut Driver, w: i32, h: i32) {
        let (w, h) = (w.max(1), h.max(1));
        if (w, h) == (self.w, self.h) && !self.surf.is_null() { return; }
        // SAFETY: valid display, config and context
        unsafe {
            // a new drawing buffer is all zeros too (EGL_ROBUST_RESOURCE_INITIALIZATION_ANGLE)
            let mut surf = (d.egl.CreatePbufferSurface)(d.dpy, self.cfg, [0x3057, w, 0x3056, h, 0x3453, 1, 0x3038].as_ptr());
            if surf.is_null() { surf = (d.egl.CreatePbufferSurface)(d.dpy, self.cfg, [0x3057, w, 0x3056, h, 0x3038].as_ptr()); }
            (d.egl.MakeCurrent)(d.dpy, surf, surf, self.ctx);
            // On Metal ANGLE makes the buffer's textures late, and crashes (SurfaceMtl::initializeContents) when the first
            // thing done with a buffer that starts as zeros is a clear. A swap, which does nothing else here, makes them.
            if cfg!(target_os = "macos") { (d.egl.SwapBuffers)(d.dpy, surf); }
            if !self.surf.is_null() { (d.egl.DestroySurface)(d.dpy, self.surf); }
            self.surf = surf;
        }
        (self.w, self.h) = (w, h);
        self.gone = 0;
        d.current = self.id;
    }
    fn make_current(&self, d: &mut Driver) {
        if d.current != self.id {
            // SAFETY: valid handles
            unsafe { (d.egl.MakeCurrent)(d.dpy, self.surf, self.surf, self.ctx) };
            d.current = self.id;
        }
    }

    /// Whether a call that draws (or reads what was drawn) is not to be made, because the frame is only gone through
    /// (`Driver::skim`) and this would only draw into the canvas itself. That is where the time of most WebGL pages goes,
    /// and the next frame nearly always draws all of the canvas again. Drawings into the script's own framebuffers and
    /// buffers are made, since later frames go on from them.
    /// What the canvas then lacks is in `gone` until a `clear` of all of it. If its colours are seen before that, they
    /// have to be found the same as another worker's (`Pieces::seam`). Noted here in `Driver::missed` is what no
    /// comparison shows: a script that reads such a canvas, and a drawing tested against depths or stencils it lacks.
    fn left_out(&mut self, d: &mut Driver, op: &str, draws: bool, mask: u32) -> bool {
        // SAFETY: each asks for one number, or four at most
        let get = |name: u32| { let mut x = [0i32; 4]; unsafe { (d.f.GetIntegerv)(name, x.as_mut_ptr()) }; x };
        let to = get(0x8CA6)[0];
        let from = if self.two { get(0x8CAA)[0] } else { to };
        if self.gone & COLORS != 0 && from == 0 && (!draws || op == "blitFramebuffer") { d.missed = true; }
        if !draws || to != 0 { return false; }
        // (nothing but a blit gets to a canvas while drawings are discarded, a clear neither)
        // SAFETY: asks for one setting
        if self.two && op != "blitFramebuffer" && unsafe { (d.f.IsEnabled)(0x8C89) } != 0 { return false; }
        if d.skim {
            // (transform feedback writes into the script's buffers)
            if self.two && get(0x8E24)[0] != 0 { return false; }
            self.gone = COLORS | DEPTHS | STENCILS;
            return true;
        }
        if op == "clear" {
            if get(0x0C11)[0] == 0 {
                if !get(0x0C23).contains(&0) { self.gone &= !(mask & COLORS); }
                if get(0x0B72)[0] != 0 { self.gone &= !(mask & DEPTHS); }
                if get(0x0B98)[0] & 0xFF == 0xFF { self.gone &= !(mask & STENCILS); }
            }
        } else if (self.gone & DEPTHS != 0 && get(0x0B71)[0] != 0) || (self.gone & STENCILS != 0 && get(0x0B90)[0] != 0) {
            d.missed = true;
        }
        false
    }
    /// Whether drawings are missing from the colours of the canvas, as far as this worker can tell.
    pub fn lacks(&self) -> bool { self.gone & COLORS != 0 }

    /// Whether the drawing buffer holds colours multiplied by their alpha.
    pub fn premultiplied(&self) -> bool { self.alpha && self.premul }
    /// The drawing buffer as RGBA8, top row first: unpremultiplied, or with `raw` as it is (see `premultiplied`).
    pub fn pixels(&mut self, d: &mut Driver, raw: bool) -> Vec<u8> {
        self.make_current(d);
        let (w, h) = (self.w as usize, self.h as usize);
        let mut buf = vec![0u8; w * h * 4];
        let f = &d.f;
        // SAFETY: reads w*h RGBA8 pixels into a buffer of that size, with the bindings and pack state it needs put back after
        unsafe {
            let (mut read_fb, mut pack_buf, mut align, mut row_len) = (0, 0, 4, 0);
            (f.GetIntegerv)(0x8CAA, &mut read_fb); (f.GetIntegerv)(0x88ED, &mut pack_buf); (f.GetIntegerv)(0x0D05, &mut align); (f.GetIntegerv)(0x0D02, &mut row_len);
            // GL_OUT_OF_MEMORY: with several processes on a card each has less, and what did not fit is missing in the picture
            let full = d.gpu && several();
            loop { match (f.GetError)() { 0 => break, 0x0505 if full => d.lost = true, _ => {} } }
            (f.BindFramebuffer)(0x8CA8, 0); (f.BindBuffer)(0x88EB, 0); (f.PixelStorei)(0x0D05, 1); (f.PixelStorei)(0x0D02, 0);
            (f.ReadPixels)(0, 0, w as i32, h as i32, 0x1908, 0x1401, buf.as_mut_ptr() as *mut c_void);
            (f.BindFramebuffer)(0x8CA8, read_fb as u32); (f.BindBuffer)(0x88EB, pack_buf as u32); (f.PixelStorei)(0x0D05, align); (f.PixelStorei)(0x0D02, row_len);
            // GL_CONTEXT_LOST
            loop { match (f.GetError)() { 0 => break, 0x0507 => { d.lost = true; break } 0x0505 if full => d.lost = true, _ => {} } }
        }
        let mut out = vec![0u8; w * h * 4];
        for y in 0..h { out[y * w * 4..(y + 1) * w * 4].copy_from_slice(&buf[(h - 1 - y) * w * 4..(h - y) * w * 4]); }
        for px in out.chunks_exact_mut(4) {
            if !self.alpha { px[3] = 255; } else if !raw && self.premul && px[3] != 0 && px[3] != 255 {
                let a = px[3] as u32;
                for c in &mut px[..3] { *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8; }
            }
        }
        out
    }

    /// One WebGL call. `canvas` gives the pixels (unpremultiplied RGBA8, top row first) of a 2D canvas used as a texture source.
    pub fn call(&mut self, d: &mut Driver, op: &str, a: &[Arg], canvas: &mut dyn FnMut(u32) -> Option<(i32, i32, Vec<u8>)>) -> Ret {
        self.make_current(d);
        let draws = matches!(op, "clear" | "drawArrays" | "drawElements" | "drawArraysInstanced" | "drawElementsInstanced" | "drawRangeElements" | "multiDrawArrays" | "multiDrawElements" | "multiDrawArraysInstanced" | "multiDrawElementsInstanced" | "blitFramebuffer" | "clearBufferfv" | "clearBufferiv" | "clearBufferuiv" | "clearBufferfi");
        if (d.skim || self.gone != 0) && (draws || matches!(op, "readPixels" | "copyTexImage2D" | "copyTexSubImage2D")) && self.left_out(d, op, draws, num(a.first()) as u32) { return Ret::None; }
        self.dirty |= draws;
        d.passes |= op == "bindFramebuffer" && num(a.get(1)) != 0.0;
        let f = &d.f;
        let n = |i: usize| num(a.get(i));
        let s = |i: usize| match a.get(i) { Some(Arg::Str(s)) => CString::new(s.replace('\0', "")).unwrap(), _ => CString::default() };
        let bytes = |i: usize| match a.get(i) { Some(Arg::Bytes(p, l)) => (*p, *l), _ => (std::ptr::null_mut(), 0) };
        let list = |i: usize| bytes(i).0 as P;
        let offsets = |i: usize| -> Vec<usize> { let (p, l) = bytes(i); if p.is_null() { return vec![]; }
            // SAFETY: the page's Int32Array, alive for the call
            unsafe { std::slice::from_raw_parts(p as *const i32, l / 4) }.iter().map(|&v| v as usize).collect() };
        macro_rules! plain { ($($name:literal => $func:ident($($t:ty),*);)* else $rest:expr) => { match op {
            // SAFETY: arguments are numbers and pointers into arrays the page passed; ANGLE validates them as WebGL
            $( $name => { let mut it = a.iter(); unsafe { (f.$func)($( <$t as FromArg>::from(it.next()) ),*) }; Ret::None } )*
            _ => $rest,
        } } }
        // SAFETY (for the blocks below): out-pointers are locals of the right size; strings are NUL-terminated
        plain! {
            "activeTexture" => ActiveTexture(u32); "attachShader" => AttachShader(u32, u32); "bindBuffer" => BindBuffer(u32, u32); "bindFramebuffer" => BindFramebuffer(u32, u32);
            "bindRenderbuffer" => BindRenderbuffer(u32, u32); "bindTexture" => BindTexture(u32, u32); "blendColor" => BlendColor(f32, f32, f32, f32); "blendEquation" => BlendEquation(u32);
            "blendEquationSeparate" => BlendEquationSeparate(u32, u32); "blendFunc" => BlendFunc(u32, u32); "blendFuncSeparate" => BlendFuncSeparate(u32, u32, u32, u32);
            "clear" => Clear(u32); "clearColor" => ClearColor(f32, f32, f32, f32); "clearDepth" => ClearDepthf(f32); "clearStencil" => ClearStencil(i32); "colorMask" => ColorMask(u8, u8, u8, u8);
            "compileShader" => CompileShader(u32); "copyTexImage2D" => CopyTexImage2D(u32, i32, u32, i32, i32, i32, i32, i32); "copyTexSubImage2D" => CopyTexSubImage2D(u32, i32, i32, i32, i32, i32, i32, i32);
            "cullFace" => CullFace(u32); "deleteProgram" => DeleteProgram(u32); "deleteShader" => DeleteShader(u32); "depthFunc" => DepthFunc(u32); "depthMask" => DepthMask(u8);
            "depthRange" => DepthRangef(f32, f32); "detachShader" => DetachShader(u32, u32); "disable" => Disable(u32); "disableVertexAttribArray" => DisableVertexAttribArray(u32);
            "drawArrays" => DrawArrays(u32, i32, i32); "drawElements" => DrawElements(u32, i32, u32, P); "enable" => Enable(u32); "enableVertexAttribArray" => EnableVertexAttribArray(u32);
            "finish" => Finish(); "flush" => Flush(); "framebufferRenderbuffer" => FramebufferRenderbuffer(u32, u32, u32, u32); "framebufferTexture2D" => FramebufferTexture2D(u32, u32, u32, u32, i32);
            "frontFace" => FrontFace(u32); "generateMipmap" => GenerateMipmap(u32); "hint" => Hint(u32, u32); "lineWidth" => LineWidth(f32); "linkProgram" => LinkProgram(u32);
            "polygonOffset" => PolygonOffset(f32, f32); "renderbufferStorage" => RenderbufferStorage(u32, u32, i32, i32); "sampleCoverage" => SampleCoverage(f32, u8); "scissor" => Scissor(i32, i32, i32, i32);
            "stencilFunc" => StencilFunc(u32, i32, u32); "stencilFuncSeparate" => StencilFuncSeparate(u32, u32, i32, u32); "stencilMask" => StencilMask(u32); "stencilMaskSeparate" => StencilMaskSeparate(u32, u32);
            "stencilOp" => StencilOp(u32, u32, u32); "stencilOpSeparate" => StencilOpSeparate(u32, u32, u32, u32); "texParameterf" => TexParameterf(u32, u32, f32); "texParameteri" => TexParameteri(u32, u32, i32);
            "uniform1f" => Uniform1f(i32, f32); "uniform2f" => Uniform2f(i32, f32, f32); "uniform3f" => Uniform3f(i32, f32, f32, f32); "uniform4f" => Uniform4f(i32, f32, f32, f32, f32);
            "uniform1i" => Uniform1i(i32, i32); "uniform2i" => Uniform2i(i32, i32, i32); "uniform3i" => Uniform3i(i32, i32, i32, i32); "uniform4i" => Uniform4i(i32, i32, i32, i32, i32);
            "uniform1ui" => Uniform1ui(i32, u32); "uniform2ui" => Uniform2ui(i32, u32, u32); "uniform3ui" => Uniform3ui(i32, u32, u32, u32); "uniform4ui" => Uniform4ui(i32, u32, u32, u32, u32);
            "uniform1fv" => Uniform1fv(i32, i32, P); "uniform2fv" => Uniform2fv(i32, i32, P); "uniform3fv" => Uniform3fv(i32, i32, P); "uniform4fv" => Uniform4fv(i32, i32, P);
            "uniform1iv" => Uniform1iv(i32, i32, P); "uniform2iv" => Uniform2iv(i32, i32, P); "uniform3iv" => Uniform3iv(i32, i32, P); "uniform4iv" => Uniform4iv(i32, i32, P);
            "uniform1uiv" => Uniform1uiv(i32, i32, P); "uniform2uiv" => Uniform2uiv(i32, i32, P); "uniform3uiv" => Uniform3uiv(i32, i32, P); "uniform4uiv" => Uniform4uiv(i32, i32, P);
            "uniformMatrix2fv" => UniformMatrix2fv(i32, i32, u8, P); "uniformMatrix3fv" => UniformMatrix3fv(i32, i32, u8, P); "uniformMatrix4fv" => UniformMatrix4fv(i32, i32, u8, P);
            "useProgram" => UseProgram(u32); "validateProgram" => ValidateProgram(u32); "vertexAttrib1f" => VertexAttrib1f(u32, f32); "vertexAttrib2f" => VertexAttrib2f(u32, f32, f32);
            "vertexAttrib3f" => VertexAttrib3f(u32, f32, f32, f32); "vertexAttrib4f" => VertexAttrib4f(u32, f32, f32, f32, f32); "vertexAttribPointer" => VertexAttribPointer(u32, i32, u32, u8, i32, P);
            "viewport" => Viewport(i32, i32, i32, i32); "bindVertexArray" => BindVertexArray(u32); "drawArraysInstanced" => DrawArraysInstanced(u32, i32, i32, i32);
            "drawElementsInstanced" => DrawElementsInstanced(u32, i32, u32, P, i32); "vertexAttribDivisor" => VertexAttribDivisor(u32, u32); "vertexAttribIPointer" => VertexAttribIPointer(u32, i32, u32, i32, P);
            "drawBuffers" => DrawBuffers(i32, P); "readBuffer" => ReadBuffer(u32); "blitFramebuffer" => BlitFramebuffer(i32, i32, i32, i32, i32, i32, i32, i32, u32, u32);
            "renderbufferStorageMultisample" => RenderbufferStorageMultisample(u32, i32, u32, i32, i32); "texStorage2D" => TexStorage2D(u32, i32, u32, i32, i32); "texStorage3D" => TexStorage3D(u32, i32, u32, i32, i32, i32);
            "texImage3D" => TexImage3D(u32, i32, i32, i32, i32, i32, i32, u32, u32, P); "texSubImage3D" => TexSubImage3D(u32, i32, i32, i32, i32, i32, i32, i32, u32, u32, P);
            "framebufferTextureLayer" => FramebufferTextureLayer(u32, u32, u32, i32, i32); "bindBufferBase" => BindBufferBase(u32, u32, u32); "bindBufferRange" => BindBufferRange(u32, u32, u32, isize, isize);
            "uniformBlockBinding" => UniformBlockBinding(u32, u32, u32); "clearBufferfv" => ClearBufferfv(u32, i32, P); "clearBufferiv" => ClearBufferiv(u32, i32, P); "clearBufferuiv" => ClearBufferuiv(u32, i32, P);
            "clearBufferfi" => ClearBufferfi(u32, i32, f32, i32); "invalidateFramebuffer" => InvalidateFramebuffer(u32, i32, P); "bindSampler" => BindSampler(u32, u32);
            "bindTransformFeedback" => BindTransformFeedback(u32, u32); "beginTransformFeedback" => BeginTransformFeedback(u32); "endTransformFeedback" => EndTransformFeedback(); "pauseTransformFeedback" => PauseTransformFeedback(); "resumeTransformFeedback" => ResumeTransformFeedback();
            "samplerParameteri" => SamplerParameteri(u32, u32, i32); "samplerParameterf" => SamplerParameterf(u32, u32, f32); "copyBufferSubData" => CopyBufferSubData(u32, u32, isize, isize, isize);
            "drawRangeElements" => DrawRangeElements(u32, u32, u32, i32, u32, P);
            else unsafe { match op {
                "createProgram" => Ret::Num((f.CreateProgram)() as f64),
                "createShader" => Ret::Num((f.CreateShader)(n(0) as u32) as f64),
                "create" => { let mut x = 0u32; match n(0) as u32 { 0 => (f.GenBuffers)(1, &mut x), 1 => (f.GenFramebuffers)(1, &mut x), 2 => (f.GenRenderbuffers)(1, &mut x), 3 => (f.GenTextures)(1, &mut x), 4 => (f.GenVertexArrays)(1, &mut x), 6 => (f.GenTransformFeedbacks)(1, &mut x), _ => (f.GenSamplers)(1, &mut x) } Ret::Num(x as f64) }
                "delete" => { let x = n(1) as u32; match n(0) as u32 { 0 => (f.DeleteBuffers)(1, &x), 1 => (f.DeleteFramebuffers)(1, &x), 2 => (f.DeleteRenderbuffers)(1, &x), 3 => (f.DeleteTextures)(1, &x), 4 => (f.DeleteVertexArrays)(1, &x), 6 => (f.DeleteTransformFeedbacks)(1, &x), _ => (f.DeleteSamplers)(1, &x) } Ret::None }
                "shaderSource" => { let src = s(1); let p = src.as_ptr(); (f.ShaderSource)(n(0) as u32, 1, &p, std::ptr::null()); Ret::None }
                "transformFeedbackVaryings" => {
                    let names: Vec<CString> = (2..a.len()).map(s).collect();
                    let at: Vec<*const c_char> = names.iter().map(|n| n.as_ptr()).collect();
                    (f.TransformFeedbackVaryings)(n(0) as u32, at.len() as i32, at.as_ptr(), n(1) as u32); Ret::None }
                "getTransformFeedbackVarying" => {
                    let (mut len, mut size, mut kind, mut name) = (0i32, 0i32, 0u32, [0u8; 256]);
                    (f.GetTransformFeedbackVarying)(n(0) as u32, n(1) as u32, 256, &mut len, &mut size, &mut kind, name.as_mut_ptr() as *mut c_char);
                    Ret::Str(format!("{size},{kind},{}", String::from_utf8_lossy(&name[..(len.max(0) as usize).min(255)]))) }
                "bindAttribLocation" => { (f.BindAttribLocation)(n(0) as u32, n(1) as u32, s(2).as_ptr()); Ret::None }
                "getAttribLocation" => Ret::Num((f.GetAttribLocation)(n(0) as u32, s(1).as_ptr()) as f64),
                "getUniformLocation" => Ret::Num((f.GetUniformLocation)(n(0) as u32, s(1).as_ptr()) as f64),
                "getFragDataLocation" => Ret::Num((f.GetFragDataLocation)(n(0) as u32, s(1).as_ptr()) as f64),
                "getUniformBlockIndex" => Ret::Num((f.GetUniformBlockIndex)(n(0) as u32, s(1).as_ptr()) as f64),
                // (webgl.js hands over lists of exactly the count; an empty list comes as null, with count 0)
                "multiDrawArrays" => { (f.MultiDrawArraysANGLE)(n(0) as u32, list(1), list(2), n(3) as i32); Ret::None }
                "multiDrawArraysInstanced" => { (f.MultiDrawArraysInstancedANGLE)(n(0) as u32, list(1), list(2), list(3), n(4) as i32); Ret::None }
                // the byte offsets into the index buffer are handed over as pointers
                "multiDrawElements" => { let at = offsets(3); (f.MultiDrawElementsANGLE)(n(0) as u32, list(1), n(2) as u32, at.as_ptr() as P, n(4).min(at.len() as f64) as i32); Ret::None }
                "multiDrawElementsInstanced" => { let at = offsets(3); (f.MultiDrawElementsInstancedANGLE)(n(0) as u32, list(1), n(2) as u32, at.as_ptr() as P, list(4), n(5).min(at.len() as f64) as i32); Ret::None }
                "getExtension" => {
                    let name = match a.first() { Some(Arg::Str(s)) => s.clone(), _ => String::new() };
                    let list = |e: u32| { let p = (f.GetString)(e); if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() } };
                    let has = |l: String| l.split(' ').any(|x| x == name);
                    if has(list(0x1F03)) { Ret::Num(1.0) } else if has(list(0x93A8)) { (f.RequestExtensionANGLE)(s(0).as_ptr()); Ret::Num(1.0) } else { Ret::Num(0.0) }
                }
                "getError" => { let e = (f.GetError)(); if e == 0x0505 && d.gpu && several() { d.lost = true; } Ret::Num(e as f64) }
                "isEnabled" => Ret::Num((f.IsEnabled)(n(0) as u32) as f64),
                "checkFramebufferStatus" => Ret::Num((f.CheckFramebufferStatus)(n(0) as u32) as f64),
                "getProgramParameter" => { let mut x = 0; (f.GetProgramiv)(n(0) as u32, n(1) as u32, &mut x); Ret::Num(x as f64) }
                "getShaderParameter" => { let mut x = 0; (f.GetShaderiv)(n(0) as u32, n(1) as u32, &mut x); Ret::Num(x as f64) }
                "getProgramInfoLog" | "getShaderInfoLog" => {
                    let mut buf = vec![0u8; 16384]; let mut len = 0;
                    if op == "getProgramInfoLog" { (f.GetProgramInfoLog)(n(0) as u32, 16384, &mut len, buf.as_mut_ptr() as *mut c_char) } else { (f.GetShaderInfoLog)(n(0) as u32, 16384, &mut len, buf.as_mut_ptr() as *mut c_char) }
                    Ret::Str(String::from_utf8_lossy(&buf[..len as usize]).into_owned())
                }
                "getActiveUniform" | "getActiveAttrib" => {
                    let mut buf = vec![0u8; 512]; let (mut len, mut size, mut ty) = (0, 0, 0u32);
                    if op == "getActiveUniform" { (f.GetActiveUniform)(n(0) as u32, n(1) as u32, 512, &mut len, &mut size, &mut ty, buf.as_mut_ptr() as *mut c_char) } else { (f.GetActiveAttrib)(n(0) as u32, n(1) as u32, 512, &mut len, &mut size, &mut ty, buf.as_mut_ptr() as *mut c_char) }
                    Ret::Str(format!("{},{},{}", size, ty, String::from_utf8_lossy(&buf[..len as usize])))
                }
                "getActiveUniformBlockName" => { let mut buf = vec![0u8; 512]; let mut len = 0; (f.GetActiveUniformBlockName)(n(0) as u32, n(1) as u32, 512, &mut len, buf.as_mut_ptr() as *mut c_char); Ret::Str(String::from_utf8_lossy(&buf[..len as usize]).into_owned()) }
                "getActiveUniformBlockParameter" => { let mut x = [0i32; 256]; (f.GetActiveUniformBlockiv)(n(0) as u32, n(1) as u32, n(2) as u32, x.as_mut_ptr()); let k = (n(3) as usize).clamp(1, 256); Ret::Str(x[..k].iter().map(|v| v.to_string()).collect::<Vec<_>>().join(",")) }
                "getUniformIndices" => {
                    let names: Vec<CString> = (1..a.len()).map(s).collect(); let ptrs: Vec<*const c_char> = names.iter().map(|c| c.as_ptr()).collect(); let mut out = vec![0u32; ptrs.len()];
                    (f.GetUniformIndices)(n(0) as u32, ptrs.len() as i32, ptrs.as_ptr(), out.as_mut_ptr());
                    Ret::Str(out.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","))
                }
                "getActiveUniforms" => {
                    let idx: Vec<u32> = (2..a.len()).map(|i| n(i) as u32).collect(); let mut out = vec![0i32; idx.len()];
                    (f.GetActiveUniformsiv)(n(0) as u32, idx.len() as i32, idx.as_ptr(), n(1) as u32, out.as_mut_ptr());
                    Ret::Str(out.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","))
                }
                "getShaderPrecisionFormat" => { let (mut r, mut p) = ([0i32; 2], 0); (f.GetShaderPrecisionFormat)(n(0) as u32, n(1) as u32, r.as_mut_ptr(), &mut p); Ret::Str(format!("{},{},{}", r[0], r[1], p)) }
                "getString" => { let p = (f.GetString)(n(0) as u32); Ret::Str(if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() }) }
                "getInts" => { let mut x = [0i32; 16]; (f.GetIntegerv)(n(0) as u32, x.as_mut_ptr()); let k = (n(1) as usize).clamp(1, 16); Ret::Str(x[..k].iter().map(|v| v.to_string()).collect::<Vec<_>>().join(",")) }
                "getFloats" => { let mut x = [0f32; 16]; (f.GetFloatv)(n(0) as u32, x.as_mut_ptr()); let k = (n(1) as usize).clamp(1, 16); Ret::Str(x[..k].iter().map(|v| v.to_string()).collect::<Vec<_>>().join(",")) }
                "getFramebufferAttachmentParameter" => { let mut x = 0; (f.GetFramebufferAttachmentParameteriv)(n(0) as u32, n(1) as u32, n(2) as u32, &mut x); Ret::Num(x as f64) }
                "getInternalformatSamples" => { let mut x = [0i32; 16]; let mut k = 0; (f.GetInternalformativ)(n(0) as u32, n(1) as u32, 0x9380, 1, &mut k); (f.GetInternalformativ)(n(0) as u32, n(1) as u32, 0x80A9, 16, x.as_mut_ptr()); Ret::Str(x[..(k as usize).min(16)].iter().map(|v| v.to_string()).collect::<Vec<_>>().join(",")) }
                "bufferData" => { let (p, l) = bytes(1); if p.is_null() { (f.BufferData)(n(0) as u32, n(1) as isize, std::ptr::null(), n(2) as u32) } else { (f.BufferData)(n(0) as u32, l as isize, p as P, n(2) as u32) } Ret::None }
                "bufferSubData" => { let (p, l) = bytes(2); (f.BufferSubData)(n(0) as u32, n(1) as isize, l as isize, p as P); Ret::None }
                "readPixels" => { let (p, _) = bytes(6); (f.ReadPixels)(n(0) as i32, n(1) as i32, n(2) as i32, n(3) as i32, n(4) as u32, n(5) as u32, p as *mut c_void); Ret::None }
                "pixelStorei" => { match n(0) as u32 { 0x9240 => self.flip_y = n(1) != 0.0, 0x9241 => self.premul_upload = n(1) != 0.0, 0x9243 => {}, p => (f.PixelStorei)(p, n(1) as i32) } Ret::None }
                // target, level, internalformat, width, height, border, format, type, pixels | canvas id
                "texImage2D" | "texSubImage2D" => {
                    let sub = op == "texSubImage2D";
                    let (mut w, mut h) = (n(3) as i32, n(4) as i32);
                    let (fmt, ty) = (n(6) as u32, n(7) as u32);
                    let mut owned: Option<Vec<u8>> = None;
                    let (mut p, mut l) = bytes(8);
                    if let Some(Arg::Str(_)) = a.get(8) {
                        // a 2D canvas as the source
                        let Some((cw, ch, mut px)) = canvas(n(9) as u32) else { return Ret::Str("texture source is not a 2D canvas".into()) };
                        if self.premul_upload { for q in px.chunks_exact_mut(4) { let al = q[3] as u32; for c in &mut q[..3] { *c = ((*c as u32 * al + 127) / 255) as u8; } } }
                        (w, h) = (cw, ch);
                        owned = Some(px);
                    }
                    let row = (w.max(0) as usize) * 4;
                    if self.flip_y && h > 1 && (owned.is_some() || !p.is_null()) {
                        if owned.is_none() {
                            if fmt != 0x1908 || ty != 0x1401 || l < row * h as usize { return Ret::Str("UNPACK_FLIP_Y_WEBGL with a format other than RGBA8".into()); }
                            owned = Some(std::slice::from_raw_parts(p, row * h as usize).to_vec());
                        }
                        let px = owned.as_mut().unwrap();
                        let h = h as usize;
                        for y in 0..h / 2 { let (top, bottom) = px.split_at_mut((h - 1 - y) * row); top[y * row..(y + 1) * row].swap_with_slice(&mut bottom[..row]); }
                    }
                    // A canvas or an image is RGBA here; what the page asked for may hold fewer channels, tightly packed.
                    let mut align = 0;
                    if let (Some(px), Some(Arg::Str(_))) = (owned.as_mut(), a.get(8)) {
                        let keep: &[usize] = match (fmt, ty) {
                            (0x1908, 0x1401) => &[],            // RGBA
                            (0x1907, 0x1401) => &[0, 1, 2],     // RGB
                            (0x8227, 0x1401) => &[0, 1],        // RG
                            (0x1903 | 0x1909, 0x1401) => &[0],  // RED, LUMINANCE
                            (0x190A, 0x1401) => &[0, 3],        // LUMINANCE_ALPHA
                            (0x1906, 0x1401) => &[3],           // ALPHA
                            _ => return Ret::Str(format!("a canvas, an image or a video as format 0x{fmt:x}, type 0x{ty:x}")),
                        };
                        if !keep.is_empty() {
                            *px = px.chunks_exact(4).flat_map(|q| keep.iter().map(move |&c| q[c])).collect();
                            (f.GetIntegerv)(0x0CF5, &mut align);
                            (f.PixelStorei)(0x0CF5, 1);
                        }
                    }
                    if let Some(px) = owned.as_mut() { p = px.as_mut_ptr(); l = px.len(); }
                    let _ = l;
                    if sub { (f.TexSubImage2D)(n(0) as u32, n(1) as i32, n(2) as i32, n(5) as i32, w, h, fmt, ty, p as P) } else { (f.TexImage2D)(n(0) as u32, n(1) as i32, n(2) as i32, w, h, n(5) as i32, fmt, ty, p as P) }
                    if align > 0 { (f.PixelStorei)(0x0CF5, align); }
                    Ret::None
                }
                _ => Ret::Str(format!("\u{1}{op}")),
            } }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::report;
    use serde_json::json;

    #[test]
    fn a_report_names_what_drew() {
        let mut own = json!({});
        report(&mut own, Some(("gpu", "ANGLE (Intel, Iris)")));
        assert_eq!(own, json!({ "webgl": "gpu", "webgl_renderer": "ANGLE (Intel, Iris)" }));
        // no WebGL: no name
        let mut none = json!({});
        report(&mut none, None);
        assert_eq!(none, json!({ "webgl": "none" }));
        // Skia alone on ANGLE (--skia-gl): no WebGL context has asked for the name
        let mut skia = json!({});
        report(&mut skia, Some(("swiftshader", "")));
        assert_eq!(skia, json!({ "webgl": "swiftshader" }));
    }
    #[test]
    fn what_the_workers_drew_with_stays() {
        let said = json!({ "webgl": "gpu", "webgl_renderer": "ANGLE (Intel, Iris)" });
        for own in [None, Some(("swiftshader", ""))] {
            let mut all = said.clone();
            report(&mut all, own);
            assert_eq!(all, said);
        }
    }
}
