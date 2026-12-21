//! `mosio models`: the speech models `mosio media transcribe` runs. A model is **never** downloaded implicitly:
//! nothing ships in the binary or the npm package, and no other command fetches one. The only download is the
//! explicit `mosio models pull ID`, which verifies the file against a pinned sha256 before it becomes visible.
//!
//! Models live in `$MOSIO_MODELS_DIR`, else `$XDG_CACHE_HOME/mosio/models`, else `~/.cache/mosio/models`.

use anyhow::{Context, Result, anyhow, bail, ensure};
use clap::Subcommand;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const SCHEMA: &str = "mosio.models/1";
pub const DEFAULT_MODEL: &str = "turbo-q8";

/// What a model is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// a speech-to-text model for `mosio media transcribe --model`
    Speech,
    /// a CTC forced-alignment model that places the transcribed words on the audio (needs the ONNX Runtime library)
    Aligner,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Speech => "speech",
            Kind::Aligner => "aligner",
        }
    }
}

/// A known model: pinned by size and sha256 (the file's content hash as published by the hosting repository).
pub struct Model {
    pub id: &'static str,
    pub kind: Kind,
    /// the language an aligner serves (empty for speech models)
    pub language: &'static str,
    pub file: &'static str,
    pub url: &'static str,
    pub size_bytes: u64,
    pub sha256: &'static str,
    pub licence: &'static str,
    pub about: &'static str,
}

pub const MODELS: &[Model] = &[
    Model {
        id: "turbo-q8",
        kind: Kind::Speech,
        language: "",
        file: "ggml-large-v3-turbo-q8_0.bin",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q8_0.bin",
        size_bytes: 874_188_075,
        sha256: "317eb69c11673c9de1e1f0d459b253999804ec71ac4c23c17ecf5fbe24e259a1",
        licence: "MIT",
        about: "Whisper large-v3-turbo, 8-bit (default; about 1.1 GB RAM)",
    },
    Model {
        id: "turbo-q5",
        kind: Kind::Speech,
        language: "",
        file: "ggml-large-v3-turbo-q5_0.bin",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin",
        size_bytes: 574_041_195,
        sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
        licence: "MIT",
        about: "Whisper large-v3-turbo, 5-bit (low-RAM tier; about 0.9 GB RAM)",
    },
    Model {
        id: "align-id",
        kind: Kind::Aligner,
        language: "id",
        file: "wav2vec2-xlsr-indonesian-ctc-q8.onnx",
        url: "https://huggingface.co/nauvalwastaken/wav2vec2-large-xlsr-indonesian-onnx/resolve/6d496466e44dd1d422fc53a413a39f45a9f66c4a/onnx/model_quantized.onnx",
        size_bytes: 317_405_960,
        sha256: "5e40e9e6fb5c8a6fd672b1561e69dbb8d21d5491ec4e7019a961e53cae35fe73",
        licence: "Apache-2.0",
        about: "Indonesian word aligner: wav2vec2 XLSR CTC, 8-bit ONNX (accurate word times; needs the ONNX Runtime library, fetched by pull)",
    },
];

#[derive(Subcommand)]
pub enum ModelsCmd {
    /// Known speech models: size, sha256, licence, and whether each is installed (nothing is downloaded)
    List {
        /// print the JSON document (default: a table)
        #[arg(long)]
        json: bool,
    },
    /// Download one model into the models directory (the only command that downloads a model), verified by sha256
    Pull {
        id: String,
        /// print the JSON document (default: a short summary)
        #[arg(long)]
        json: bool,
    },
    /// Delete an installed model (and any partial download)
    Rm {
        id: String,
        /// print the JSON document (default: a short summary)
        #[arg(long)]
        json: bool,
    },
}

impl ModelsCmd {
    pub fn json(&self) -> bool {
        match self {
            ModelsCmd::List { json } | ModelsCmd::Pull { json, .. } | ModelsCmd::Rm { json, .. } => *json,
        }
    }
}

/// A speech model by id (an aligner id is not one).
pub fn find_speech(id: &str) -> Result<&'static Model> {
    let m = find(id)?;
    ensure!(
        m.kind == Kind::Speech,
        "E_MODEL_UNKNOWN: {id:?} is an aligner, not a speech model; it is used automatically by `mosio media transcribe` when installed"
    );
    Ok(m)
}

pub fn find(id: &str) -> Result<&'static Model> {
    MODELS.iter().find(|m| m.id == id).ok_or_else(|| {
        let known: Vec<&str> = MODELS.iter().map(|m| m.id).collect();
        anyhow!("E_MODEL_UNKNOWN: no model named {id:?}; known models: {} (see `mosio models list`)", known.join(", "))
    })
}

