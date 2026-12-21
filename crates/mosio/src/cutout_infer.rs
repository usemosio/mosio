//! `mosio __infer`: the inference helper of `mosio media cutout`, run as a separate process.
//!
//! It loads the pinned ONNX Runtime CPU library with `libloading`, creates one session (one intra-op thread by default,
//! sequential execution, basic graph optimisation, no spinning), reads RGBA frames of the source size on stdin and writes
//! one quantised alpha plane per frame (little-endian u16, 0..=4096, at the network's input size) on stdout. The parent
//! does everything after that in integer code. A crash, an out-of-memory kill or a bad model therefore ends this process
//! only, and the parent maps it to `E_CUTOUT_INFER` / `E_CUTOUT_RUNTIME`.
//!
//! The ORT C API is a table of function pointers. The indices below are the positions of the functions in `struct OrtApi`
//! (`onnxruntime_c_api.h`, API version 20 and later; members are only ever appended, so they are stable).

use crate::cutout_math::{OutKind, quant_logit, quant_prob, resize};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::io::{Read, Write};

pub(crate) const API_VERSION: u32 = 20;
pub(crate) const I_GET_ERROR_MESSAGE: usize = 2;
pub(crate) const I_CREATE_ENV: usize = 3;
pub(crate) const I_CREATE_SESSION: usize = 7;
pub(crate) const I_RUN: usize = 9;
pub(crate) const I_CREATE_SESSION_OPTIONS: usize = 10;
pub(crate) const I_SET_EXECUTION_MODE: usize = 13;
const I_DISABLE_MEM_PATTERN: usize = 17;
const I_DISABLE_CPU_MEM_ARENA: usize = 19;
pub(crate) const I_SET_OPT_LEVEL: usize = 23;
pub(crate) const I_SET_INTRA_THREADS: usize = 24;
pub(crate) const I_SET_INTER_THREADS: usize = 25;
pub(crate) const I_INPUT_COUNT: usize = 30;
pub(crate) const I_OUTPUT_COUNT: usize = 31;
pub(crate) const I_INPUT_NAME: usize = 36;
pub(crate) const I_OUTPUT_NAME: usize = 37;
pub(crate) const I_CREATE_TENSOR: usize = 49;
pub(crate) const I_TENSOR_DATA: usize = 51;
pub(crate) const I_DIM_COUNT: usize = 61;
pub(crate) const I_DIMS: usize = 62;
pub(crate) const I_TENSOR_SHAPE: usize = 65;
pub(crate) const I_CPU_MEMORY_INFO: usize = 69;
pub(crate) const I_ALLOCATOR: usize = 78;
pub(crate) const I_ADD_CONFIG: usize = 130;
pub(crate) const I_RELEASE_STATUS: usize = 93;
pub(crate) const I_RELEASE_VALUE: usize = 96;
pub(crate) const I_RELEASE_SHAPE: usize = 99;

pub(crate) type Status = *mut c_void;
pub(crate) type P = *mut c_void;

#[repr(C)]
pub(crate) struct ApiBase {
    pub(crate) get_api: unsafe extern "C" fn(u32) -> *const *const c_void,
    pub(crate) version: unsafe extern "C" fn() -> *const c_char,
}

pub(crate) struct Api {
    pub(crate) t: *const *const c_void,
}

macro_rules! f {
    ($api:expr, $idx:expr, fn($($a:ty),*) -> $r:ty) => {{
        // Must be expanded inside an `unsafe` block: the index names a member of the ORT API table whose signature is the
        // one spelled at the call site (see the module comment); the table lives as long as the loaded library.
        std::mem::transmute::<*const c_void, unsafe extern "C" fn($($a),*) -> $r>(*$api.t.add($idx))
    }};
}

pub(crate) use f;

