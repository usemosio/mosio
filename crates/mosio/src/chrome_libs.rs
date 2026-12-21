//! The system libraries the pinned Chromium (chrome-headless-shell) links against, on Linux. A bare Debian or a slim
//! container lacks several of them (libnspr4, libnss3, ...), and then the browser dies before it prints anything but
//! the dynamic loader's "error while loading shared libraries". `mosio doctor` finds them with `ldd` and prints the
//! install command; a render that hits the loader error names the library and points at `mosio doctor`.

use std::path::Path;
use std::process::Command;

/// The finding code of a browser that cannot start because a system library is missing.
pub const CODE: &str = "E_BROWSER_LIBS";

/// soname -> (Debian/Ubuntu package, Fedora/RHEL package, Alpine package).
const PACKAGES: &[(&str, &str, &str, &str)] = &[
    ("libnspr4.so", "libnspr4", "nspr", "nspr"),
    ("libplc4.so", "libnspr4", "nspr", "nspr"),
    ("libplds4.so", "libnspr4", "nspr", "nspr"),
    ("libnss3.so", "libnss3", "nss", "nss"),
    ("libnssutil3.so", "libnss3", "nss-util", "nss"),
    ("libsmime3.so", "libnss3", "nss", "nss"),
    ("libatk-1.0.so.0", "libatk1.0-0", "atk", "atk"),
    ("libatk-bridge-2.0.so.0", "libatk-bridge2.0-0", "at-spi2-atk", "at-spi2-atk"),
    ("libatspi.so.0", "libatspi2.0-0", "at-spi2-core", "at-spi2-core"),
    ("libcups.so.2", "libcups2", "cups-libs", "cups-libs"),
    ("libdbus-1.so.3", "libdbus-1-3", "dbus-libs", "dbus-libs"),
    ("libdrm.so.2", "libdrm2", "libdrm", "libdrm"),
    ("libgbm.so.1", "libgbm1", "mesa-libgbm", "mesa-gbm"),
    ("libxkbcommon.so.0", "libxkbcommon0", "libxkbcommon", "libxkbcommon"),
    ("libX11.so.6", "libx11-6", "libX11", "libx11"),
    ("libxcb.so.1", "libxcb1", "libxcb", "libxcb"),
    ("libXcomposite.so.1", "libxcomposite1", "libXcomposite", "libxcomposite"),
    ("libXdamage.so.1", "libxdamage1", "libXdamage", "libxdamage"),
    ("libXext.so.6", "libxext6", "libXext", "libxext"),
    ("libXfixes.so.3", "libxfixes3", "libXfixes", "libxfixes"),
    ("libXrandr.so.2", "libxrandr2", "libXrandr", "libxrandr"),
    ("libXi.so.6", "libxi6", "libXi", "libxi"),
    ("libxshmfence.so.1", "libxshmfence1", "libxshmfence", "libxshmfence"),
    ("libpango-1.0.so.0", "libpango-1.0-0", "pango", "pango"),
    ("libcairo.so.2", "libcairo2", "cairo", "cairo"),
    ("libasound.so.2", "libasound2", "alsa-lib", "alsa-lib"),
    ("libexpat.so.1", "libexpat1", "expat", "expat"),
    ("libglib-2.0.so.0", "libglib2.0-0", "glib2", "glib"),
    ("libgobject-2.0.so.0", "libglib2.0-0", "glib2", "glib"),
    ("libgio-2.0.so.0", "libglib2.0-0", "glib2", "glib"),
    ("libudev.so.1", "libudev1", "systemd-libs", "eudev-libs"),
    ("libfontconfig.so.1", "libfontconfig1", "fontconfig", "fontconfig"),
    ("libfreetype.so.6", "libfreetype6", "freetype", "freetype"),
];

