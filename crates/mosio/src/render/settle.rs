//! A frame that shows a `<video>`: composite the page until the sought pictures are on the compositor, then capture.
//!
//! Chromium hands a video's pictures to the display compositor from a thread of its own, and only while the element is
//! drawn, which it learns from a composited frame. A picture that is offered before that, or while the one before it is
//! not acknowledged, is refused and not offered again, so on a busy machine the capture shows the video empty or a
//! picture late. `seeked` says nothing about this: the picture is decoded by then, not handed over.
//!
//! `_handover` (runtime.js) offers the pictures again, and makes each video's surface take part in the next BeginFrame:
//! the display draws that one only after the surface answered, and the answer comes behind every offer and every
//! acknowledgement sent before it. A BeginFrame can also be given up without a draw, when a late answer to the one before
//! is taken for its own; its reply looks like that of a page without changes. So a pass alone proves nothing: the damage
//! that a new picture causes is looked for, and a capture that comes back without an image is taken again.
//!
//! All of that needs the video's surface to exist, and it is made in the background after the page loaded. So the first
//! time a video is drawn, [`ScenePage::prove`] looks for the damage that a new picture of it, and nothing else, causes.

use super::{ScenePage, render_error};
use anyhow::{Result, bail};
use serde_json::json;
use std::time::{Duration, Instant};

/// BeginFrames before the capture, counted from the one in which the last sought picture reached the video's thread. The
/// first draws the element and shows any picture still unacknowledged; the second brings that acknowledgement, so the
/// offer after it is not refused.
const PASSES: u32 = 2;

/// Passes after which a new picture that caused no damage is taken for one that nobody can see (covered or clipped).
const UNSEEN: u32 = 5;

/// Rounds of captures tried, 5 ms apart, before a frame fails.
const CAPTURES: u32 = 200;

/// How long, and in how many turns at least, [`ScenePage::prove`] looks for a picture. A video that another element
/// covers or clips away causes no damage, so finding none is no error; the time is spent once per video and page.
const PROVE: (Duration, u32) = (Duration::from_millis(500), 5);

/// What the runtime's `_seek` reply asks of [`ScenePage::settle`] for a frame that can show a video.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Settle {
    /// How many of the frame's videos are drawn for the first time.
    unknown: usize,
    /// Whether a video that may be drawn got a new picture, which changes the screen when it arrives.
    damage: bool,
}

/// The `settle` part of a `_seek` reply: none on a frame without a video.
pub(super) fn wanted(reply: &Result<serde_json::Value>) -> Option<Settle> {
    let s = reply.as_ref().ok()?["settle"].as_object()?;
    Some(Settle { unknown: s["unknown"].as_u64()? as usize, damage: s["damage"].as_bool()? })
}

/// Most passes one frame can take: with [`PASS_MS`] apart they stay between two frames of a 240 fps scene.
const MAX_PASSES: u32 = 2000;

/// Milliseconds between two passes. Chromium counts in whole microseconds and never answers a BeginFrame whose time is
/// not later than the one before it.
const PASS_MS: f64 = 0.002;

/// The BeginFrame time of settling pass `i` (from 0): between the last frame's and the next one's, so `ticks` and with
/// it every later frame time stay what they are without the passes.
fn pass_ticks(ticks: f64, i: u32) -> f64 {
    ticks + PASS_MS * f64::from(i + 1)
}