impl Api {
    pub(crate) fn check(&self, s: Status) -> Result<(), String> {
        if s.is_null() {
            return Ok(());
        }
        // SAFETY: `s` is a live status from ORT; its message is a NUL-terminated string valid until it is released, and
        // the status is released once, after the message was copied.
        let msg = unsafe {
            let msg = CStr::from_ptr(f!(self, I_GET_ERROR_MESSAGE, fn(Status) -> *const c_char)(s)).to_string_lossy().into_owned();
            f!(self, I_RELEASE_STATUS, fn(Status) -> ())(s);
            msg
        };
        Err(msg)
    }
}

#[derive(Debug)]
pub struct Args {
    lib: String,
    /// the pinned sha256 of `lib`, checked on the file that is loaded, every time
    lib_sha256: String,
    model: String,
    src: (usize, usize),
    input: (usize, usize),
    kind: OutKind,
    mean: [f32; 3],
    std: [f32; 3],
    threads: i32,
    out_index: i64,
    low_memory: bool,
}

fn parse3(s: &str) -> Option<[f32; 3]> {
    let v: Vec<f32> = s.split(',').filter_map(|x| x.parse().ok()).collect();
    <[f32; 3]>::try_from(v).ok()
}

pub fn parse(args: &[String]) -> Result<Args, String> {
    let mut a = Args {
        lib: String::new(),
        lib_sha256: String::new(),
        model: String::new(),
        src: (0, 0),
        input: (0, 0),
        kind: OutKind::Prob,
        mean: [0.5; 3],
        std: [0.5; 3],
        threads: 1,
        out_index: -1,
        low_memory: false,
    };
    let mut it = args.iter();
    while let Some(k) = it.next() {
        let mut v = || it.next().cloned().ok_or_else(|| format!("E_CUTOUT_PARAM: {k} needs a value"));
        let num = |s: String| s.parse::<usize>().map_err(|_| format!("E_CUTOUT_PARAM: bad number {s:?}"));
        match k.as_str() {
            "--lib" => a.lib = v()?,
            "--lib-sha256" => a.lib_sha256 = v()?,
            "--model" => a.model = v()?,
            "--src-w" => a.src.0 = num(v()?)?,
            "--src-h" => a.src.1 = num(v()?)?,
            "--in-w" => a.input.0 = num(v()?)?,
            "--in-h" => a.input.1 = num(v()?)?,
            "--kind" => a.kind = if v()? == "logit" { OutKind::Logit } else { OutKind::Prob },
            "--mean" => a.mean = parse3(&v()?).ok_or("E_CUTOUT_PARAM: bad --mean")?,
            "--std" => a.std = parse3(&v()?).ok_or("E_CUTOUT_PARAM: bad --std")?,
            "--threads" => a.threads = num(v()?)?.clamp(1, 256) as i32,
            "--out-index" => a.out_index = v()?.parse().map_err(|_| "E_CUTOUT_PARAM: bad --out-index")?,
            "--low-memory" => a.low_memory = true,
            other => return Err(format!("E_CUTOUT_PARAM: unknown helper argument {other}")),
        }
    }
    let ok = !a.lib.is_empty() && !a.model.is_empty() && a.src.0 > 0 && a.src.1 > 0 && a.input.0 >= 32 && a.input.1 >= 32;
    ok.then_some(a).ok_or_else(|| "E_CUTOUT_PARAM: helper needs --lib --model --src-w --src-h --in-w --in-h".to_string())
}

fn sha256_hex(f: &mut std::fs::File) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(format!("{:x}", h.finalize()));
        }
        h.update(&buf[..n]);
    }
}