/// The libraries `ldd` reports as "not found", in its order, without repeats.
pub fn parse_ldd(out: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for l in out.lines() {
        if let Some((name, rest)) = l.trim().split_once("=>")
            && rest.trim() == "not found"
        {
            let n = name.trim().to_string();
            if !v.contains(&n) {
                v.push(n);
            }
        }
    }
    v
}

/// The missing libraries of `chrome` (`None`: `ldd` could not be run, so nothing is known).
pub fn missing(chrome: &Path) -> Option<Vec<String>> {
    let o = Command::new("ldd").arg(chrome).output().ok()?;
    Some(parse_ldd(&String::from_utf8_lossy(&o.stdout)))
}

/// The library named by a dynamic loader error in a browser's stderr
/// ("...: error while loading shared libraries: libnspr4.so: cannot open shared object file: ...").
pub fn from_loader_error(log: &str) -> Option<String> {
    let rest = log.split("error while loading shared libraries: ").nth(1)?;
    let lib = rest.split(':').next()?.trim();
    (!lib.is_empty()).then(|| lib.to_string())
}

/// How to install packages on this host, from /etc/os-release.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Host {
    /// "apt", "dnf", "apk", or None (another distribution)
    pub family: Option<&'static str>,
    /// Debian 13+ / Ubuntu 24.04+: the 64-bit time_t transition renamed several libraries (libasound2t64, ...), and
    /// the old names are only virtual packages there that apt refuses to install
    pub t64: bool,
    /// running as root: no `sudo` (a bare container has none)
    pub root: bool,
}

impl Host {
    pub fn detect() -> Host {
        Host::from_os_release(&std::fs::read_to_string("/etc/os-release").unwrap_or_default(), crate::sandbox::is_root())
    }

    pub fn from_os_release(os_release: &str, root: bool) -> Host {
        let field = |k: &str| {
            os_release.lines().find_map(|l| l.strip_prefix(k)).map(|v| v.trim().trim_matches('"').to_string()).unwrap_or_default()
        };
        let (id, like) = (field("ID="), field("ID_LIKE="));
        let ids: Vec<&str> = id.split_whitespace().chain(like.split_whitespace()).collect();
        let has = |names: &[&str]| ids.iter().any(|i| names.contains(i));
        let family = if has(&["debian", "ubuntu"]) {
            Some("apt")
        } else if has(&["fedora", "rhel", "centos"]) {
            Some("dnf")
        } else if has(&["alpine"]) {
            Some("apk")
        } else {
            None
        };
        let ver: f32 = field("VERSION_ID=").parse().unwrap_or(0.0);
        // Ubuntu derivatives carry their own VERSION_ID; UBUNTU_CODENAME names the base
        let ubuntu_base = field("UBUNTU_CODENAME=");
        let t64 = match id.as_str() {
            "debian" => ver >= 13.0 || ["trixie", "forky", "sid"].contains(&field("VERSION_CODENAME=").as_str()),
            "ubuntu" => ver >= 24.04,
            _ if !ubuntu_base.is_empty() => !["focal", "jammy", "bionic"].contains(&ubuntu_base.as_str()),
            _ => false,
        };
        Host { family, t64, root }
    }
}

/// The Debian/Ubuntu packages the 64-bit time_t transition renamed (old name, new name).
const T64: &[(&str, &str)] = &[
    ("libasound2", "libasound2t64"),
    ("libatk1.0-0", "libatk1.0-0t64"),
    ("libatk-bridge2.0-0", "libatk-bridge2.0-0t64"),
    ("libatspi2.0-0", "libatspi2.0-0t64"),
    ("libcups2", "libcups2t64"),
    ("libglib2.0-0", "libglib2.0-0t64"),
];

fn packages(missing: &[String], col: usize, t64: bool) -> (Vec<&'static str>, Vec<String>) {
    let mut pk: Vec<&'static str> = Vec::new();
    let mut unknown = Vec::new();
    for m in missing {
        match PACKAGES.iter().find(|p| p.0 == m) {
            Some(p) => {
                let mut name = [p.1, p.2, p.3][col];
                if col == 0
                    && t64
                    && let Some(t) = T64.iter().find(|t| t.0 == name)
                {
                    name = t.1;
                }
                if !pk.contains(&name) {
                    pk.push(name);
                }
            }
            None => unknown.push(m.clone()),
        }
    }
    (pk, unknown)
}

