//! `mosio studio [DIR]`: start the local Studio host and open DIR in it.
//!
//! The host is this binary (`studio_host`: axum + tokio): no Node, no separate bundle. It serves the built Studio page
//! (`apps/studio/dist` in the kit: a checkout after `npm ci && npm run build:studio`, which `scripts/install.sh` does, or
//! the `@usemosio/cli` platform package) and runs this same binary as the Core. Its one JSON line
//! (`{ok, url, token, project}`) is this command's output and Ctrl-C stops it.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

/// The built UI inside a kit.
const UI: &str = "apps/studio/dist/index.html";

#[derive(clap::Args)]
pub struct StudioArgs {
    /// project directory to open (a folder with mosio.json; create one with `mosio init DIR`). Omit it for the Home screen
    pub project: Option<PathBuf>,
    /// port on 127.0.0.1
    #[arg(long, default_value_t = 4310)]
    pub port: u16,
    /// where Studio creates new projects (default: ~/Mosio Projects)
    #[arg(long)]
    pub workspace: Option<PathBuf>,
    /// the Mosio kit holding the built Studio (default: $MOSIO_KIT, the checkout this binary was built in, or <prefix>/share/mosio)
    #[arg(long)]
    pub kit: Option<PathBuf>,
    /// accepted for old scripts: `rust` is ignored (the Rust host is the only one); `node` is an error. Env: MOSIO_STUDIO_HOST
    #[arg(long, hide = true)]
    pub host: Option<String>,
    /// further Studio host options, passed through after `--` (e.g. the remote-mode flags in docs/studio/REMOTE.md)
    #[arg(last = true)]
    pub host_args: Vec<String>,
}

/// `--host`, else `$MOSIO_STUDIO_HOST`: only `rust` (or nothing) is accepted; the Node host no longer exists.
fn check_host_choice(flag: Option<&str>, env: Option<&str>) -> Result<()> {
    match flag.or(env).filter(|v| !v.is_empty()) {
        None | Some("rust") => Ok(()),
        Some("node") => bail!(
            "E_BAD_ARGS: the Node Studio host was removed; `mosio studio` always runs the built-in Rust host (drop --host / MOSIO_STUDIO_HOST)"
        ),
        Some(o) => bail!("E_BAD_ARGS: --host / MOSIO_STUDIO_HOST must be rust (the only host), not {o:?}"),
    }
}

/// A kit with the built Studio: `explicit`, else the kit `mosio mcp install` would use. An explicit `--kit` that is
/// not a kit is an error naming what is missing, never silently replaced by another candidate. `has_dist`: the host
/// options name their own `--dist`, so the kit only supplies templates, primitives and the page runtime.
fn find_studio_kit(explicit: Option<&Path>, has_dist: bool) -> Result<PathBuf> {
    let kit = match explicit {
        Some(k) if !k.is_dir() => bail!("E_KIT_NOT_FOUND: --kit {} does not exist or is not a directory", k.display()),
        Some(k) => k.to_path_buf(),
        None => crate::mcp::find_kit(None).context(
            "E_KIT_NOT_FOUND: no Mosio kit found (pass --kit DIR or set MOSIO_KIT to the Mosio checkout scripts/install.sh built, \
             or install @usemosio/cli, which ships the Studio)",
        )?,
    };
    if !has_dist && !kit.join(UI).is_file() {
        // the npm launcher package (bin/mosio.js, lib/launcher.mjs) is the usual wrong guess: it has no Studio
        let npm = kit.join("lib/launcher.mjs").is_file() || kit.join("package.json").is_file() && !kit.join("apps/studio").is_dir();
        let why = if npm {
            "this is the npm launcher package, which does not contain the Studio; pass the platform package or a Mosio checkout that `npm ci && npm run build:studio` built"
        } else {
            "run `npm ci && npm run build:studio` there, or re-run scripts/install.sh"
        };
        bail!("E_STUDIO_NOT_BUILT: no built Studio in {} (needs {UI}): {why}", kit.display());
    }
    Ok(kit)
}

/// The project to open: an existing directory with mosio.json, as an absolute path.
fn project_dir(p: &Path) -> Result<PathBuf> {
    let dir = crate::platform::canonicalize(p)
        .with_context(|| format!("E_NOT_FOUND: {} does not exist (create it with `mosio init {}`)", p.display(), p.display()))?;
    if !dir.join("mosio.json").is_file() {
        bail!("E_NOT_A_PROJECT: {} has no mosio.json (create a project with `mosio init {}`)", dir.display(), p.display());
    }
    Ok(dir)
}