/// The models directory (not created).
pub fn models_dir() -> Result<PathBuf> {
    let home = crate::platform::user_home();
    resolve_dir(
        std::env::var_os("MOSIO_MODELS_DIR").as_deref(),
        std::env::var_os("XDG_CACHE_HOME").as_deref(),
        home.as_deref().map(std::path::Path::as_os_str),
    )
}

fn resolve_dir(models: Option<&std::ffi::OsStr>, xdg: Option<&std::ffi::OsStr>, home: Option<&std::ffi::OsStr>) -> Result<PathBuf> {
    let non_empty = |o: Option<&std::ffi::OsStr>| o.filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(d) = non_empty(models) {
        return Ok(d);
    }
    if let Some(x) = non_empty(xdg).filter(|p| p.is_absolute()) {
        return Ok(x.join("mosio/models"));
    }
    match non_empty(home) {
        Some(h) => Ok(h.join(".cache/mosio/models")),
        None => bail!("E_MODEL_DIR: cannot find a cache directory; set MOSIO_MODELS_DIR"),
    }
}

pub fn path_of(dir: &Path, m: &Model) -> PathBuf {
    dir.join(m.file)
}

/// Installed means the file is there with the pinned size; the hash was checked when it was pulled.
pub fn is_installed(dir: &Path, m: &Model) -> bool {
    std::fs::metadata(path_of(dir, m)).is_ok_and(|md| md.is_file() && md.len() == m.size_bytes)
}

fn mb(bytes: u64) -> u64 {
    (bytes + 500_000) / 1_000_000
}

/// The path of an installed model, or `E_MODEL_MISSING` with the exact command that installs it.
pub fn require(dir: &Path, id: &str) -> Result<PathBuf> {
    let m = find_speech(id)?;
    ensure!(
        is_installed(dir, m),
        "E_MODEL_MISSING: speech model {id} is not installed in {}. Models are never downloaded automatically; run `mosio models pull {id}` once ({} MB download)",
        dir.display(),
        mb(m.size_bytes)
    );
    Ok(path_of(dir, m))
}

pub fn list(dir: &Path) -> Value {
    let models: Vec<Value> = MODELS
        .iter()
        .map(|m| {
            let installed = is_installed(dir, m);
            json!({
                "id": m.id, "kind": m.kind.as_str(), "language": (!m.language.is_empty()).then_some(m.language), "file": m.file, "size_bytes": m.size_bytes, "sha256": m.sha256, "licence": m.licence, "about": m.about,
                "url": m.url, "default": m.id == DEFAULT_MODEL, "installed": installed,
                "path": installed.then(|| path_of(dir, m)),
            })
        })
        .collect();
    json!({ "ok": true, "schema": SCHEMA, "dir": dir, "default": DEFAULT_MODEL, "models": models })
}

/// Move a downloaded file into place when its sha256 is the pinned one; otherwise delete it and fail.
pub fn install_verified(tmp: &Path, dest: &Path, want: &str) -> Result<()> {
    let got = crate::doctor::sha256_file(tmp)?;
    if got != want {
        let _ = std::fs::remove_file(tmp);
        bail!("E_MODEL_HASH: the downloaded file has sha256 {got}, expected {want}; it was deleted and nothing was installed");
    }
    std::fs::rename(tmp, dest).with_context(|| format!("installing {}", dest.display()))
}

fn offline() -> bool {
    std::env::var_os("MOSIO_OFFLINE").is_some_and(|v| !v.is_empty() && v != "0")
}