/// The install commands for `missing`: this host's package manager first, then the others.
pub fn fix(missing: &[String], host: Host) -> String {
    let su = if host.root { "" } else { "sudo " };
    let cmds = [
        ("apt", 0, format!("{su}apt-get update && {su}apt-get install -y --no-install-recommends")),
        ("dnf", 1, format!("{su}dnf install -y")),
        ("apk", 2, format!("{su}apk add")),
    ];
    let mut order: Vec<_> = cmds.iter().collect();
    order.sort_by_key(|c| Some(c.0) != host.family);
    let mut lines = Vec::new();
    let mut unknown = Vec::new();
    for (i, (name, col, cmd)) in order.iter().enumerate() {
        let (pk, unk) = packages(missing, *col, host.t64 && host.family == Some("apt"));
        unknown = unk;
        if pk.is_empty() {
            continue;
        }
        let label = match *name {
            "apt" => "Debian/Ubuntu",
            "dnf" => "Fedora/RHEL",
            _ => "Alpine",
        };
        let line = format!("{cmd} {}", pk.join(" "));
        lines.push(if i == 0 && host.family.is_some() { line } else { format!("{label}: {line}") });
    }
    if !unknown.is_empty() {
        lines.push(format!("also install the packages that provide: {}", unknown.join(", ")));
    }
    lines.join("\n")
}

/// What `mosio doctor` says on Linux while the browser is not installed yet, so `ldd` has nothing to ask: the detail, and
/// the whole fix in one go (`mosio setup`, then the system libraries every Chromium needs, from the same package list).
/// A package that is already there is skipped by the install command, so listing them all is safe.
pub fn before_setup(host: Host) -> (String, String) {
    let all: Vec<String> = PACKAGES.iter().map(|p| p.0.to_string()).collect();
    let cmd = fix(&all, host).replace('\n', "\n  ");
    (
        "the browser is not installed yet, so its system libraries cannot be checked; a bare Debian, Ubuntu or Docker image usually lacks some".into(),
        format!(
            "run `mosio setup`, then install Chromium's system libraries (one command, it skips what is already installed):\n  {cmd}\nafter that `mosio doctor` lists any that are still missing"
        ),
    )
}

