//! The parts of toolchain.lock.json that `mosio setup` installs, as they apply to this platform.

use super::error::Result;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// The lock that ships inside the binary: the fallback when no lock file sits next to it (install.sh, a bare download).
pub(crate) const EMBEDDED: &str = include_str!("../../../../toolchain.lock.json");

/// The platform name the lock uses for `emoji.platforms` (Node's `process.platform`).
pub(crate) const NODE_OS: &str = if cfg!(windows) {
    "win32"
} else if cfg!(target_os = "macos") {
    "darwin"
} else {
    "linux"
};

#[derive(Debug, Deserialize)]
pub(crate) struct Chrome {
    pub version: String,
    pub url: String,
    /// Byte-identical copies of the zip, tried in order after `url` fails (network, HTTP or checksum).
    #[serde(default)]
    pub mirrors: Vec<String>,
    pub zip_sha256: String,
    pub binary_relpath: String,
    pub binary_sha256: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Pinned {
    pub url: String,
    pub binary_sha256: String,
    pub gz_sha256: Option<String>,
    pub zip_sha256: Option<String>,
    pub member: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Licence {
    pub url: String,
    pub sha256: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Ffmpeg {
    pub version: String,
    pub archive: Option<String>,
    pub ffmpeg: Pinned,
    pub ffprobe: Pinned,
    pub license_file: Licence,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Font {
    pub family: String,
    pub file: String,
    pub file_sha256: String,
    pub url: String,
    pub version: String,
    pub license: String,
    pub license_file: Licence,
    pub platforms: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Library {
    pub version: String,
    pub tarball: String,
    pub tarball_sha256: String,
    pub file_in_tarball: String,
    pub file_at: Option<String>,
    pub file_sha256: String,
    pub extract_dirs: Option<Vec<String>>,
}

impl Library {
    /// The file `mosio` looks for below `lib/<name>@<version>/`.
    pub(crate) fn file(&self) -> String {
        self.file_at.clone().unwrap_or_else(|| self.file_in_tarball.rsplit('/').next().unwrap_or_default().to_string())
    }
}

#[derive(Debug)]
pub(crate) struct Lock {
    pub chrome: Chrome,
    pub ffmpeg: Ffmpeg,
    /// First line of `ffmpeg -version` of the pinned Debian package (an already installed one is accepted).
    pub debian_ffmpeg_line: String,
    pub font: Font,
    pub emoji: Option<Font>,
    pub libraries: BTreeMap<String, Library>,
}

impl Lock {
    pub(crate) fn parse(json: &str) -> Result<Lock> {
        let v: Value = serde_json::from_str(json)?;
        Ok(Lock {
            chrome: serde_json::from_value(crate::doctor::lock_for_host(&v, "chrome_headless_shell"))?,
            ffmpeg: serde_json::from_value(crate::doctor::lock_for_host(&v, "ffmpeg.static"))?,
            debian_ffmpeg_line: v["ffmpeg"]["version_line"].as_str().unwrap_or_default().to_string(),
            font: serde_json::from_value(v["fonts"]["download"].clone())?,
            emoji: match v["fonts"].get("emoji") {
                Some(e) => Some(serde_json::from_value::<Font>(e.clone())?)
                    .filter(|e| e.platforms.as_ref().is_none_or(|p| p.iter().any(|x| x == NODE_OS))),
                None => None,
            },
            libraries: serde_json::from_value(v.get("libraries").cloned().unwrap_or(Value::Null)).unwrap_or_default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_lock_parses_for_this_platform() {
        let l = Lock::parse(EMBEDDED).expect("lock parses");
        assert!(l.chrome.url.starts_with("https://"));
        assert_eq!(l.chrome.zip_sha256.len(), 64);
        assert_eq!(l.font.family, "Inter");
        assert!(l.libraries.contains_key("gsap"));
        assert_eq!(l.libraries["gsap"].file(), "gsap.min.js");
        assert_eq!(l.libraries["three"].file(), "build/three.module.js");
        assert_eq!(l.emoji.is_some(), cfg!(target_os = "linux"));
    }

    #[test]
    fn a_broken_lock_is_a_typed_error() {
        let e = Lock::parse("{\"chrome_headless_shell\": 3}").expect_err("must fail");
        assert!(e.to_string().starts_with("toolchain.lock.json:"), "{e}");
    }
}