/// Download `m` into `dir` (resumable: a partial `.part` file is continued), verify, publish atomically.
pub fn pull(dir: &Path, m: &Model) -> Result<Value> {
    std::fs::create_dir_all(dir).with_context(|| format!("E_MODEL_DIR: cannot create {}", dir.display()))?;
    let dest = path_of(dir, m);
    if is_installed(dir, m) && crate::doctor::sha256_file(&dest)? == m.sha256 {
        return Ok(json!({ "ok": true, "id": m.id, "path": dest, "downloaded": false, "size_bytes": m.size_bytes, "sha256": m.sha256 }));
    }
    ensure!(!offline(), "E_MODEL_DOWNLOAD: MOSIO_OFFLINE is set, so {} cannot be downloaded", m.id);
    let part = dir.join(format!("{}.part", m.file));
    let have = std::fs::metadata(&part).map(|md| md.len()).unwrap_or(0);
    if have > m.size_bytes {
        std::fs::remove_file(&part).ok();
    }
    if have != m.size_bytes {
        eprintln!("downloading {} ({} MB) from {} to {}", m.id, mb(m.size_bytes), m.url, dir.display());
        let st = Command::new("curl")
            .args([
                "-fL",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "--tlsv1.2",
                "--retry",
                "3",
                "--connect-timeout",
                "20",
                "-C",
                "-",
                "-#",
            ])
            .args(["--max-filesize", &m.size_bytes.saturating_add(1 << 20).to_string(), "-o"])
            .arg(&part)
            .arg(m.url)
            .status()
            .map_err(|e| anyhow!("E_MODEL_DOWNLOAD: cannot run curl: {e}"))?;
        ensure!(
            st.success(),
            "E_MODEL_DOWNLOAD: downloading {} failed (curl {st}); run `mosio models pull {}` again to resume",
            m.id,
            m.id
        );
    }
    install_verified(&part, &dest, m.sha256)?;
    Ok(json!({ "ok": true, "id": m.id, "path": dest, "downloaded": true, "size_bytes": m.size_bytes, "sha256": m.sha256 }))
}

pub fn rm(dir: &Path, m: &Model) -> Result<Value> {
    let mut removed = false;
    for f in [path_of(dir, m), dir.join(format!("{}.part", m.file))] {
        match std::fs::remove_file(&f) {
            Ok(()) => removed = true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => bail!("E_MODEL_DIR: cannot remove {}: {e}", f.display()),
        }
    }
    Ok(json!({ "ok": true, "id": m.id, "removed": removed }))
}

/// The ONNX Runtime library (shared with `mosio media cutout`) and its pinned sha256, from the toolchain lock; downloaded
/// when `may_fetch` and missing.
pub fn runtime_for_aligner(lock_path: &Path, may_fetch: bool) -> Result<(PathBuf, String)> {
    let lock: Value =
        serde_json::from_str(&std::fs::read_to_string(lock_path).with_context(|| format!("reading {}", lock_path.display()))?)
            .context("parsing toolchain.lock.json")?;
    let reg = crate::cutout::Registry::from_lock(&lock)?;
    crate::cutout::ensure_runtime(&crate::cutout::mosio_home(lock_path), &reg, may_fetch)
}

pub fn run(cmd: &ModelsCmd, lock: Option<&Path>) -> Result<Value> {
    let dir = models_dir()?;
    Ok(match cmd {
        ModelsCmd::List { .. } => list(&dir),
        ModelsCmd::Pull { id, .. } => {
            let m = find(id)?;
            let mut v = pull(&dir, m)?;
            if m.kind == Kind::Aligner {
                // an aligner also needs the ONNX Runtime library; fetching it is part of this explicit pull
                let lock = lock.context("E_ALIGN_RUNTIME: no toolchain.lock.json found, so the ONNX Runtime library cannot be located")?;
                let (lib, _) = runtime_for_aligner(lock, !offline()).map_err(|e| anyhow!("E_ALIGN_RUNTIME: {e:#}"))?;
                v["runtime"] = json!(lib);
            }
            v
        }
        ModelsCmd::Rm { id, .. } => rm(&dir, find(id)?)?,
    })
}

