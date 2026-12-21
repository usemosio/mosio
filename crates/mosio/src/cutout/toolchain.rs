use super::*;

// ---------------------------------------------------------------- registry

#[derive(Debug, Clone)]
pub struct Runtime {
    pub name: String,
    pub version: String,
    pub licence: String,
    pub url: String,
    pub archive_sha256: String,
    pub member: String,
    pub file_sha256: String,
}

#[derive(Debug, Clone)]
pub struct ModelSpec {
    pub id: String,
    pub roles: Vec<String>,
    pub default: bool,
    pub optional: bool,
    pub description: String,
    pub licence: String,
    pub url: String,
    pub file: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub kind: OutKind,
    pub input: InputPolicy,
    pub mean: [f32; 3],
    pub std: [f32; 3],
    pub out_index: i64,
    pub still_only: bool,
    pub min_ram_gib: u64,
    pub low_memory: bool,
}

#[derive(Debug, Clone)]
pub struct Registry {
    pub runtime: Runtime,
    pub models: Vec<ModelSpec>,
}

pub(super) fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(super) fn plain_name(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')) && !s.starts_with('.')
}

pub(super) fn str_of(v: &Value, k: &str) -> Result<String> {
    v[k].as_str().map(String::from).ok_or_else(|| anyhow!("E_CUTOUT_RUNTIME: toolchain.lock.json cutout entry is missing {k:?}"))
}

pub(super) fn triple(v: &Value, k: &str) -> Result<[f32; 3]> {
    let a: Vec<f32> = v[k].as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect()).unwrap_or_default();
    <[f32; 3]>::try_from(a).map_err(|_| anyhow!("E_CUTOUT_RUNTIME: toolchain.lock.json cutout model needs three numbers in {k:?}"))
}

impl Registry {
    pub fn from_lock(lock: &Value) -> Result<Registry> {
        let c = &lock["cutout"];
        ensure!(c.is_object(), "E_CUTOUT_RUNTIME: toolchain.lock.json has no cutout block");
        let r = &c["runtime"];
        let runtime = Runtime {
            name: str_of(r, "name")?,
            version: str_of(r, "version")?,
            licence: str_of(r, "licence")?,
            url: str_of(r, "url")?,
            archive_sha256: str_of(r, "archive_sha256")?,
            member: str_of(r, "member")?,
            file_sha256: str_of(r, "file_sha256")?,
        };
        ensure!(
            is_sha256(&runtime.archive_sha256) && is_sha256(&runtime.file_sha256) && runtime.url.starts_with("https://"),
            "E_CUTOUT_RUNTIME: the cutout runtime entry needs an https url and sha256 digests"
        );
        ensure!(
            plain_name(&runtime.name) && plain_name(&runtime.version),
            "E_LOCK_PATH: the cutout runtime name and version must be plain names"
        );
        let mut models = Vec::new();
        for v in c["models"].as_array().map(Vec::as_slice).unwrap_or_default() {
            let id = str_of(v, "id")?;
            let file = str_of(v, "file")?;
            ensure!(
                plain_name(&id) && plain_name(&file),
                "E_LOCK_PATH: cutout model id and file must be plain names, got {id:?} / {file:?}"
            );
            let sha256 = str_of(v, "sha256")?;
            let url = str_of(v, "url")?;
            ensure!(
                is_sha256(&sha256) && url.starts_with("https://"),
                "E_CUTOUT_RUNTIME: cutout model {id} needs an https url and a sha256"
            );
            let input = InputPolicy::parse(&str_of(v, "input")?)
                .ok_or_else(|| anyhow!("E_CUTOUT_RUNTIME: cutout model {id} has an invalid input policy"))?;
            let kind = match v["kind"].as_str() {
                Some("prob") => OutKind::Prob,
                Some("logit") => OutKind::Logit,
                other => bail!("E_CUTOUT_RUNTIME: cutout model {id} has kind {other:?}; expected prob or logit"),
            };
            models.push(ModelSpec {
                roles: v["roles"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default(),
                default: v["default"].as_bool().unwrap_or(false),
                optional: v["optional"].as_bool().unwrap_or(false),
                description: v["description"].as_str().unwrap_or("").into(),
                licence: str_of(v, "licence")?,
                size_bytes: v["size_bytes"].as_u64().unwrap_or(0),
                mean: triple(v, "mean")?,
                std: triple(v, "std")?,
                out_index: v["output_index"].as_i64().unwrap_or(-1),
                still_only: v["still_only"].as_bool().unwrap_or(false),
                min_ram_gib: v["min_ram_gib"].as_u64().unwrap_or(1),
                low_memory: v["low_memory"].as_bool().unwrap_or(false),
                id,
                url,
                file,
                sha256,
                kind,
                input,
            });
        }
        ensure!(models.iter().filter(|m| m.default).count() == 1, "E_CUTOUT_RUNTIME: exactly one cutout model must be the default");
        Ok(Registry { runtime, models })
    }

    /// A model by id or role. `auto` is the default model.
    pub fn resolve(&self, name: &str) -> Result<&ModelSpec> {
        let hit = if name == "auto" {
            self.models.iter().find(|m| m.default)
        } else {
            self.models.iter().find(|m| m.id == name).or_else(|| self.models.iter().find(|m| m.roles.iter().any(|r| r == name)))
        };
        hit.ok_or_else(|| {
            let known: Vec<String> = self.models.iter().map(|m| format!("{} ({})", m.id, m.roles.join("/"))).collect();
            anyhow!("E_CUTOUT_PARAM: unknown model {name:?}; available: {}", known.join(", "))
        })
    }
}

// ---------------------------------------------------------------- toolchain: paths, verification, fetch

pub fn mosio_home(lock_path: &Path) -> PathBuf {
    std::env::var_os("MOSIO_HOME").map(PathBuf::from).unwrap_or_else(|| lock_path.parent().unwrap_or(Path::new(".")).join(".mosio-home"))
}

pub fn runtime_path(home: &Path, r: &Runtime) -> PathBuf {
    let file = Path::new(&r.member).file_name().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("libonnxruntime.so"));
    home.join("cutout/runtime").join(format!("{}-{}", r.name, r.version)).join(file)
}

