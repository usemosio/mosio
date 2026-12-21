//! Parts of every scene cache key that come from the machine rather than the project: the engine build that renders and
//! the system fonts the browser can fall back to. Both are computed once per process.
//!
//! The renderer fingerprint (`render::renderer_fingerprint`) covers Chromium, its flags, the runtime and the embedded
//! libraries, but not the Rust code around them (capture, transition blending, encoding glue) and not the fonts installed
//! on the machine. A change to either can change pixels, so either one must make a miss, never a stale hit.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// The engine build: its version plus the BLAKE3 of the running executable (remembered per version of the file, so it is
/// hashed once per build). Any rebuild is a new engine; a binary that cannot be read is keyed by its version alone.
pub fn engine_id() -> &'static str {
    static ID: LazyLock<String> = LazyLock::new(|| {
        if let Some(id) = std::env::var("MOSIO_ENGINE_ID").ok().filter(|v| !v.is_empty()) {
            return id; // tests that compare keys across two binaries of one build
        }
        let exe = std::env::current_exe().ok();
        let digest = exe
            .and_then(|exe| crate::binid::remembered("blake3", &exe, || crate::cache::hash_file(&exe)).ok())
            .map(|d| d[..16].to_string())
            .unwrap_or_else(|| "unknown".into());
        format!("{}+{digest}", env!("CARGO_PKG_VERSION"))
    });
    &ID
}

/// The fonts the browser can see besides the project's own: each font file of the system and user font directories (and
/// of a `FONTCONFIG_FILE`'s `<dir>`s) by path, size and modification time, plus that file's text. Installing, removing or
/// updating a font changes it. Metadata only: no font is read.
pub fn system_fonts() -> &'static str {
    static FP: LazyLock<String> = LazyLock::new(|| fingerprint(&font_dirs(), fontconfig_text().as_deref()));
    &FP
}

fn fontconfig_text() -> Option<String> {
    std::env::var_os("FONTCONFIG_FILE").and_then(|f| std::fs::read_to_string(f).ok())
}

fn font_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
    if cfg!(target_os = "macos") {
        dirs.extend(["/System/Library/Fonts", "/Library/Fonts"].map(PathBuf::from));
        dirs.extend(home.iter().map(|h| h.join("Library/Fonts")));
    } else if cfg!(windows) {
        let win = std::env::var_os("WINDIR").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
        dirs.push(win.join("Fonts"));
        dirs.extend(std::env::var_os("LOCALAPPDATA").map(|l| PathBuf::from(l).join(r"Microsoft\Windows\Fonts")));
    } else {
        dirs.extend(["/usr/share/fonts", "/usr/local/share/fonts"].map(PathBuf::from));
        dirs.extend(home.iter().flat_map(|h| [h.join(".fonts"), h.join(".local/share/fonts")]));
        dirs.extend(std::env::var_os("XDG_DATA_HOME").map(|x| PathBuf::from(x).join("fonts")));
    }
    if let Some(text) = fontconfig_text() {
        dirs.extend(config_dirs(&text));
    }
    dirs
}

/// The `<dir>` entries of a fontconfig file (`mosio setup` writes one that adds the downloaded fonts).
fn config_dirs(text: &str) -> Vec<PathBuf> {
    text.split("<dir").skip(1).filter_map(|rest| Some(PathBuf::from(rest.split_once('>')?.1.split_once("</dir>")?.0.trim()))).collect()
}

const FONT_EXT: &[&str] = &["ttf", "otf", "ttc", "otc", "woff", "woff2", "pfb", "pfa", "dfont", "pcf", "gz"];
/// Bounds the walk on a machine with an unusual font tree; the count itself is part of the fingerprint.
const MAX_FILES: usize = 100_000;

fn fingerprint(dirs: &[PathBuf], config: Option<&str>) -> String {
    let mut lines = Vec::new();
    for d in dirs {
        walk(d, 0, &mut lines);
    }
    lines.sort();
    lines.dedup();
    let mut h = blake3::Hasher::new();
    h.update(config.unwrap_or("").as_bytes());
    for l in &lines {
        h.update(l.as_bytes());
        h.update(b"\n");
    }
    h.finalize().to_hex()[..16].to_string()
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<String>) {
    if depth > 8 || out.len() >= MAX_FILES {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        // a symlinked font (common on Linux distributions) counts by what it points at
        let Ok(m) = std::fs::metadata(&p) else { continue };
        if m.is_dir() {
            walk(&p, depth + 1, out);
        } else if m.is_file() && p.extension().and_then(|x| x.to_str()).is_some_and(|x| FONT_EXT.contains(&x.to_ascii_lowercase().as_str()))
        {
            let mtime = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
            out.push(format!("{}|{}|{}", p.display(), m.len(), mtime));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adding_or_changing_a_font_changes_the_fingerprint() {
        let d = tempfile::tempdir().unwrap();
        let dirs = [d.path().to_path_buf()];
        let empty = fingerprint(&dirs, None);
        std::fs::write(d.path().join("readme.txt"), "not a font").unwrap();
        assert_eq!(fingerprint(&dirs, None), empty, "only font files count");
        std::fs::create_dir(d.path().join("sub")).unwrap();
        std::fs::write(d.path().join("sub/A.ttf"), "font v1").unwrap();
        let one = fingerprint(&dirs, None);
        assert_ne!(one, empty);
        std::fs::write(d.path().join("sub/A.ttf"), "font v2 longer").unwrap();
        assert_ne!(fingerprint(&dirs, None), one);
        assert_ne!(fingerprint(&dirs, Some("<fontconfig/>")), fingerprint(&dirs, None));
    }

    #[test]
    fn fontconfig_dirs_are_read() {
        let t = "<fontconfig><dir>/opt/a</dir>\n<dir prefix=\"xdg\"> fonts </dir><include>x</include></fontconfig>";
        assert_eq!(config_dirs(t), [PathBuf::from("/opt/a"), PathBuf::from("fonts")]);
    }

    #[test]
    fn the_engine_id_names_this_build() {
        assert!(engine_id().starts_with(env!("CARGO_PKG_VERSION")));
    }
}
