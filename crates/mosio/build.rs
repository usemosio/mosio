//! Only for a macOS binary built on another OS (scripts/macos-cross-build.sh): whisper-rs-sys (0.15) decides whether to
//! link ggml's BLAS backend with `cfg!(target_os = "macos")` in its build script, which is the OS the build runs on,
//! while ggml itself (cmake, targeting macOS) is built with that backend on. Built on Linux for macOS, the backend's
//! library is there but nobody links it, and the link fails on `ggml_backend_blas_reg`. Link it here in that one case.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let target_macos = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "macos");
    if target_macos && !cfg!(target_os = "macos") && std::env::var_os("CARGO_FEATURE_TRANSCRIBE").is_some() {
        println!("cargo:rustc-link-lib=static=ggml-blas");
    }
}