impl ScenePage<'_> {
    /// Capture frame `f` once its videos show their pictures. Where Chromium has no BeginFrame control (macOS) the
    /// compositor runs on its own and there is nothing to drive.
    pub(super) fn settled_frame(&mut self, f: u32, want: Settle) -> Result<()> {
        if self.free || !crate::cdp::BEGIN_FRAME_CONTROL {
            return self.begin_frame(Some(f), false);
        }
        let mut i = 0;
        if want.unknown > 0 {
            self.prove(f, want.unknown, &mut i)?;
            self.repaint(f, "null")?;
        }
        // passes since the last sought picture was on its way; whether one of them changed the screen, and the last one
        let (mut done, mut seen, mut last) = (0, !want.damage, true);
        loop {
            let waiting = self.offer()?;
            if !waiting.is_empty() {
                done = 0;
            } else if done >= UNSEEN || (done >= PASSES && seen && !last) {
                return self.image(f);
            }
            last = self.pass(f, &waiting, &mut i)?;
            seen |= last;
            done += 1;
        }
    }

    /// One capture that is sure to return an image. Chromium draws whenever one is asked for: a reply without it is a
    /// BeginFrame that was given up, and the image held from before is another frame's.
    fn image(&mut self, f: u32) -> Result<()> {
        let held = self.shot.take();
        for _ in 0..CAPTURES {
            self.probe = false;
            match self.begin_frame(Some(f), false) {
                Err(e) if super::error_code(&e).as_deref() == Some("E_CAPTURE") => std::thread::sleep(Duration::from_millis(5)),
                r => {
                    self.probe = self.probe || held == self.shot;
                    return r;
                }
            }
        }
        bail!(render_error("E_CAPTURE", &self.ctx.id, Some(f), "BeginFrame returned no screenshot"))
    }

    /// Give each of the frame's `new` videos a new picture on a page that is otherwise still, until a pass reports damage
    /// for it: then its surface exists. With several videos one of them can appear late, on its own, during another's
    /// turn; that happens once, so each has to cause damage twice.
    fn prove(&mut self, f: u32, new: usize, i: &mut u32) -> Result<()> {
        let (start, mut turns) = (Instant::now(), 0);
        let mut missing = vec![if new > 1 { 2 } else { 1 }; new];
        while missing.iter().any(|&m| m > 0) && (turns < PROVE.1 || start.elapsed() < PROVE.0) {
            turns += 1;
            for (v, m) in missing.iter_mut().enumerate().filter(|(_, m)| **m > 0) {
                for quiet in 0.. {
                    let waiting = self.offer()?;
                    if !self.pass(f, &waiting, i)? && waiting.is_empty() {
                        break;
                    }
                    if quiet > 50 && start.elapsed() > PROVE.0 {
                        return Ok(());
                    }
                }
                self.repaint(f, &v.to_string())?;
                let mut done = 0;
                while done < 3 {
                    let waiting = self.offer()?;
                    done = if waiting.is_empty() { done + 1 } else { 0 };
                    if self.pass(f, &waiting, i)? {
                        *m -= 1;
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    /// Seek one of the frame's new videos (or, with `null`, all of them back) and wait for what the page starts in reply,
    /// with the errors and the time limit of a frame's own seek.
    fn repaint(&mut self, f: u32, which: &str) -> Result<()> {
        let r = self.page().eval(&format!("window.__mosio._repaint({which})"), super::seek_budget(self.ctx.timeout_ms));
        self.check(r, Some(f))
    }

    /// Offer the frame's pictures to the compositor. Returns the videos whose sought picture cannot be offered yet.
    fn offer(&self) -> Result<Vec<serde_json::Value>> {
        let v = self.page().eval("window.__mosio._handover()", Duration::from_secs(10))?;
        Ok(v.as_array().cloned().unwrap_or_default())
    }

    /// One composite of the page, the `i`th of this frame, with the pictures of `waiting` still on their way. Returns
    /// whether it changed anything on screen.
    fn pass(&self, f: u32, waiting: &[serde_json::Value], i: &mut u32) -> Result<bool> {
        // pictures normally arrive within a pass or two: past that, wait between passes, and not for ever
        if *i >= MAX_PASSES {
            let why = format!("no picture for the compositor from {}", json!(waiting));
            bail!(render_error("E_BARRIER_TIMEOUT", &self.ctx.id, Some(f), why));
        }
        if *i > 20 {
            std::thread::sleep(Duration::from_millis(5));
        }
        let interval = 1000.0 / f64::from(self.ctx.fps);
        let r = self.page().call(
            "HeadlessExperimental.beginFrame",
            json!({ "frameTimeTicks": pass_ticks(self.ticks, *i), "interval": interval, "noDisplayUpdates": false }),
        )?;
        *i += 1;
        Ok(r["hasDamage"] != false)
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_PASSES, Settle, pass_ticks, wanted};
    use serde_json::json;

    #[test]
    fn only_a_frame_with_a_video_settles() {
        let want = |v| wanted(&Ok(v));
        assert_eq!(
            want(json!({ "ok": true, "video": true, "settle": { "unknown": 1, "damage": true } })),
            Some(Settle { unknown: 1, damage: true })
        );
        assert_eq!(want(json!({ "ok": true, "video": true, "settle": null })), None);
        assert_eq!(want(json!({ "ok": true, "video": true })), None);
        assert_eq!(wanted(&Err(anyhow::anyhow!("E_RUNTIME: gone"))), None);
    }

    #[test]
    fn settling_passes_stay_between_two_frames() {
        let (t, step) = (10_000.0, 1000.0 / 240.0);
        let mut last = t;
        for i in 0..MAX_PASSES {
            let p = pass_ticks(t, i);
            assert!(p - last > 0.001 && p < t + step, "pass {i} at {p}");
            last = p;
        }
    }
}
