//! Frame capture where Chromium has no BeginFrame control (macOS).

use super::{ScenePage, render_error};
use anyhow::Result;
use base64::Engine;
use serde_json::json;
use std::time::Instant;

impl ScenePage<'_> {
    /// [`begin_frame`](Self::begin_frame) where Chromium has no BeginFrame control (macOS): the runtime has already
    /// seeked its virtual clock (timers, rAF, WAAPI/CSS animations, media), and `Page.captureScreenshot` waits for a
    /// fresh compositor frame of that state. There is no damage report, so every captured frame is read back
    /// (no probe) and a replayed (`cheap`) frame needs no call at all.
    pub(super) fn screenshot(&mut self, f: Option<u32>, cheap: bool) -> Result<()> {
        if cheap {
            return Ok(());
        }
        let mut p = match self.ctx.capture.strip_prefix("jpeg:") {
            Some(q) => json!({ "format": "jpeg", "quality": q.parse::<u32>().unwrap_or(80) }),
            None => json!({ "format": "png", "optimizeForSpeed": true }),
        };
        p["fromSurface"] = json!(true);
        let tb = Instant::now();
        let r = self.page().call("Page.captureScreenshot", p)?;
        let d = r["data"].as_str().ok_or_else(|| render_error("E_CAPTURE", &self.ctx.id, f, "captureScreenshot returned no image"))?;
        self.times.shot_calls += 1;
        self.times.shot_ms += tb.elapsed().as_secs_f64() * 1000.0;
        self.shot = Some(base64::engine::general_purpose::STANDARD.decode(d)?.into());
        self.probe = false;
        self.damaged_after_shot = false;
        self.last_damage = f;
        Ok(())
    }
}
