//! Sticker capture for the fast hybrid path (hybrid/fast): a scene page whose compositor runs freely (no BeginFrame
//! control), so a frame costs the runtime's seek plus a DOM probe, and Chromium reads pixels back only for the part of
//! the page that changed: a screenshot clipped to the bounding box of what paints, with alpha.

use super::{ScenePage, render_error};
use crate::cdp::Browser;
use anyhow::Result;
use serde::Deserialize;
use serde_json::json;
use std::time::{Duration, Instant};

const STICKER_JS: &str = include_str!("sticker.js");

#[derive(Debug, Clone, Deserialize)]
pub struct GlassInfo {
    /// left, top, right, bottom in page pixels
    pub rect: [f64; 4],
    pub sigma: f64,
}

/// What the probe saw at one frame.
#[derive(Debug, Clone, Deserialize)]
pub struct StickerState {
    pub sig: String,
    /// bounding box of the plain overlay (everything but the blended elements)
    pub a: Option<[f64; 4]>,
    pub glass: Vec<GlassInfo>,
    pub blends: Vec<BlendInfo>,
    pub unsup: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BlendInfo {
    pub mode: String,
    #[serde(rename = "box")]
    pub bbox: Option<[f64; 4]>,
}

/// A clipped capture: straight-alpha RGBA of the box at (x, y).
pub struct Shot {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

impl<'b> ScenePage<'b> {
    /// A scene page for sticker capture: the compositor runs freely and `seek` never takes a screenshot.
    pub fn open_free(b: &'b Browser, origin: &str, ctx: super::SceneCtx) -> Result<ScenePage<'b>> {
        Self::open_with(b, origin, ctx, true)
    }

    /// Seek to scene-local frame `f` (the next frame of the run) and probe what the page shows.
    pub fn sticker_state(&mut self, f: u32) -> Result<StickerState> {
        self.advance(f)?;
        let t = Instant::now();
        let v = self.page().eval(&format!("{STICKER_JS};JSON.stringify(window.__stk.scan())"), Duration::from_secs(30));
        let v = v.map_err(|e| render_error("E_STICKER", &self.ctx.id, Some(f), format!("{e:#}")))?;
        self.times.idle_ms += t.elapsed().as_secs_f64() * 1000.0;
        let s = v.as_str().ok_or_else(|| render_error("E_STICKER", &self.ctx.id, Some(f), "probe returned no state"))?;
        serde_json::from_str(s).map_err(|e| render_error("E_STICKER", &self.ctx.id, Some(f), e))
    }

    /// One clipped screenshot of layer `kind` ("A" plain overlay, "M" glass shapes, "B" blended element `idx`), the box
    /// being whole even pixels inside the page.
    pub fn sticker_shot(&mut self, kind: &str, idx: usize, bx: [i64; 4], f: u32) -> Result<Shot> {
        use base64::Engine;
        let [x0, y0, x1, y1] = bx;
        let page = self.page();
        page.eval(&format!("window.__stk.prep('{kind}',{idx})"), Duration::from_secs(10))?;
        let r = page.call(
            "Page.captureScreenshot",
            json!({ "format": "png", "fromSurface": true, "optimizeForSpeed": true, "captureBeyondViewport": false,
                "clip": { "x": x0, "y": y0, "width": x1 - x0, "height": y1 - y0, "scale": 1 } }),
        );
        let _ = page.eval("window.__stk.restore()", Duration::from_secs(10));
        let r = r?;
        self.times.shot_calls += 1;
        let d =
            r["data"].as_str().ok_or_else(|| render_error("E_CAPTURE", &self.ctx.id, Some(f), "captureScreenshot returned no image"))?;
        let png = base64::engine::general_purpose::STANDARD.decode(d)?;
        let (rgba, w, h) = super::decode_image(&png).map_err(|e| render_error("E_CAPTURE", &self.ctx.id, Some(f), e))?;
        if (w as i64, h as i64) != (x1 - x0, y1 - y0) {
            anyhow::bail!(render_error("E_CAPTURE", &self.ctx.id, Some(f), format!("sticker {w}x{h}, expected {}x{}", x1 - x0, y1 - y0)));
        }
        Ok(Shot { x: x0 as u32, y: y0 as u32, w, h, rgba })
    }

    /// Chromium screenshots taken so far by this page.
    pub fn shots(&self) -> u64 {
        self.times.shot_calls
    }
}