/// A terminal rendering of a `run` result.
pub fn text(v: &Value) -> String {
    if let Some(models) = v["models"].as_array() {
        let mut s = format!("models dir: {}\n", v["dir"].as_str().unwrap_or(""));
        for m in models {
            s += &format!(
                "{:<10} {:>5} MB  {:<4} {:<9} {}{}\n",
                m["id"].as_str().unwrap_or(""),
                mb(m["size_bytes"].as_u64().unwrap_or(0)),
                m["licence"].as_str().unwrap_or(""),
                if m["installed"] == true { "installed" } else { "-" },
                m["about"].as_str().unwrap_or(""),
                if m["default"] == true { " [default]" } else { "" },
            );
        }
        s += "Models are downloaded only by `mosio models pull ID`.";
        return s;
    }
    let id = v["id"].as_str().unwrap_or("");
    if v.get("removed").is_some() {
        return if v["removed"] == true { format!("removed {id}") } else { format!("{id} was not installed") };
    }
    format!(
        "{id} installed at {}{}",
        v["path"].as_str().unwrap_or(""),
        if v["downloaded"] == true { "" } else { " (already present, sha256 verified)" }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_installed(dir: &Path, m: &Model) {
        let f = std::fs::File::create(path_of(dir, m)).unwrap();
        f.set_len(m.size_bytes).unwrap();
    }

    #[test]
    fn registry_is_pinned_and_consistent() {
        assert!(find(DEFAULT_MODEL).is_ok());
        for m in MODELS {
            assert_eq!(m.sha256.len(), 64, "{}", m.id);
            assert!(m.sha256.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()), "{}", m.id);
            assert!(m.url.starts_with("https://") && (m.kind == Kind::Aligner || m.url.ends_with(m.file)), "{}", m.id);
            assert!(
                m.url.contains("/resolve/") && !m.url.contains("/resolve/main/") || m.kind == Kind::Speech,
                "an aligner is pinned to a revision: {}",
                m.id
            );
        }
        let e = find("nope").err().unwrap().to_string();
        assert!(e.starts_with("E_MODEL_UNKNOWN") && e.contains("turbo-q8"), "{e}");
    }

    #[test]
    fn dir_resolution_order() {
        use std::ffi::OsStr;
        let o = |s: &'static str| Some(OsStr::new(s));
        assert_eq!(resolve_dir(o("/m"), o("/x"), o("/h")).unwrap(), PathBuf::from("/m"));
        // an absolute XDG directory on this platform (`/x` has no drive on Windows, so it is not absolute there)
        let x = if cfg!(windows) { r"C:\x" } else { "/x" };
        assert_eq!(resolve_dir(None, o(x), o("/h")).unwrap(), PathBuf::from(x).join("mosio/models"));
        assert_eq!(resolve_dir(o(""), o("rel"), o("/h")).unwrap(), PathBuf::from("/h/.cache/mosio/models"));
        assert!(resolve_dir(None, None, None).unwrap_err().to_string().starts_with("E_MODEL_DIR"));
    }

    #[test]
    fn list_and_rm() {
        let d = tempfile::tempdir().unwrap();
        let v = list(d.path());
        assert_eq!(v["schema"], SCHEMA);
        assert!(v["models"].as_array().unwrap().iter().all(|m| m["installed"] == false && m["path"].is_null()));
        let m = find("turbo-q5").unwrap();
        fake_installed(d.path(), m);
        let v = list(d.path());
        let row = v["models"].as_array().unwrap().iter().find(|r| r["id"] == "turbo-q5").unwrap().clone();
        assert_eq!(row["installed"], true);
        assert_eq!(row["path"], json!(path_of(d.path(), m)));
        assert!(text(&v).contains("installed"));
        // a partial file does not count as installed
        std::fs::write(path_of(d.path(), find("turbo-q8").unwrap()), b"x").unwrap();
        assert!(!is_installed(d.path(), find("turbo-q8").unwrap()));
        // rm
        std::fs::write(d.path().join(format!("{}.part", m.file)), b"x").unwrap();
        assert_eq!(rm(d.path(), m).unwrap()["removed"], true);
        assert!(!is_installed(d.path(), m) && !d.path().join(format!("{}.part", m.file)).exists());
        assert_eq!(rm(d.path(), m).unwrap()["removed"], false);
    }

    #[test]
    fn hash_mismatch_is_rejected_and_deleted() {
        let d = tempfile::tempdir().unwrap();
        let tmp = d.path().join("m.part");
        let dest = d.path().join("m.bin");
        std::fs::write(&tmp, b"not the model").unwrap();
        let e = install_verified(&tmp, &dest, &"0".repeat(64)).unwrap_err().to_string();
        assert!(e.starts_with("E_MODEL_HASH"), "{e}");
        assert!(!tmp.exists() && !dest.exists());
        // the right hash installs it (sha256 of "abc")
        std::fs::write(&tmp, b"abc").unwrap();
        install_verified(&tmp, &dest, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad").unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"abc");
        assert!(!tmp.exists());
    }

    #[test]
    fn missing_model_names_the_pull_command() {
        let d = tempfile::tempdir().unwrap();
        let e = require(d.path(), DEFAULT_MODEL).unwrap_err().to_string();
        assert!(e.starts_with("E_MODEL_MISSING"), "{e}");
        assert!(e.contains("`mosio models pull turbo-q8`") && e.contains("874 MB"), "{e}");
        fake_installed(d.path(), find(DEFAULT_MODEL).unwrap());
        assert!(require(d.path(), DEFAULT_MODEL).is_ok());
        assert!(require(d.path(), "nope").unwrap_err().to_string().starts_with("E_MODEL_UNKNOWN"));
    }
}