/// Open the library, hash the open file and compare with the pinned digest. On a mismatch (or no pin) nothing is loaded.
/// On Linux the returned path is `/proc/self/fd/N` of the file that was hashed, so replacing the path between this check
/// and `dlopen` cannot swap the code; keep the returned `File` alive until the library is loaded.
pub(crate) fn open_verified(path: &str, want: &str) -> Result<(std::fs::File, String), String> {
    if want.len() != 64 || !want.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("E_CUTOUT_RUNTIME: the helper was not given the pinned sha256 of the library; refusing to load it".into());
    }
    let mut f = std::fs::File::open(path).map_err(|e| format!("E_CUTOUT_RUNTIME: opening {path}: {e}"))?;
    let got = sha256_hex(&mut f).map_err(|e| format!("E_CUTOUT_RUNTIME: reading {path}: {e}"))?;
    if !got.eq_ignore_ascii_case(want) {
        return Err(format!(
            "E_CUTOUT_RUNTIME: {path} has sha256 {got}, the lock pins {want}; it was not loaded (remove it and run `mosio media cutout --fetch`)"
        ));
    }
    #[cfg(target_os = "linux")]
    let load = {
        use std::os::fd::AsRawFd;
        format!("/proc/self/fd/{}", f.as_raw_fd())
    };
    #[cfg(not(target_os = "linux"))]
    let load = path.to_string();
    Ok((f, load))
}

/// Entry point of `mosio __infer`; the return value is the process exit code.
pub fn main(args: &[String]) -> i32 {
    match run(args) {
        Ok(()) => 0,
        Err(e) => {
            let e = if e.starts_with("E_") { e } else { format!("E_CUTOUT_INFER: {e}") };
            eprintln!("{e}");
            3
        }
    }
}

fn cstr(s: &str) -> Result<CString, String> {
    CString::new(s).map_err(|_| "E_CUTOUT_PARAM: NUL in a path".to_string())
}

