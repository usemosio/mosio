//! Which failures are worth a report. Edit the lists below to widen or narrow what is sent; each entry is one line.
//!
//! The rule: report what the *program* got wrong or what broke underneath it (internal errors, the browser, the
//! renderer, FFmpeg, IO). Never report a verdict on the user's *input*: a project that fails `mosio check`, a bad flag, a
//! missing file argument, a scene that does not lint. Warnings (`W_*`) are never sent. `E_PANIC` is not here on purpose:
//! panics are captured at the panic site, with a backtrace, by the panic integration, so the later `E_PANIC` result would
//! be a duplicate.

/// Codes reported exactly.
pub const REPORT_CODES: &[&str] = &[
    "E_INTERNAL",        // anything that reached the top level without a typed code
    "E_IO",              // filesystem or socket failure in the agent host
    "E_RENDER",          // an unclassified render failure
    "E_CDP_TIMEOUT",     // Chromium stopped answering
    "E_MEDIA_TIMEOUT",   // an FFmpeg/ffprobe job hung
    "E_TIMEOUT",         // an agent host operation timed out
    "E_PROVIDER_SPAWN",  // the agent host could not start its provider process
    "E_STUDIO_START",    // `mosio studio` could not start the host
    "E_MCP_AGENT_START", // `mosio mcp` could not start mosio-agent
];

/// Codes reported by prefix (the whole family).
pub const REPORT_PREFIXES: &[&str] = &[
    "E_BROWSER_",  // E_BROWSER_CRASHED, _MISSING, _MISMATCH, _SANDBOX_USERNS
    "E_RENDERER_", // E_RENDERER_CRASHED
    "E_FFMPEG_",   // E_FFMPEG_MISSING, ...
    "E_ENCODE",    // the encoder stopped
    "E_BLENDER_",  // E_BLENDER_CRASHED, _LAUNCH, _RENDER, ...
];

/// Codes never reported, even when a prefix above matches.
pub const NEVER_REPORT: &[&str] = &[
    "E_PANIC",           // captured at the panic site
    "E_CANCELLED",       // the user (or SIGTERM) stopped it
    "E_BLENDER_MISSING", // an optional tool that is simply not installed
    "E_BLENDER_VERSION",
    "E_RENDERER_PROFILE", // project configuration (renderer profile in mosio.json), not a renderer fault
];

/// True when a top-level failure with this code should be reported.
pub fn is_reportable(code: &str) -> bool {
    code.starts_with("E_")
        && !NEVER_REPORT.contains(&code)
        && (REPORT_CODES.contains(&code) || REPORT_PREFIXES.iter().any(|p| code.starts_with(p)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn internal_and_infrastructure_failures_are_reported() {
        for c in [
            "E_INTERNAL",
            "E_IO",
            "E_BROWSER_CRASHED",
            "E_BROWSER_MISSING",
            "E_RENDERER_CRASHED",
            "E_FFMPEG_MISSING",
            "E_ENCODE",
            "E_CDP_TIMEOUT",
            "E_BLENDER_CRASHED",
        ] {
            assert!(is_reportable(c), "{c}");
        }
    }

    #[test]
    fn user_input_failures_are_not_reported() {
        for c in [
            "E_NOT_A_PROJECT",
            "E_USAGE",
            "E_FRAME_RANGE",
            "E_UNKNOWN_SCENE",
            "E_MANIFEST",
            "E_SCENE_READ",
            "E_FORMAT_VERSION",
            "E_REVISION_CONFLICT",
            "E_RENDER_ID",
            "E_RENDER_KIND",
            "E_RENDERER_PROFILE",
        ] {
            assert!(!is_reportable(c), "{c}");
        }
    }

    #[test]
    fn warnings_cancels_panics_and_non_codes_are_never_reported() {
        for c in ["W_TREE_CHANGED_DURING_RENDER", "W_ANYTHING", "E_CANCELLED", "E_PANIC", "E_BLENDER_MISSING", "", "INTERNAL", "e_internal"]
        {
            assert!(!is_reportable(c), "{c}");
        }
    }
}