/// The render error for a browser whose stderr shows a missing library.
pub fn launch_error(log: &str) -> Option<anyhow::Error> {
    let lib = from_loader_error(log)?;
    Some(anyhow::anyhow!(
        "{CODE}: Chromium cannot start: the system library {lib} is missing. Run `mosio doctor` for the exact install command"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LDD: &str = "\tlinux-vdso.so.1 (0x00007ffd)\n\
        \tlibnspr4.so => not found\n\
        \tlibnss3.so => not found\n\
        \tlibdl.so.2 => /lib/x86_64-linux-gnu/libdl.so.2 (0x00007f)\n\
        \tlibnspr4.so => not found\n\
        \tlibweird.so.9 => not found\n";

    #[test]
    fn ldd_not_found_lines_become_the_missing_list() {
        assert_eq!(parse_ldd(LDD), ["libnspr4.so", "libnss3.so", "libweird.so.9"]);
        assert!(parse_ldd("\tlibc.so.6 => /lib/libc.so.6 (0x1)\n").is_empty());
    }

    const APT: Host = Host { family: Some("apt"), t64: false, root: false };

    #[test]
    fn the_fix_names_the_host_packages_first() {
        let m = parse_ldd(LDD);
        let f = fix(&m, APT);
        let first = f.lines().next().unwrap();
        assert_eq!(first, "sudo apt-get update && sudo apt-get install -y --no-install-recommends libnspr4 libnss3");
        assert!(f.contains("Fedora/RHEL: sudo dnf install -y nspr nss"), "{f}");
        assert!(f.contains("Alpine: sudo apk add nspr nss"), "{f}");
        assert!(f.ends_with("provide: libweird.so.9"), "{f}");
        assert!(fix(&m, Host { family: Some("dnf"), ..APT }).starts_with("sudo dnf install -y nspr nss\n"));
        assert!(fix(&m, Host::default()).starts_with("Debian/Ubuntu: sudo apt-get"));
        assert!(fix(&m, Host { root: true, ..APT }).starts_with("apt-get update && apt-get install -y --no-install-recommends libnspr4"));
    }

    #[test]
    fn t64_releases_get_the_renamed_packages() {
        let m = vec!["libasound.so.2".to_string(), "libglib-2.0.so.0".to_string(), "libnss3.so".to_string()];
        assert!(
            fix(&m, APT)
                .starts_with("sudo apt-get update && sudo apt-get install -y --no-install-recommends libasound2 libglib2.0-0 libnss3\n")
        );
        let f = fix(&m, Host { t64: true, ..APT });
        assert!(f.lines().next().unwrap().ends_with("libasound2t64 libglib2.0-0t64 libnss3"), "{f}");
        assert!(f.contains("dnf install -y alsa-lib glib2 nss"), "{f}");
    }

    #[test]
    fn before_setup_gives_setup_and_the_install_command_together() {
        let (detail, fix) = before_setup(Host { t64: true, ..APT });
        assert!(detail.contains("not installed yet"), "{detail}");
        assert!(fix.starts_with("run `mosio setup`, then install"), "{fix}");
        assert!(fix.contains("\n  sudo apt-get update && sudo apt-get install -y --no-install-recommends libnspr4 libnss3 "), "{fix}");
        assert!(fix.contains("libasound2t64") && fix.contains("libgbm1") && fix.contains("libxkbcommon0"), "{fix}");
        assert!(!fix.contains("also install the packages that provide"), "every library in the list has a package: {fix}");
        let root = before_setup(Host { root: true, ..APT }).1;
        assert!(root.contains("\n  apt-get update && apt-get install -y"), "{root}");
        assert!(before_setup(Host { family: Some("apk"), ..APT }).1.contains("\n  sudo apk add nspr nss "));
    }

    #[test]
    fn os_release_picks_the_package_manager() {
        let h = |s: &str| Host::from_os_release(s, false);
        assert_eq!(h("ID=debian\nVERSION_ID=\"12\"\nVERSION_CODENAME=bookworm\n"), APT);
        assert!(h("ID=debian\nVERSION_ID=\"13\"\n").t64);
        assert!(!h("ID=ubuntu\nVERSION_ID=\"22.04\"\n").t64);
        assert!(h("ID=ubuntu\nVERSION_ID=\"24.04\"\n").t64);
        assert_eq!(h("ID=linuxmint\nID_LIKE=\"ubuntu debian\"\nVERSION_ID=\"22\"\nUBUNTU_CODENAME=noble\n"), Host { t64: true, ..APT });
        assert_eq!(h("ID=\"rocky\"\nID_LIKE=\"rhel centos fedora\"\n").family, Some("dnf"));
        assert_eq!(h("ID=alpine\n").family, Some("apk"));
        assert_eq!(h("ID=arch\n").family, None);
    }

    #[test]
    fn a_loader_error_becomes_a_typed_render_error() {
        let log = "/root/.mosio/browsers/x/chrome-headless-shell: error while loading shared libraries: libnspr4.so: cannot open shared object file: No such file or directory\n";
        assert_eq!(from_loader_error(log).as_deref(), Some("libnspr4.so"));
        let e = launch_error(log).unwrap().to_string();
        assert!(e.starts_with("E_BROWSER_LIBS: ") && e.contains("libnspr4.so") && e.contains("mosio doctor"), "{e}");
        assert!(launch_error("some crash").is_none());
    }
}