pub fn model_path(home: &Path, m: &ModelSpec) -> PathBuf {
    home.join("cutout/models").join(&m.id).join(&m.file)
}

#[derive(Debug, PartialEq, Eq)]
pub enum FileState {
    Missing,
    Mismatch(String),
    Ok,
}

pub fn file_state(p: &Path, want: &str) -> FileState {
    match crate::doctor::sha256_file(p) {
        Ok(s) if s == want => FileState::Ok,
        Ok(s) => FileState::Mismatch(s),
        Err(_) => FileState::Missing,
    }
}

pub(super) fn offline(a: &CutoutArgs) -> bool {
    a.offline || std::env::var_os("MOSIO_OFFLINE").is_some_and(|v| !v.is_empty() && v != "0")
}

pub(super) fn curl(url: &str, dest: &Path, max_bytes: u64) -> Result<()> {
    let mut cmd = Command::new("curl");
    cmd.args(["-fsSL", "--proto", "=https", "--tlsv1.2", "--retry", "2", "--connect-timeout", "20", "--max-time", "3600"])
        .args(["--max-filesize", &max_bytes.to_string(), "-o"])
        .arg(dest)
        .arg(url);
    let o = lifecycle::output(&mut cmd, "curl", lifecycle::global())
        .map_err(|e| if format!("{e:#}").starts_with("E_CANCELLED") { e } else { anyhow!("E_CUTOUT_OFFLINE: cannot run curl: {e:#}") })?;
    ensure!(
        o.status.success(),
        "E_CUTOUT_OFFLINE: downloading {url} failed ({}); connect once, or install the files with scripts/bootstrap.sh --cutout",
        String::from_utf8_lossy(&o.stderr).trim()
    );
    Ok(())
}

pub(super) fn publish_verified(tmp: &Path, dest: &Path, want: &str, code: &str, what: &str) -> Result<()> {
    match file_state(tmp, want) {
        FileState::Ok => {}
        FileState::Mismatch(got) => {
            let _ = std::fs::remove_file(tmp);
            bail!("{code}: {what} downloaded with sha256 {got}, the lock pins {want}; nothing was installed");
        }
        FileState::Missing => bail!("{code}: {what} was not written"),
    }
    if let Some(d) = dest.parent() {
        std::fs::create_dir_all(d).with_context(|| format!("creating {}", d.display()))?;
    }
    std::fs::rename(tmp, dest).with_context(|| format!("installing {what}"))?;
    Ok(())
}

