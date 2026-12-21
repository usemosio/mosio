//! The capture a `--quality` stands for, and the quality a finished render had.
//!
//! Two choices: `high` (the default: JPEG q95 screenshots piped to x264) and `fast` (a draft: the same pipe with JPEG
//! q85 and x264 `veryfast`). PNG is never a user choice: it is how transparent output, footage overlays and the
//! determinism reference (`--capture png`) render. `master` = high, `small` = fast and `lossless` = the png reference
//! stay accepted.

use super::*;

/// The capture of `--quality high`: JPEG q95 screenshots piped undecoded into FFmpeg/x264 (docs/RENDER.md).
pub(crate) const MASTER_CAPTURE: &str = "jpeg:95";

/// The capture of `--quality fast`, the draft: JPEG q85, and the x264 preset `veryfast` (`OutputPreset::speed_up_for_draft`).
pub(crate) const DRAFT_CAPTURE: &str = "jpeg:85";

/// The two qualities a user picks between, with the old names mapped on them. `Png` is the `lossless` alias only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Quality {
    Fast,
    High,
    Png,
}

impl Quality {
    /// `fast` and `small` are fast, `high` and `master` are high, `lossless` is the png reference.
    pub(crate) fn parse(q: &str) -> Result<Quality> {
        Ok(match q {
            "fast" | "small" => Quality::Fast,
            "high" | "master" => Quality::High,
            "lossless" => Quality::Png,
            _ => bail!("E_QUALITY: --quality (or $MOSIO_QUALITY) must be fast or high, not {q:?}"),
        })
    }

    /// The name a report uses.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Quality::Fast => "fast",
            Quality::High => "high",
            Quality::Png => "lossless",
        }
    }

    /// The capture mode: fast = [`DRAFT_CAPTURE`], high = [`MASTER_CAPTURE`], the png reference = png.
    pub(crate) fn capture(self) -> &'static str {
        match self {
            Quality::Fast => DRAFT_CAPTURE,
            Quality::High => MASTER_CAPTURE,
            Quality::Png => "png",
        }
    }
}

/// `--quality` as a capture mode (see [`Quality`]).
pub(crate) fn capture_of_quality(q: &str) -> Result<&'static str> {
    Quality::parse(q).map(Quality::capture)
}

/// The quality a render had: the one asked for, whatever capture a fallback moved it to (the warning says that).
pub(super) fn quality_label(asked: &str, o: &export::Opts) -> &'static str {
    match Quality::parse(asked) {
        Ok(q) => q.name(),
        Err(_) if o.capture == DRAFT_CAPTURE => "fast",
        Err(_) if o.capture.starts_with("jpeg:") => "high",
        Err(_) => "custom",
    }
}

/// Sets the capture of `quality` on `o`, and what the render reports as asked for.
pub(super) fn apply_quality(o: &mut export::Opts, quality: &str) -> Result<()> {
    let q = Quality::parse(quality)?;
    o.capture = q.capture().into();
    o.capture_requested = match q {
        Quality::High => "high".into(),
        Quality::Fast => "fast".into(),
        Quality::Png => o.capture.clone(),
    };
    Ok(())
}

/// Per scene, the capture the render used.
pub(super) fn capture_by_scene(p: &project::Project, used: &str) -> Value {
    json!(p.scenes.iter().map(|s| json!({ "scene": s.id, "capture": used })).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_names_are_aliases_of_the_two_qualities() {
        for (q, capture) in
            [("fast", DRAFT_CAPTURE), ("small", DRAFT_CAPTURE), ("high", MASTER_CAPTURE), ("master", MASTER_CAPTURE), ("lossless", "png")]
        {
            assert_eq!(capture_of_quality(q).unwrap(), capture, "{q}");
        }
        assert_eq!(Quality::parse("master").unwrap(), Quality::High);
        assert_eq!(Quality::parse("small").unwrap(), Quality::Fast);
        assert_eq!(MASTER_CAPTURE, "jpeg:95", "high is always jpeg:95");
        assert!(capture_of_quality("png").is_err(), "png is not a user choice");
    }
}
