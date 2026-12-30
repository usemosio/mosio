//! The frame on which a `<video>` comes on screen: composite the reveal before the capture.
//!
//! Chromium hands a video's pictures to the display compositor on a path of its own, and only while the element is
//! drawn, which it learns from a composited frame. So the BeginFrame that first draws a video (its clip starts, it fades
//! in) races with the hand-over of its picture: on a busy machine the capture shows the video empty, and the next frame
//! can show this frame's picture, because a new one is refused until the late one was displayed. `seeked` says nothing
//! about this: the picture is decoded by then, not handed over.

use super::ScenePage;
use anyhow::Result;
use serde_json::json;
use std::time::Duration;

/// BeginFrames before the capture. The first one draws the element, which makes Chromium hand its picture over; the
/// second one goes through the page's compositor thread behind that hand-over, so it has arrived when the capture runs.
const PASSES: u32 = 2;

/// Whether the runtime's `_seek` reply asks for [`ScenePage::settle`]: a video came on screen on this frame.
pub(super) fn wanted(reply: &Result<serde_json::Value>) -> bool {
    reply.as_ref().is_ok_and(|v| v["settle"].as_bool() == Some(true))
}

/// The BeginFrame time of settling pass `i` (from 0): between the last frame's and the next one's, so `ticks` and with
/// it every later frame time stay what they are without the passes.
fn pass_ticks(ticks: f64, interval: f64, i: u32) -> f64 {
    ticks + interval * f64::from(i + 1) / f64::from(PASSES + 1)
}

impl ScenePage<'_> {
    /// Composite the page as it is, without reading it back, until a video that came on screen has its picture there.
    /// Where Chromium has no BeginFrame control (macOS) the compositor runs on its own and there is nothing to drive.
    pub(super) fn settle(&self) -> Result<()> {
        if self.free || !crate::cdp::BEGIN_FRAME_CONTROL {
            return Ok(());
        }
        let interval = 1000.0 / f64::from(self.ctx.fps);
        for i in 0..PASSES {
            self.page().eval("window.__mosio._pump()", Duration::from_secs(10))?;
            let ticks = pass_ticks(self.ticks, interval, i);
            self.page().call(
                "HeadlessExperimental.beginFrame",
                json!({ "frameTimeTicks": ticks, "interval": interval, "noDisplayUpdates": false }),
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{PASSES, pass_ticks, wanted};
    use serde_json::json;

    #[test]
    fn only_a_frame_that_reveals_a_video_settles() {
        assert!(wanted(&Ok(json!({ "ok": true, "video": true, "settle": true }))));
        assert!(!wanted(&Ok(json!({ "ok": true, "video": true, "settle": false }))));
        assert!(!wanted(&Ok(json!({ "ok": true, "video": true }))));
        assert!(!wanted(&Err(anyhow::anyhow!("E_RUNTIME: gone"))));
    }

    #[test]
    fn settling_passes_stay_between_two_frames() {
        let (t, step) = (10_000.0, 1000.0 / 30.0);
        let mut last = t;
        for i in 0..PASSES {
            let p = pass_ticks(t, step, i);
            assert!(p > last && p < t + step, "pass {i} at {p}");
            last = p;
        }
    }
}