pub(super) fn fetch_runtime(home: &Path, r: &Runtime) -> Result<PathBuf> {
    let dest = runtime_path(home, r);
    let dir = dest.parent().context("runtime dir")?;
    std::fs::create_dir_all(dir)
        .with_context(|| format!("E_CUTOUT_RUNTIME: cannot write {} (is MOSIO_HOME owned by you?)", dir.display()))?;
    let archive = dir.join(".download.nupkg");
    curl(&r.url, &archive, 200 << 20)?;
    let got = crate::doctor::sha256_file(&archive)?;
    if got != r.archive_sha256 {
        let _ = std::fs::remove_file(&archive);
        bail!("E_CUTOUT_RUNTIME: the runtime archive has sha256 {got}, the lock pins {}; nothing was installed", r.archive_sha256);
    }
    let mut cmd = Command::new("unzip");
    cmd.arg("-p").arg(&archive).arg(&r.member);
    let out = lifecycle::output(&mut cmd, "unzip", lifecycle::global())
        .map_err(|e| anyhow!("E_CUTOUT_RUNTIME: unzip is needed to unpack the runtime archive: {e:#}"))?;
    let _ = std::fs::remove_file(&archive);
    ensure!(out.status.success() && !out.stdout.is_empty(), "E_CUTOUT_RUNTIME: {} is not in the runtime archive", r.member);
    let tmp = dir.join(".download.so");
    std::fs::write(&tmp, &out.stdout)?;
    publish_verified(&tmp, &dest, &r.file_sha256, "E_CUTOUT_RUNTIME", "the ONNX Runtime library")?;
    Ok(dest)
}

pub(super) fn fetch_model(home: &Path, m: &ModelSpec) -> Result<PathBuf> {
    let dest = model_path(home, m);
    let dir = dest.parent().context("model dir")?;
    std::fs::create_dir_all(dir)
        .with_context(|| format!("E_CUTOUT_MODEL_MISSING: cannot write {} (is MOSIO_HOME owned by you?)", dir.display()))?;
    let tmp = dir.join(".download.onnx");
    curl(&m.url, &tmp, m.size_bytes.max(1 << 20).saturating_mul(2))?;
    publish_verified(&tmp, &dest, &m.sha256, "E_CUTOUT_MODEL_HASH", &format!("model {}", m.id))?;
    Ok(dest)
}

pub struct Installed {
    pub lib: PathBuf,
    /// the sha256 the lock pins for `lib`; the helper re-verifies it on every load
    pub lib_sha256: String,
    pub model: PathBuf,
    pub fetched: Vec<String>,
}

/// The runtime and the model, verified. A missing piece is downloaded when `may_fetch`; a piece whose hash does not
/// match is an error (with `replace_bad`, as for an explicit --fetch, it is replaced instead).
pub fn ensure_installed(home: &Path, reg: &Registry, spec: &ModelSpec, may_fetch: bool, replace_bad: bool) -> Result<Installed> {
    let mut fetched = Vec::new();
    let lib = runtime_path(home, &reg.runtime);
    match file_state(&lib, &reg.runtime.file_sha256) {
        FileState::Ok => {}
        FileState::Mismatch(got) if !replace_bad => bail!(
            "E_CUTOUT_RUNTIME: {} has sha256 {got}, the lock pins {}; remove it and run `mosio media cutout --fetch`",
            lib.display(),
            reg.runtime.file_sha256
        ),
        st => {
            ensure!(
                may_fetch,
                "E_CUTOUT_RUNTIME: the ONNX Runtime library is {} and downloads are off; run `mosio media cutout --fetch` once while online, or scripts/bootstrap.sh --cutout",
                if st == FileState::Missing { "not installed" } else { "damaged" }
            );
            fetch_runtime(home, &reg.runtime)?;
            fetched.push(format!("{}@{}", reg.runtime.name, reg.runtime.version));
        }
    }
    let model = model_path(home, spec);
    match file_state(&model, &spec.sha256) {
        FileState::Ok => {}
        FileState::Mismatch(got) if !replace_bad => bail!(
            "E_CUTOUT_MODEL_HASH: {} has sha256 {got}, the lock pins {}; remove it and run `mosio media cutout --fetch --model {}`",
            model.display(),
            spec.sha256,
            spec.id
        ),
        st => {
            ensure!(
                may_fetch,
                "E_CUTOUT_MODEL_MISSING: model {} is {} and downloads are off; run `mosio media cutout --fetch --model {}` once while online",
                spec.id,
                if st == FileState::Missing { "not installed" } else { "damaged" },
                spec.id
            );
            fetch_model(home, spec)?;
            fetched.push(spec.id.clone());
        }
    }
    Ok(Installed { lib, lib_sha256: reg.runtime.file_sha256.clone(), model, fetched })
}

