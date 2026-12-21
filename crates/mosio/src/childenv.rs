//! The environment of the programs that handle project content: Chromium (it runs the scenes' HTML and scripts),
//! FFmpeg and ffprobe (they decode the project's media). They get an allowlist of mosio's environment, never all of
//! it: mosio runs with the user's environment, which can hold API keys and tokens, and a page or a media file that
//! exploits one of these programs must not find them (docs/SECURITY.md: the renderer environment holds no
//! credentials). What is kept is what they need to start and find fonts, temporary space, the locale and a GPU.

use std::ffi::{OsStr, OsString};
use std::process::Command;

/// Kept by name (compared without case on Windows, where names are case-insensitive).
const KEEP: &[&str] = &[
    // every platform
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LANGUAGE",
    "TZ",
    "TMPDIR",
    "TMP",
    "TEMP",
    // fonts (mosio sets FONTCONFIG_FILE for its own fonts; libass and Chromium read it)
    "FONTCONFIG_FILE",
    "FONTCONFIG_PATH",
    "FONTCONFIG_SYSROOT",
    // Linux desktop and libraries
    "XDG_RUNTIME_DIR",
    "XDG_CACHE_HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_DATA_DIRS",
    "XDG_CONFIG_DIRS",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
    "LD_LIBRARY_PATH",
    "CHROME_DEVEL_SANDBOX",
    // GPUs and hardware encoders
    "DRI_PRIME",
    "GALLIUM_DRIVER",
    "VDPAU_DRIVER",
    "CUDA_VISIBLE_DEVICES",
    "NVIDIA_VISIBLE_DEVICES",
    "NVIDIA_DRIVER_CAPABILITIES",
    // Windows
    "SYSTEMROOT",
    "WINDIR",
    "SYSTEMDRIVE",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "PROGRAMW6432",
    "COMMONPROGRAMFILES",
    "COMMONPROGRAMFILES(X86)",
    "PATHEXT",
    "COMSPEC",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
    "OS",
    // macOS
    "__CF_USER_TEXT_ENCODING",
];

/// Kept by prefix: locale categories and graphics driver settings (Mesa, NVIDIA, Vulkan, VA-API).
const KEEP_PREFIX: &[&str] = &["LC_", "MESA_", "LIBGL_", "__GL_", "__NV_", "__EGL_", "__GLX_", "VK_", "LIBVA_"];

/// Whether a variable of mosio's environment is passed on.
pub fn keep(name: &OsStr) -> bool {
    let Some(n) = name.to_str() else { return false };
    let n = n.to_ascii_uppercase();
    KEEP.contains(&n.as_str()) || KEEP_PREFIX.iter().any(|p| n.starts_with(p))
}

/// The allowlisted part of mosio's environment.
pub fn vars() -> Vec<(OsString, OsString)> {
    std::env::vars_os().filter(|(k, _)| keep(k)).collect()
}

/// Give `cmd` only the allowlisted environment. Call it before any `cmd.env(..)` of the caller's own (it clears them).
pub fn apply(cmd: &mut Command) -> &mut Command {
    cmd.env_clear().envs(vars())
}

/// `program` (FFmpeg, ffprobe) with only the allowlisted environment.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut c = Command::new(program);
    apply(&mut c);
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_are_dropped_and_what_the_tools_need_is_kept() {
        for k in [
            "OPENAI_API_KEY",
            "ANTHROPIC_API_KEY",
            "AWS_SECRET_ACCESS_KEY",
            "GITHUB_TOKEN",
            "MOSIO_REMOTE_TOKEN",
            "SSH_AUTH_SOCK",
            "HTTP_PROXY",
        ] {
            assert!(!keep(OsStr::new(k)), "{k}");
        }
        for k in [
            "PATH",
            "HOME",
            "LC_ALL",
            "FONTCONFIG_FILE",
            "MESA_LOADER_DRIVER_OVERRIDE",
            "__NV_PRIME_RENDER_OFFLOAD",
            "SystemRoot",
            "windir",
        ] {
            assert!(keep(OsStr::new(k)), "{k}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_child_sees_only_the_allowlist() {
        // the variable is set for the child as mosio's own environment would hold it: inherited unless cleared
        let mut c = Command::new("/usr/bin/env");
        c.env("FAKE_PROVIDER_API_KEY", "sk-not-real").env("PATH", "/usr/bin:/bin");
        apply(&mut c);
        let out = String::from_utf8(c.output().unwrap().stdout).unwrap();
        assert!(!out.contains("FAKE_PROVIDER_API_KEY"), "{out}");
        let names: Vec<&str> = out.lines().filter_map(|l| l.split_once('=').map(|(k, _)| k)).collect();
        assert!(names.iter().all(|k| keep(OsStr::new(k))), "{names:?}");
    }
}
