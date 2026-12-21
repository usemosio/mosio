//! Records the short git sha (Sentry release name, `mosio --version`) and the commit date of the build.
//! `MOSIO_GIT_SHA` / `MOSIO_BUILD_DATE` win (CI, container builds and source archives with no `.git`); otherwise
//! `git rev-parse --short=10 HEAD` and the commit date of HEAD (`YYYY-MM-DD`, so a rebuild of one commit says the same);
//! otherwise nothing, and the version is the bare crate version.
fn git(args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("git").args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|s| !s.is_empty())
}

fn main() {
    println!("cargo:rerun-if-env-changed=MOSIO_RELEASE_VERSION");
    println!("cargo:rerun-if-env-changed=MOSIO_GIT_SHA");
    println!("cargo:rerun-if-env-changed=MOSIO_BUILD_DATE");
    println!("cargo:rerun-if-env-changed=MOSIO_SENTRY_DSN_BUILD");
    println!("cargo:rerun-if-changed=build.rs");
    // a new commit or checkout moves HEAD's reflog: rebuild so the sha and date follow it
    let reflog = git(&["rev-parse", "--path-format=absolute", "--git-path", "logs/HEAD"]);
    if let Some(log) = reflog.filter(|p| std::path::Path::new(p).exists()) {
        println!("cargo:rerun-if-changed={log}");
    }
    let env = |k: &str| std::env::var(k).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let sha = env("MOSIO_GIT_SHA").or_else(|| git(&["rev-parse", "--short=10", "HEAD"]));
    if let Some(sha) = sha.filter(|s| s.bytes().all(|b| b.is_ascii_hexdigit())) {
        println!("cargo:rustc-env=MOSIO_BUILD_GIT_SHA={sha}");
    }
    let date = env("MOSIO_BUILD_DATE").or_else(|| git(&["log", "-1", "--format=%cs", "HEAD"]));
    if let Some(date) = date.filter(|d| d.len() == 10 && d.bytes().all(|b| b.is_ascii_digit() || b == b'-')) {
        println!("cargo:rustc-env=MOSIO_BUILD_DATE={date}");
    }
}
