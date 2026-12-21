//! How a page reaches a requested frame: the canonical replay from frame 0 (with progress on stderr when asked), or a
//! direct seek for scenes whose picture is a pure function of the frame number (`"seek": "direct"`, `--direct`).

use super::{ScenePage, render_error};
use anyhow::Result;
use std::time::{Duration, Instant};

impl ScenePage<'_> {
    /// Seek straight to each requested frame, in the order asked, with no replay from frame 0 (`"seek": "direct"` on
    /// the scene, or `--direct`): one heavy frame late in a long scene costs one frame, not every frame before it. For
    /// scenes whose picture is a pure function of the frame number. A scene the runtime sees using the clock, rAF,
    /// timers or RNG after load (`why`) is replayed anyway: its direct frame would not be the rendered one. Only single
    /// frames use it; renders keep the canonical history.
    pub fn direct_seek(&mut self) {
        self.direct = true;
    }

    /// A direct seek that finds the scene stateful fails with `E_STATEFUL_SLICE` instead of replaying from frame 0, so
    /// the export can render that scene on one page rather than replaying it once per page.
    pub fn bail_on_stateful(&mut self) {
        self.bail_stateful = true;
    }

    /// Whether frames are still seeked directly (false once a stateful scene fell back to replay).
    pub fn seeks_directly(&self) -> bool {
        self.direct && self.why.is_empty()
    }

    /// While skipped frames are replayed, print `mosio: scene 'S' frame F: replaying frame G of F ...` to stderr every
    /// few seconds, so a long replay before one still is visibly working.
    pub fn replay_progress(&mut self) {
        self.progress = true;
    }

    /// Move the page to scene-local frame `f` without decoding the capture (cheap probing with `eval`).
    pub fn advance(&mut self, f: u32) -> Result<()> {
        let consecutive = self.sequential && self.last.map_or(f == 0, |l| f == l + 1);
        let direct = !consecutive && self.seeks_directly();
        if !consecutive && self.direct && !direct && self.bail_stateful && !self.why.is_empty() {
            // the page already knows the scene is stateful (it showed clock/rAF/timer/RNG use at load): do not replay it here
            return Err(render_error("E_STATEFUL_SLICE", &self.ctx.id, Some(f), format!("uses {}", self.why.join(", "))));
        }
        if !consecutive && self.direct && !direct && !self.told_replay {
            self.told_replay = true;
            eprintln!(
                "mosio: scene '{}' uses {} after load, so it cannot seek directly; replaying from frame 0",
                self.ctx.id,
                self.why.join(", ")
            );
        }
        if !consecutive && !direct {
            if !(self.sequential && self.last.is_none_or(|l| f > l)) {
                self.load()?;
            }
            let from = self.last.map_or(0, |l| l + 1);
            let (t0, mut said) = (Instant::now(), Instant::now());
            for g in from..f {
                self.seek_with(g, self.fast_replay && g < self.png_floor)?;
                self.times.replayed_frames += 1;
                if self.progress && said.elapsed() >= Duration::from_secs(3) {
                    said = Instant::now();
                    eprintln!(
                        "mosio: scene '{}' frame {f}: replaying frame {g} of {f} from frame {from} ({:.0} s){}",
                        self.ctx.id,
                        t0.elapsed().as_secs_f64(),
                        if self.direct {
                            ""
                        } else {
                            "; a scene whose picture depends only on the frame can seek directly: \"seek\": \"direct\" or --direct"
                        }
                    );
                }
            }
        }
        if direct {
            // GSAP records per-tween state when a tween first renders: seek the frames where tweens before `f` start
            // (each one a frame a sequential render visits too, captured cheaply) so they initialise as in a render
            let from = self.last.map_or(0, |l| l + 1);
            let warm = self.page().eval(&format!("window.__mosio._warmFrames({f})"), Duration::from_secs(10))?;
            for g in warm.as_array().into_iter().flatten().filter_map(serde_json::Value::as_u64) {
                if let Ok(g) = u32::try_from(g)
                    && g >= from
                    && g < f
                {
                    self.seek_with(g, crate::cdp::BEGIN_FRAME_CONTROL)?;
                    self.times.replayed_frames += 1;
                }
            }
            self.advance_to(f)?;
            if !self.why.is_empty() {
                // the scene showed clock/rAF/timer/RNG use: the direct frame may differ from the rendered one
                if self.bail_stateful {
                    return Err(render_error("E_STATEFUL_SLICE", &self.ctx.id, Some(f), format!("uses {}", self.why.join(", "))));
                }
                self.told_replay = true;
                eprintln!(
                    "mosio: scene '{}' uses {} after load, so it cannot seek directly; replaying from frame 0",
                    self.ctx.id,
                    self.why.join(", ")
                );
                self.load()?;
                return self.advance(f);
            }
            return Ok(());
        }
        self.advance_to(f)
    }

    /// Seek the page to `f` (with motion blur when the scene has it), after any replay.
    fn advance_to(&mut self, f: u32) -> Result<()> {
        if self.blur.is_some() {
            let plan = self.page().eval(&format!("window.__mosio._blurPlan({f})"), Duration::from_secs(10))?;
            let subs = crate::motion_blur::subs_of(&plan).map_err(|e| render_error("E_MOTION_BLUR", &self.ctx.id, Some(f), e))?;
            if !subs.is_empty() {
                return self.seek_blurred(f, &subs);
            }
        }
        self.seek(f)
    }
}
