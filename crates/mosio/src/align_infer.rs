//! `mosio __ctc`: the inference helper of the word aligner, run as a separate process like the cutout helper.
//!
//! It loads the pinned ONNX Runtime CPU library (verified by sha256 on the open file, as in `cutout_infer`), creates one
//! session for a CTC acoustic model and then serves requests on stdin until it closes. A request is a little-endian `u32`
//! sample count followed by that many `f32` samples (16 kHz mono, already normalised). The reply is `u32` frames,
//! `u32` classes and `frames * classes` `f32` logits. A crash, an out-of-memory kill or a bad model ends this process
//! only; the parent turns that into a fallback to Whisper's word times.

use crate::cutout_infer::{
    API_VERSION, Api, ApiBase, I_ALLOCATOR, I_CPU_MEMORY_INFO, I_CREATE_ENV, I_CREATE_SESSION, I_CREATE_SESSION_OPTIONS, I_CREATE_TENSOR,
    I_DIM_COUNT, I_DIMS, I_INPUT_COUNT, I_INPUT_NAME, I_OUTPUT_COUNT, I_OUTPUT_NAME, I_RELEASE_SHAPE, I_RELEASE_VALUE, I_RUN,
    I_SET_EXECUTION_MODE, I_SET_INTER_THREADS, I_SET_INTRA_THREADS, I_SET_OPT_LEVEL, I_TENSOR_DATA, I_TENSOR_SHAPE, P, Status, f,
    open_verified,
};
use std::ffi::{CString, c_char, c_int, c_void};
use std::io::{Read, Write};

/// Longest request the helper accepts (samples): 60 s at 16 kHz. The parent never sends more than 40 s.
pub const MAX_SAMPLES: usize = 60 * 16_000;

#[derive(Debug)]
struct Args {
    lib: String,
    lib_sha256: String,
    model: String,
    threads: i32,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut a = Args { lib: String::new(), lib_sha256: String::new(), model: String::new(), threads: 1 };
    let mut it = args.iter();
    while let Some(k) = it.next() {
        let mut v = || it.next().cloned().ok_or_else(|| format!("E_ALIGN_INFER: {k} needs a value"));
        match k.as_str() {
            "--lib" => a.lib = v()?,
            "--lib-sha256" => a.lib_sha256 = v()?,
            "--model" => a.model = v()?,
            "--threads" => a.threads = v()?.parse::<usize>().map_err(|_| "E_ALIGN_INFER: bad --threads")?.clamp(1, 256) as i32,
            other => return Err(format!("E_ALIGN_INFER: unknown helper argument {other}")),
        }
    }
    if a.lib.is_empty() || a.model.is_empty() {
        return Err("E_ALIGN_INFER: helper needs --lib --lib-sha256 --model".into());
    }
    Ok(a)
}

/// Entry point of `mosio __ctc`; the return value is the process exit code.
pub fn main(args: &[String]) -> i32 {
    match run(args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{}", if e.starts_with("E_") { e } else { format!("E_ALIGN_INFER: {e}") });
            3
        }
    }
}

/// Read a request: `Ok(None)` at a clean end of input.
fn read_request(r: &mut impl Read) -> Result<Option<Vec<f32>>, String> {
    let mut head = [0u8; 4];
    match r.read(&mut head[..1]) {
        Ok(0) => return Ok(None),
        Ok(_) => {}
        Err(e) => return Err(format!("reading a request: {e}")),
    }
    r.read_exact(&mut head[1..]).map_err(|e| format!("reading a request: {e}"))?;
    let n = u32::from_le_bytes(head) as usize;
    if n == 0 || n > MAX_SAMPLES {
        return Err(format!("a request of {n} samples is outside 1..={MAX_SAMPLES}"));
    }
    let mut bytes = vec![0u8; n * 4];
    r.read_exact(&mut bytes).map_err(|e| format!("input ended inside a request: {e}"))?;
    Ok(Some(bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect()))
}