/// Only the ONNX Runtime library of the registry, verified, and downloaded when `may_fetch` (used by the word aligner,
/// which shares the runtime with cutout). Returns its path and pinned sha256.
pub fn ensure_runtime(home: &Path, reg: &Registry, may_fetch: bool) -> Result<(PathBuf, String)> {
    let lib = runtime_path(home, &reg.runtime);
    match file_state(&lib, &reg.runtime.file_sha256) {
        FileState::Ok => {}
        FileState::Mismatch(got) => bail!(
            "E_CUTOUT_RUNTIME: {} has sha256 {got}, the lock pins {}; remove it and fetch it again",
            lib.display(),
            reg.runtime.file_sha256
        ),
        FileState::Missing => {
            ensure!(may_fetch, "E_CUTOUT_RUNTIME: the ONNX Runtime library is not installed and downloads are off");
            fetch_runtime(home, &reg.runtime)?;
        }
    }
    Ok((lib, reg.runtime.file_sha256.clone()))
}

/// CPU class that selects ONNX Runtime kernels; part of the fingerprint.
pub fn isa_class() -> &'static str {
    #[cfg(target_arch = "x86_64")]
    {
        if std::arch::is_x86_feature_detected!("avx512f") {
            "avx512"
        } else if std::arch::is_x86_feature_detected!("avx2") {
            "avx2"
        } else {
            "x86-base"
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        "other"
    }
}

pub fn fingerprint(reg: &Registry, threads: u32) -> Value {
    json!({ "algorithm": ALGORITHM, "runtime": format!("{} {}", reg.runtime.name, reg.runtime.version), "lib_sha256": reg.runtime.file_sha256,
        "isa": isa_class(), "threads": threads, "graph_opt": "basic" })
}

/// `mosio doctor` rows for the optional cutout toolchain (`blocked`/`info` while not installed, `fail` only for a file whose
/// hash is wrong).
pub fn doctor_checks(lock: &Value, home: &Path) -> Vec<(String, &'static str, String)> {
    let mut v = Vec::new();
    let reg = match Registry::from_lock(lock) {
        Ok(r) => r,
        Err(e) => return vec![("cutout.registry".into(), "fail", format!("{e:#}"))],
    };
    let row = |name: String, p: &Path, want: &str, what: String| match file_state(p, want) {
        FileState::Ok => (name, "ok", format!("{what} {}", &want[..16])),
        FileState::Missing => (name, "info", format!("{what} not installed (optional): mosio media cutout --fetch")),
        FileState::Mismatch(got) => (name, "fail", format!("{what}: sha256 {got} does not match the lock ({want})")),
    };
    v.push(row(
        "cutout.runtime_sha256".into(),
        &runtime_path(home, &reg.runtime),
        &reg.runtime.file_sha256,
        format!("{}@{}", reg.runtime.name, reg.runtime.version),
    ));
    for s in &reg.models {
        v.push(row(
            format!("cutout.model.{}.sha256", s.id),
            &model_path(home, s),
            &s.sha256,
            format!("{} ({}{})", s.id, s.licence, if s.optional { ", optional download" } else { "" }),
        ));
    }
    let enc = crate::ffjob::run(
        crate::childenv::command("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-f", "lavfi", "-i", "color=c=red:s=64x64:d=0.1,format=yuva420p"])
            .args(["-c:v", "libvpx-vp9", "-pix_fmt", "yuva420p", "-f", "null", "-"]),
        "ffmpeg encode probe",
        std::time::Duration::from_secs(30),
    );
    v.push(match enc {
        Ok(o) if o.status.success() => ("cutout.encoder".into(), "ok", "libvpx-vp9 yuva420p trial encode".into()),
        Ok(o) => ("cutout.encoder".into(), "fail", format!("VP9 alpha encode failed: {}", String::from_utf8_lossy(&o.stderr).trim())),
        Err(e) => ("cutout.encoder".into(), "fail", format!("ffmpeg not runnable: {e}")),
    });
    v.push(("cutout.fingerprint".into(), "info", format!("{} (isa {}, threads 1)", ALGORITHM, isa_class())));
    v.push((
        "cutout.licences".into(),
        "info",
        "ONNX Runtime MIT, MODNet Apache-2.0, BiRefNet MIT; see THIRD_PARTY_NOTICES.md and docs/media/CUTOUT.md for the model training-data caveats".into(),
    ));
    v
}