#[expect(
    clippy::undocumented_unsafe_blocks,
    reason = "every unsafe block here is one call through the ORT API table; the invariants (signatures from onnxruntime_c_api.h, valid out-pointers, objects released once and after use) are stated once at the top of the function"
)]
fn run(args: &[String]) -> Result<(), String> {
    // SAFETY (whole function): see the module comment for the table; out-pointers are locals; the session options and
    // environment outlive the session; the model path is NUL-terminated; each tensor is released once.
    let a = parse(args)?;
    // The library is verified against the pinned sha256 right here, on every load (not only when it was fetched or by the
    // parent before spawning), and the bytes that were hashed are the bytes that are loaded.
    let (_lib_file, lib_path) = open_verified(&a.lib, &a.lib_sha256)?;
    // SAFETY: loading the pinned library, whose sha256 was just verified on the open file that is being loaded.
    let lib = unsafe { libloading::Library::new(&lib_path) }.map_err(|e| format!("E_CUTOUT_RUNTIME: loading {}: {e}", a.lib))?;
    // SAFETY: `OrtGetApiBase` is the documented entry point of the library and has this signature.
    let base: unsafe extern "C" fn() -> *const ApiBase =
        *unsafe { lib.get::<unsafe extern "C" fn() -> *const ApiBase>(b"OrtGetApiBase\0") }
            .map_err(|e| format!("E_CUTOUT_RUNTIME: {e}"))?;
    // SAFETY: the base table is static data of the library.
    let base = unsafe { &*base() };
    // SAFETY: GetApi takes the API version and returns the table or null.
    let table = unsafe { (base.get_api)(API_VERSION) };
    if table.is_null() {
        return Err("E_CUTOUT_RUNTIME: the library does not support the ONNX Runtime API version this build needs".into());
    }
    let api = Api { t: table };
    // SAFETY: the version string is a static NUL-terminated string.
    eprintln!("ort {}", unsafe { CStr::from_ptr((base.version)()) }.to_string_lossy());

    let (mut env, mut opts, mut sess): (P, P, P) = (std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY (all calls below): signatures as in `onnxruntime_c_api.h`; out-pointers are valid locals; options and the
    // environment outlive the session; the model path is a valid NUL-terminated string.
    api.check(unsafe { f!(api, I_CREATE_ENV, fn(c_int, *const c_char, *mut P) -> Status)(3, c"cutout".as_ptr(), &mut env) })?;
    api.check(unsafe { f!(api, I_CREATE_SESSION_OPTIONS, fn(*mut P) -> Status)(&mut opts) })?;
    api.check(unsafe { f!(api, I_SET_INTRA_THREADS, fn(P, c_int) -> Status)(opts, a.threads) })?;
    api.check(unsafe { f!(api, I_SET_INTER_THREADS, fn(P, c_int) -> Status)(opts, 1) })?;
    api.check(unsafe { f!(api, I_SET_EXECUTION_MODE, fn(P, c_int) -> Status)(opts, 0) })?; // ORT_SEQUENTIAL
    api.check(unsafe { f!(api, I_SET_OPT_LEVEL, fn(P, c_int) -> Status)(opts, 1) })?; // ORT_ENABLE_BASIC
    api.check(unsafe {
        f!(api, I_ADD_CONFIG, fn(P, *const c_char, *const c_char) -> Status)(
            opts,
            c"session.intra_op.allow_spinning".as_ptr(),
            c"0".as_ptr(),
        )
    })?;
    if a.low_memory {
        api.check(unsafe { f!(api, I_DISABLE_CPU_MEM_ARENA, fn(P) -> Status)(opts) })?;
        api.check(unsafe { f!(api, I_DISABLE_MEM_PATTERN, fn(P) -> Status)(opts) })?;
    }
    let model = cstr(&a.model)?;
    api.check(unsafe { f!(api, I_CREATE_SESSION, fn(P, *const c_char, P, *mut P) -> Status)(env, model.as_ptr(), opts, &mut sess) })
        .map_err(|e| format!("E_CUTOUT_INFER: loading the model: {e}"))?;

    let mut alloc: P = std::ptr::null_mut();
    api.check(unsafe { f!(api, I_ALLOCATOR, fn(*mut P) -> Status)(&mut alloc) })?;
    let (mut nin, mut nout) = (0usize, 0usize);
    api.check(unsafe { f!(api, I_INPUT_COUNT, fn(P, *mut usize) -> Status)(sess, &mut nin) })?;
    api.check(unsafe { f!(api, I_OUTPUT_COUNT, fn(P, *mut usize) -> Status)(sess, &mut nout) })?;
    if nin != 1 || nout == 0 {
        return Err(format!("E_CUTOUT_INFER: the model has {nin} inputs and {nout} outputs; one input is expected"));
    }
    let oi = if a.out_index < 0 { nout as i64 + a.out_index } else { a.out_index };
    if oi < 0 || oi as usize >= nout {
        return Err(format!("E_CUTOUT_INFER: output index {} is outside the model's {nout} outputs", a.out_index));
    }
    let (mut in_name, mut out_name): (*mut c_char, *mut c_char) = (std::ptr::null_mut(), std::ptr::null_mut());
    api.check(unsafe { f!(api, I_INPUT_NAME, fn(P, usize, P, *mut *mut c_char) -> Status)(sess, 0, alloc, &mut in_name) })?;
    api.check(unsafe { f!(api, I_OUTPUT_NAME, fn(P, usize, P, *mut *mut c_char) -> Status)(sess, oi as usize, alloc, &mut out_name) })?;
    let mut mem: P = std::ptr::null_mut();
    api.check(unsafe { f!(api, I_CPU_MEMORY_INFO, fn(c_int, c_int, *mut P) -> Status)(1, 0, &mut mem) })?; // arena, default type
    eprintln!("ready");

    // byte -> float tables, one fixed order of float operations
    let mut norm = [[0f32; 256]; 3];
    for (c, table) in norm.iter_mut().enumerate() {
        for (v, slot) in table.iter_mut().enumerate() {
            let f = v as f32 / 255.0;
            let f = f - a.mean[c];
            *slot = f / a.std[c];
        }
    }
    let (sw, sh) = a.src;
    let (nw, nh) = a.input;
    let plane = nw * nh;
    let mut frame = vec![0u8; sw * sh * 4];
    let mut input = vec![0f32; 3 * plane];
    let shape = [1i64, 3, nh as i64, nw as i64];
    let mut stdin = std::io::stdin().lock();
    let mut stdout = std::io::stdout().lock();
    let mut bytes = Vec::with_capacity(plane * 2);
    loop {
        if !read_frame(&mut stdin, &mut frame)? {
            break;
        }
        let small = resize(&frame, sw, sh, 4, nw, nh, 3);
        for i in 0..plane {
            for c in 0..3 {
                input[c * plane + i] = norm[c][small[i * 3 + c] as usize];
            }
        }
        let (mut iv, mut ov): (P, P) = (std::ptr::null_mut(), std::ptr::null_mut());
        // SAFETY: `input` outlives the tensor (released below, before `input` is written again); shape has 4 entries.
        api.check(unsafe {
            f!(api, I_CREATE_TENSOR, fn(P, *mut c_void, usize, *const i64, usize, c_int, *mut P) -> Status)(
                mem,
                input.as_mut_ptr().cast(),
                input.len() * 4,
                shape.as_ptr(),
                4,
                1, // ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT
                &mut iv,
            )
        })?;
        let in_names = [in_name.cast_const()];
        let out_names = [out_name.cast_const()];
        // SAFETY: one input and one output, names from the session, `iv` is a live tensor.
        let run = api.check(unsafe {
            f!(api, I_RUN, fn(P, P, *const *const c_char, *const P, usize, *const *const c_char, usize, *mut P) -> Status)(
                sess,
                std::ptr::null_mut(),
                in_names.as_ptr(),
                &iv,
                1,
                out_names.as_ptr(),
                1,
                &mut ov,
            )
        });
        // SAFETY: `iv` was created above and is released once.
        unsafe { f!(api, I_RELEASE_VALUE, fn(P) -> ())(iv) };
        run?;
        let out = tensor_f32(&api, ov, plane)?;
        bytes.clear();
        for &v in &out {
            let q = if a.kind == OutKind::Prob { quant_prob(v) } else { quant_logit(v) };
            bytes.extend_from_slice(&q.to_le_bytes());
        }
        // SAFETY: `ov` was produced by Run and is released once, after its data was copied into `out`.
        unsafe { f!(api, I_RELEASE_VALUE, fn(P) -> ())(ov) };
        stdout.write_all(&bytes).and_then(|()| stdout.flush()).map_err(|e| format!("E_CUTOUT_INFER: writing a mask: {e}"))?;
    }
    drop(lib);
    Ok(())
}

/// Copy of the first `want` floats of an output tensor, after checking that its element count is exactly `want`.
#[expect(clippy::undocumented_unsafe_blocks, reason = "one ORT call per block; the invariants are stated at the top of the function")]
fn tensor_f32(api: &Api, v: P, want: usize) -> Result<Vec<f32>, String> {
    let mut info: P = std::ptr::null_mut();
    // SAFETY (this function): `v` is a live float tensor from Run; the shape info is released before returning; the data
    // pointer is valid for as many floats as the checked element count.
    api.check(unsafe { f!(api, I_TENSOR_SHAPE, fn(P, *mut P) -> Status)(v, &mut info) })?;
    let mut nd = 0usize;
    api.check(unsafe { f!(api, I_DIM_COUNT, fn(P, *mut usize) -> Status)(info, &mut nd) })?;
    let mut dims = vec![0i64; nd];
    api.check(unsafe { f!(api, I_DIMS, fn(P, *mut i64, usize) -> Status)(info, dims.as_mut_ptr(), nd) })?;
    unsafe { f!(api, I_RELEASE_SHAPE, fn(P) -> ())(info) };
    let count: i64 = dims.iter().product();
    if count != want as i64 {
        return Err(format!(
            "E_CUTOUT_INFER: the model output has shape {dims:?} ({count} values); {want} were expected for its input size"
        ));
    }
    let mut data: *mut c_void = std::ptr::null_mut();
    api.check(unsafe { f!(api, I_TENSOR_DATA, fn(P, *mut *mut c_void) -> Status)(v, &mut data) })?;
    Ok(unsafe { std::slice::from_raw_parts(data.cast::<f32>(), want) }.to_vec())
}

/// Read exactly one frame; `Ok(false)` at a clean end of input.
fn read_frame(r: &mut impl Read, buf: &mut [u8]) -> Result<bool, String> {
    let mut got = 0;
    while got < buf.len() {
        match r.read(&mut buf[got..]) {
            Ok(0) if got == 0 => return Ok(false),
            Ok(0) => return Err("E_CUTOUT_INFER: input ended inside a frame".into()),
            Ok(n) => got += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(format!("E_CUTOUT_INFER: reading a frame: {e}")),
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn helper_arguments_parse_and_are_validated() {
        let ok = parse(&a("--lib /l.so --model /m.onnx --src-w 640 --src-h 360 --in-w 640 --in-h 352 --kind logit --mean 0.1,0.2,0.3 --threads 2 --low-memory")).unwrap();
        assert_eq!((ok.src, ok.input, ok.threads, ok.low_memory), ((640, 360), (640, 352), 2, true));
        assert!(ok.kind == OutKind::Logit && ok.mean == [0.1, 0.2, 0.3]);
        for bad in
            ["--lib /l.so", "--bogus 1", "--lib /l --model /m --src-w x", "--lib /l --model /m --src-w 8 --src-h 8 --in-w 8 --in-h 8"]
        {
            assert!(parse(&a(bad)).unwrap_err().starts_with("E_CUTOUT_PARAM"), "{bad}");
        }
    }

    #[test]
    fn a_missing_library_is_a_runtime_error() {
        let e = run(&a("--lib /nonexistent/libonnxruntime.so --model /m.onnx --src-w 64 --src-h 64 --in-w 64 --in-h 64")).unwrap_err();
        assert!(e.starts_with("E_CUTOUT_RUNTIME"), "{e}");
    }

    #[test]
    fn frames_are_read_whole_and_a_truncated_one_is_an_error() {
        let mut buf = [0u8; 4];
        assert_eq!(read_frame(&mut &[1u8, 2, 3, 4][..], &mut buf), Ok(true));
        assert_eq!(read_frame(&mut &[][..], &mut buf), Ok(false));
        assert!(read_frame(&mut &[1u8, 2][..], &mut buf).is_err());
    }

    #[test]
    fn a_tampered_library_is_refused_before_any_load() {
        use sha2::{Digest, Sha256};
        let d = tempfile::tempdir().unwrap();
        let lib = d.path().join("libonnxruntime.so");
        std::fs::write(&lib, b"not really a library").unwrap();
        let pinned: String = Sha256::digest(b"not really a library").iter().map(|x| format!("{x:02x}")).collect();
        let p = lib.to_str().unwrap();
        // the pinned file passes verification
        assert!(open_verified(p, &pinned).is_ok());
        // tampered after install: refused with the code, both hashes and a fix, and not loaded
        std::fs::write(&lib, b"evil").unwrap();
        let e = open_verified(p, &pinned).unwrap_err();
        assert!(e.starts_with("E_CUTOUT_RUNTIME") && e.contains(&pinned) && e.contains("was not loaded"), "{e}");
        // no pin (or a malformed one) is also a refusal, never a load
        assert!(open_verified(p, "").unwrap_err().contains("pinned sha256"));
        assert!(open_verified(p, "zz").is_err());
        // end to end through the helper entry: the mismatch error comes from verification, not from dlopen
        let args = a(&format!("--lib {p} --lib-sha256 {pinned} --model /m.onnx --src-w 64 --src-h 64 --in-w 64 --in-h 64"));
        let e = run(&args).unwrap_err();
        assert!(e.starts_with("E_CUTOUT_RUNTIME") && e.contains("it was not loaded"), "{e}");
        let args = a(&format!("--lib {p} --model /m.onnx --src-w 64 --src-h 64 --in-w 64 --in-h 64"));
        assert!(run(&args).unwrap_err().contains("pinned sha256"));
    }
}