#[expect(
    clippy::undocumented_unsafe_blocks,
    reason = "every unsafe block here is one call through the ORT API table; the invariants (signatures from onnxruntime_c_api.h, valid out-pointers, objects released once and after use) are stated once at the top of the function"
)]
fn run(args: &[String]) -> Result<(), String> {
    // SAFETY (whole function): as in `cutout_infer::run`: signatures from onnxruntime_c_api.h, out-pointers are locals, the
    // session options and environment outlive the session, paths are NUL-terminated, each tensor is released once.
    let a = parse(args)?;
    let (_lib_file, lib_path) = open_verified(&a.lib, &a.lib_sha256)?;
    // SAFETY: loading the pinned library, whose sha256 was just verified on the open file that is being loaded.
    let lib = unsafe { libloading::Library::new(&lib_path) }.map_err(|e| format!("E_ALIGN_RUNTIME: loading {}: {e}", a.lib))?;
    // SAFETY: `OrtGetApiBase` is the documented entry point and has this signature.
    let base: unsafe extern "C" fn() -> *const ApiBase =
        *unsafe { lib.get::<unsafe extern "C" fn() -> *const ApiBase>(b"OrtGetApiBase\0") }.map_err(|e| format!("E_ALIGN_RUNTIME: {e}"))?;
    // SAFETY: the base table is static data of the library.
    let base = unsafe { &*base() };
    // SAFETY: GetApi takes the API version and returns the table or null.
    let table = unsafe { (base.get_api)(API_VERSION) };
    if table.is_null() {
        return Err("E_ALIGN_RUNTIME: the library does not support the ONNX Runtime API version this build needs".into());
    }
    let api = Api { t: table };
    let (mut env, mut opts, mut sess): (P, P, P) = (std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
    api.check(unsafe { f!(api, I_CREATE_ENV, fn(c_int, *const c_char, *mut P) -> Status)(3, c"align".as_ptr(), &mut env) })?;
    api.check(unsafe { f!(api, I_CREATE_SESSION_OPTIONS, fn(*mut P) -> Status)(&mut opts) })?;
    api.check(unsafe { f!(api, I_SET_INTRA_THREADS, fn(P, c_int) -> Status)(opts, a.threads) })?;
    api.check(unsafe { f!(api, I_SET_INTER_THREADS, fn(P, c_int) -> Status)(opts, 1) })?;
    api.check(unsafe { f!(api, I_SET_EXECUTION_MODE, fn(P, c_int) -> Status)(opts, 0) })?;
    api.check(unsafe { f!(api, I_SET_OPT_LEVEL, fn(P, c_int) -> Status)(opts, 1) })?;
    let model = CString::new(a.model.as_str()).map_err(|_| "NUL in the model path".to_string())?;
    api.check(unsafe { f!(api, I_CREATE_SESSION, fn(P, *const c_char, P, *mut P) -> Status)(env, model.as_ptr(), opts, &mut sess) })
        .map_err(|e| format!("loading the model: {e}"))?;
    let mut alloc: P = std::ptr::null_mut();
    api.check(unsafe { f!(api, I_ALLOCATOR, fn(*mut P) -> Status)(&mut alloc) })?;
    let (mut nin, mut nout) = (0usize, 0usize);
    api.check(unsafe { f!(api, I_INPUT_COUNT, fn(P, *mut usize) -> Status)(sess, &mut nin) })?;
    api.check(unsafe { f!(api, I_OUTPUT_COUNT, fn(P, *mut usize) -> Status)(sess, &mut nout) })?;
    if nin != 1 || nout != 1 {
        return Err(format!("the model has {nin} inputs and {nout} outputs; one of each is expected"));
    }
    let (mut in_name, mut out_name): (*mut c_char, *mut c_char) = (std::ptr::null_mut(), std::ptr::null_mut());
    api.check(unsafe { f!(api, I_INPUT_NAME, fn(P, usize, P, *mut *mut c_char) -> Status)(sess, 0, alloc, &mut in_name) })?;
    api.check(unsafe { f!(api, I_OUTPUT_NAME, fn(P, usize, P, *mut *mut c_char) -> Status)(sess, 0, alloc, &mut out_name) })?;
    let mut mem: P = std::ptr::null_mut();
    api.check(unsafe { f!(api, I_CPU_MEMORY_INFO, fn(c_int, c_int, *mut P) -> Status)(1, 0, &mut mem) })?;

    let (mut stdin, mut stdout) = (std::io::stdin().lock(), std::io::stdout().lock());
    while let Some(mut samples) = read_request(&mut stdin)? {
        let shape = [1i64, samples.len() as i64];
        let (mut iv, mut ov): (P, P) = (std::ptr::null_mut(), std::ptr::null_mut());
        // SAFETY: `samples` outlives the tensor, which is released right after Run; the shape has two entries.
        api.check(unsafe {
            f!(api, I_CREATE_TENSOR, fn(P, *mut c_void, usize, *const i64, usize, c_int, *mut P) -> Status)(
                mem,
                samples.as_mut_ptr().cast(),
                samples.len() * 4,
                shape.as_ptr(),
                2,
                1, // float
                &mut iv,
            )
        })?;
        let (in_names, out_names) = ([in_name.cast_const()], [out_name.cast_const()]);
        // SAFETY: one input and one output with names from the session; `iv` is a live tensor.
        let ran = api.check(unsafe {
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
        ran?;
        let sent = send_logits(&api, ov, &mut stdout);
        // SAFETY: `ov` was produced by Run and is released once, after its data was written.
        unsafe { f!(api, I_RELEASE_VALUE, fn(P) -> ())(ov) };
        sent?;
    }
    drop(lib);
    Ok(())
}

/// Write the reply for an output tensor of shape `[1, frames, classes]`.
#[expect(clippy::undocumented_unsafe_blocks, reason = "one ORT call per block; the invariants are stated at the top of the function")]
fn send_logits(api: &Api, v: P, out: &mut impl Write) -> Result<(), String> {
    // SAFETY (this function): `v` is a live float tensor from Run; the shape info is released before returning; the data
    // pointer is valid for as many floats as the checked element count.
    let mut info: P = std::ptr::null_mut();
    api.check(unsafe { f!(api, I_TENSOR_SHAPE, fn(P, *mut P) -> Status)(v, &mut info) })?;
    let mut nd = 0usize;
    api.check(unsafe { f!(api, I_DIM_COUNT, fn(P, *mut usize) -> Status)(info, &mut nd) })?;
    let mut dims = vec![0i64; nd];
    api.check(unsafe { f!(api, I_DIMS, fn(P, *mut i64, usize) -> Status)(info, dims.as_mut_ptr(), nd) })?;
    unsafe { f!(api, I_RELEASE_SHAPE, fn(P) -> ())(info) };
    let [1, t, c] = dims[..] else {
        return Err(format!("the model output has shape {dims:?}; [1, frames, classes] was expected"));
    };
    if t <= 0 || c <= 0 || t.checked_mul(c).is_none_or(|n| n > 1 << 28) {
        return Err(format!("the model output has an unusable shape {dims:?}"));
    }
    let mut data: *mut c_void = std::ptr::null_mut();
    api.check(unsafe { f!(api, I_TENSOR_DATA, fn(P, *mut *mut c_void) -> Status)(v, &mut data) })?;
    let vals = unsafe { std::slice::from_raw_parts(data.cast::<f32>(), (t * c) as usize) };
    let mut bytes = Vec::with_capacity(8 + vals.len() * 4);
    bytes.extend_from_slice(&(t as u32).to_le_bytes());
    bytes.extend_from_slice(&(c as u32).to_le_bytes());
    vals.iter().for_each(|x| bytes.extend_from_slice(&x.to_le_bytes()));
    out.write_all(&bytes).and_then(|()| out.flush()).map_err(|e| format!("writing logits: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn arguments_are_validated() {
        let ok = parse(&a("--lib /l.so --lib-sha256 x --model /m.onnx --threads 3")).unwrap();
        assert_eq!((ok.model.as_str(), ok.threads), ("/m.onnx", 3));
        for bad in ["--lib /l.so", "--bogus 1", "--lib /l --model /m --threads x"] {
            assert!(parse(&a(bad)).unwrap_err().starts_with("E_ALIGN_INFER"), "{bad}");
        }
    }

    #[test]
    fn requests_round_trip_and_bad_sizes_are_refused() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&3u32.to_le_bytes());
        [0.5f32, -1.0, 2.0].iter().for_each(|x| buf.extend_from_slice(&x.to_le_bytes()));
        let mut r = &buf[..];
        assert_eq!(read_request(&mut r).unwrap(), Some(vec![0.5, -1.0, 2.0]));
        assert_eq!(read_request(&mut r).unwrap(), None);
        assert!(read_request(&mut &0u32.to_le_bytes()[..]).is_err());
        assert!(read_request(&mut &u32::MAX.to_le_bytes()[..]).is_err());
        assert!(read_request(&mut &buf[..6]).is_err());
    }

    #[test]
    fn a_missing_library_is_a_runtime_error() {
        let sha = "0".repeat(64);
        let e = run(&a(&format!("--lib /nonexistent/libonnxruntime.so --lib-sha256 {sha} --model /m.onnx"))).unwrap_err();
        assert!(e.starts_with("E_CUTOUT_RUNTIME"), "{e}");
    }
}
