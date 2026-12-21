//! The capture a render takes, decided from the project alone before anything renders: no sample render, no probe.

use serde_json::Value;

/// What the project forces, in order: a transparent background needs alpha (png), footage tracks render through the
/// hybrid path whose layers are transparent PNG, else the requested capture.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct PathChoice {
    pub capture: String,
    /// why the capture is not the requested one; None when it is
    pub why: Option<&'static str>,
}

pub(crate) const ALPHA_WHY: &str = "a transparent background needs alpha, which JPEG has none of";
pub(crate) const FOOTAGE_WHY: &str = "footage tracks render through the hybrid path, whose layers are transparent PNG";

/// `requested` is a capture mode (`jpeg:95`, `jpeg:85`, `png`).
pub(crate) fn decide(requested: &str, transparent: bool, footage: bool) -> PathChoice {
    let forced = if transparent {
        Some(ALPHA_WHY)
    } else if footage {
        Some(FOOTAGE_WHY)
    } else {
        None
    };
    match forced {
        Some(why) if requested != "png" => PathChoice { capture: "png".into(), why: Some(why) },
        _ => PathChoice { capture: requested.into(), why: None },
    }
}

/// The `W_CAPTURE_FALLBACK` of a choice that differs from the request.
pub(crate) fn warning(requested: &str, c: &PathChoice) -> Option<Value> {
    let why = c.why?;
    let fix = if why == ALPHA_WHY {
        "render an opaque background if the output does not need alpha"
    } else {
        "keep the project to scenes, audio tracks and captions (no video track, nothing past the last scene) to render without PNG layers"
    };
    Some(super::render_warn::fallback_warning(requested, &c.capture, why, fix))
}

#[cfg(test)]
mod tests {
    use super::*;

    type Row = (&'static str, bool, bool, &'static str, Option<&'static str>);

    #[test]
    fn the_decision_table() {
        // (requested, transparent, footage) -> (capture, why)
        let rows: [Row; 8] = [
            ("jpeg:95", false, false, "jpeg:95", None),
            ("jpeg:85", false, false, "jpeg:85", None),
            ("jpeg:95", true, false, "png", Some(ALPHA_WHY)),
            ("jpeg:95", false, true, "png", Some(FOOTAGE_WHY)),
            ("jpeg:85", true, true, "png", Some(ALPHA_WHY)),
            ("png", true, false, "png", None),
            ("png", false, true, "png", None),
            ("png", false, false, "png", None),
        ];
        for (req, tr, foot, capture, why) in rows {
            let c = decide(req, tr, foot);
            assert_eq!((c.capture.as_str(), c.why), (capture, why), "{req} transparent={tr} footage={foot}");
            assert_eq!(warning(req, &c).is_some(), why.is_some());
        }
        let w = warning("jpeg:95", &decide("jpeg:95", true, false)).unwrap();
        assert_eq!(w["code"], "W_CAPTURE_FALLBACK");
    }
}