/// The host options the command line turns into: `--port`, `--open`, `--workspace`, then whatever came after `--`.
fn host_options(a: &StudioArgs) -> Result<Vec<String>> {
    let mut v = vec!["--port".to_string(), a.port.to_string()];
    if let Some(p) = &a.project {
        v.push("--open".into());
        v.push(project_dir(p)?.display().to_string());
    }
    if let Some(w) = &a.workspace {
        v.push("--workspace".into());
        v.push(std::path::absolute(w)?.display().to_string());
    }
    v.extend(a.host_args.iter().cloned());
    Ok(v)
}

/// Run the Studio host in this process until Ctrl-C. Returns only on an error.
pub fn run(a: &StudioArgs, lock: Option<&Path>) -> Result<serde_json::Value> {
    check_host_choice(a.host.as_deref(), std::env::var("MOSIO_STUDIO_HOST").ok().as_deref())?;
    let has_dist = a.host_args.iter().any(|x| x == "--dist" || x.starts_with("--dist="));
    let kit = find_studio_kit(a.kit.as_deref(), has_dist)?;
    let exe = crate::platform::canonicalize(&std::env::current_exe().context("cannot locate the running mosio executable")?)
        .context("cannot locate the running mosio executable")?;
    let lock = lock.map(std::path::absolute).transpose()?;
    crate::studio_host::run(&host_options(a)?, &kit, &exe, lock.as_deref())?;
    std::process::exit(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_rust_host_is_accepted() {
        assert!(check_host_choice(None, None).is_ok());
        assert!(check_host_choice(Some("rust"), None).is_ok());
        assert!(check_host_choice(None, Some("rust")).is_ok());
        assert!(check_host_choice(None, Some("")).is_ok());
        let e = check_host_choice(Some("node"), None).unwrap_err().to_string();
        assert!(e.starts_with("E_BAD_ARGS") && e.contains("Node Studio host was removed"), "{e}");
        assert!(check_host_choice(None, Some("node")).is_err());
        assert!(check_host_choice(Some("deno"), None).is_err());
    }

    #[test]
    fn refuses_a_folder_without_mosio_json() {
        let d = std::env::temp_dir().join(format!("mosio-studio-test-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let e = project_dir(&d).unwrap_err().to_string();
        assert!(e.starts_with("E_NOT_A_PROJECT"), "{e}");
        std::fs::write(d.join("mosio.json"), "{}").unwrap();
        let canon = crate::platform::canonicalize(&d).unwrap();
        assert_eq!(project_dir(&d).unwrap(), canon);
        let a = StudioArgs {
            project: Some(d.clone()),
            port: 4400,
            workspace: None,
            kit: None,
            host: None,
            host_args: vec!["--token".into(), "t".into()],
        };
        let o = host_options(&a).unwrap();
        assert_eq!(o, ["--port", "4400", "--open", &canon.display().to_string(), "--token", "t"]);
        std::fs::remove_dir_all(&d).unwrap();
        assert!(project_dir(&d).unwrap_err().to_string().starts_with("E_NOT_FOUND"));
    }

    /// An explicit --kit that is not a built Studio kit (the npm launcher package is the usual mistake) is an error that
    /// says so, never a silent exit or another kit.
    #[test]
    fn an_explicit_kit_without_the_studio_is_named_in_the_error() {
        let t = tempfile::tempdir().unwrap();
        let e = format!("{:#}", find_studio_kit(Some(&t.path().join("nope")), false).unwrap_err());
        assert!(e.starts_with("E_KIT_NOT_FOUND: --kit"), "{e}");
        std::fs::create_dir_all(t.path().join("lib")).unwrap();
        std::fs::write(t.path().join("lib/launcher.mjs"), "").unwrap();
        std::fs::write(t.path().join("package.json"), "{}").unwrap();
        let e = format!("{:#}", find_studio_kit(Some(t.path()), false).unwrap_err());
        assert!(e.starts_with("E_STUDIO_NOT_BUILT") && e.contains("npm launcher"), "{e}");
        assert!(find_studio_kit(Some(t.path()), true).is_ok());
        std::fs::create_dir_all(t.path().join("apps/studio/dist")).unwrap();
        std::fs::write(t.path().join(UI), "").unwrap();
        assert_eq!(find_studio_kit(Some(t.path()), false).unwrap(), t.path());
    }
}
