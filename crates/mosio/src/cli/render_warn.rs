//! Warnings of a render that did not run in the mode it was asked for (or defaulted to).

use crate::export;
use serde_json::{Value, json};

/// The warning for a render that fell back from the mode it was asked for (or defaulted to): which mode ran, why, and
/// how to avoid it.
pub(crate) fn fallback_warning(requested: &str, used: &str, why: &str, fix: &str) -> Value {
    json!({ "code": "W_CAPTURE_FALLBACK",
        "message": format!("--capture {requested}: rendered with {used} instead: {why}"), "fix": fix })
}

/// Whether a screenshot render of a captions timeline takes the scene pipeline with captions burned at the end: the
/// JPEG pipe (high) of a project whose pictures are its scenes. `png` (lossless) and anything with footage under
/// the HTML stay on the hybrid path, whose layers are transparent PNG.
pub(super) fn burns_captions(capture: &str, has_captions: bool, scene_pictures: bool) -> bool {
    capture.starts_with("jpeg:") && has_captions && scene_pictures
}

/// A warning as it happens: a progress event when the render streams them, else a line on stderr.
pub(super) fn warn_stderr(w: &Value, emit: Option<&export::Progress>) {
    match emit {
        Some(e) => (e.0)(json!({ "event": "warning", "code": w["code"], "message": w["message"] })),
        None => eprintln!("warning: {} (fix: {})", w["message"].as_str().unwrap_or(""), w["fix"].as_str().unwrap_or("")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn master_with_captions_and_transitions_takes_the_jpeg_pipe() {
        assert!(burns_captions("jpeg:95", true, true));
        assert!(!burns_captions("png", true, true), "lossless stays exact");
        assert!(!burns_captions("jpeg:95", true, false), "footage under the HTML needs the hybrid path");
        assert!(!burns_captions("jpeg:95", false, true));
    }

    #[test]
    fn a_fallback_names_the_mode_used_why_and_the_fix() {
        let w = fallback_warning("jpeg:95", "png", "a video track", "keep the project to scenes, audio tracks and captions (JPEG pipe)");
        assert_eq!(w["code"], "W_CAPTURE_FALLBACK");
        let m = w["message"].as_str().unwrap();
        assert!(m.contains("jpeg:95") && m.contains("png") && m.contains("a video track"), "{m}");
        assert!(w["fix"].as_str().unwrap().contains("JPEG pipe"));
    }
}
