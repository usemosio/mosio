//! Sticker runs: one sequential pass of a scene in Chromium (a freely running page), keeping for every frame the set of
//! stickers that make up its overlay. A frame the probe finds unchanged reuses the previous frame's set and costs no
//! capture; a changed frame captures only the bounding box of what paints, with alpha, and identical pixels share one
//! sticker.

use super::super::*;
use super::blend::{Mode, Sticker};
use std::collections::HashMap;

/// One glass panel: the rectangle whose backdrop is blurred and the sticker holding its shape (alpha).
#[derive(Debug, Clone)]
pub struct GlassUse {
    pub rect: (usize, usize, usize, usize),
    pub sigma: f32,
    pub mask: u32,
}

#[derive(Debug, Default, Clone)]
pub struct FrameSet {
    /// the plain overlay
    pub a: Option<u32>,
    pub glass: Vec<GlassUse>,
    pub blends: Vec<(Mode, u32)>,
    /// effects the native path cannot do at this frame (the window falls back to the hybrid path)
    pub unsup: Vec<String>,
}

#[derive(Debug, Default, Clone, Serialize)]
pub struct StickerStats {
    pub frames: u64,
    pub frames_probed_unchanged: u64,
    pub chromium_captures: u64,
    pub captured_pixels: u64,
    pub unique_stickers: usize,
    pub seek_probe_ms: f64,
    pub capture_ms: f64,
    pub decode_prep_ms: f64,
}

pub struct SceneStickers {
    pub frames: Vec<Arc<FrameSet>>,
    pub stickers: Vec<Arc<Sticker>>,
    pub stats: StickerStats,
}

fn align(b: [f64; 4], w: u32, h: u32) -> Option<[i64; 4]> {
    let x0 = (b[0].floor().max(0.0) as i64) & !1;
    let y0 = (b[1].floor().max(0.0) as i64) & !1;
    let x1 = ((b[2].ceil() as i64 + 1) & !1).min(w as i64);
    let y1 = ((b[3].ceil() as i64 + 1) & !1).min(h as i64);
    (x1 > x0 && y1 > y0).then_some([x0, y0, x1, y1])
}

struct Store {
    list: Vec<Arc<Sticker>>,
    by_hash: HashMap<[u8; 32], u32>,
}

impl Store {
    fn add(&mut self, shot: crate::render::Shot, stats: &mut StickerStats) -> Option<u32> {
        if shot.rgba.iter().skip(3).step_by(4).all(|&a| a == 0) {
            return None;
        }
        let mut hs = blake3::Hasher::new();
        hs.update(&[shot.x as u8, (shot.x >> 8) as u8, shot.y as u8, (shot.y >> 8) as u8, shot.w as u8, (shot.w >> 8) as u8]);
        hs.update(&shot.rgba);
        let key = *hs.finalize().as_bytes();
        if let Some(&id) = self.by_hash.get(&key) {
            return Some(id);
        }
        let t = Instant::now();
        let st = Sticker::new(shot.x as usize, shot.y as usize, shot.w as usize, shot.h as usize, shot.rgba);
        stats.decode_prep_ms += t.elapsed().as_secs_f64() * 1000.0;
        let id = self.list.len() as u32;
        self.list.push(Arc::new(st));
        self.by_hash.insert(key, id);
        Some(id)
    }
}

/// Frames `from..to` of scene `i` on a freely running page. A slice that does not start at frame 0 seeks straight to
/// its first frame (a scene that cannot, because it reads the clock or random numbers after load, replays instead).
pub(in crate::hybrid) fn run_slice(sh: &Shared, i: usize, from: u32, to: u32, b: &Browser) -> Result<SceneStickers> {
    let (cw, ch) = (sh.p.width, sh.p.height);
    let mut page = ScenePage::open_free(b, &sh.progress_origin(), sh.plan.ctxs[i].clone())?;
    if from > 0 {
        page.direct_seek();
    }
    let mut stats = StickerStats::default();
    let mut store = Store { list: Vec::new(), by_hash: HashMap::new() };
    let mut frames: Vec<Arc<FrameSet>> = Vec::with_capacity((to - from) as usize);
    let mut prev: Option<(String, Arc<FrameSet>)> = None;
    let r = (|| -> Result<()> {
        for f in from..to {
            crate::lifecycle::checkpoint(&sh.cancel, "scene")?;
            let t = Instant::now();
            let st = page.sticker_state(f)?;
            stats.seek_probe_ms += t.elapsed().as_secs_f64() * 1000.0;
            stats.frames += 1;
            if let Some((sig, set)) = &prev
                && *sig == st.sig
            {
                stats.frames_probed_unchanged += 1;
                frames.push(set.clone());
                continue;
            }
            let t = Instant::now();
            let mut set = FrameSet::default();
            if !st.unsup.is_empty() {
                set.unsup = st.unsup.clone();
            } else {
                let mut shoot =
                    |page: &mut ScenePage, kind: &str, idx: usize, bx: [i64; 4], stats: &mut StickerStats| -> Result<Option<u32>> {
                        let shot = page.sticker_shot(kind, idx, bx, f)?;
                        stats.chromium_captures += 1;
                        stats.captured_pixels += shot.w as u64 * shot.h as u64;
                        Ok(store.add(shot, stats))
                    };
                if let Some(bx) = st.a.and_then(|a| align(a, cw, ch)) {
                    set.a = shoot(&mut page, "A", 0, bx, &mut stats)?;
                }
                if !st.glass.is_empty() {
                    let u = st.glass.iter().fold([f64::MAX, f64::MAX, 0.0, 0.0], |u, g| {
                        [u[0].min(g.rect[0]), u[1].min(g.rect[1]), u[2].max(g.rect[2]), u[3].max(g.rect[3])]
                    });
                    if let Some(bx) = align(u, cw, ch)
                        && let Some(mask) = shoot(&mut page, "M", 0, bx, &mut stats)?
                    {
                        for g in &st.glass {
                            if let Some(r) = align(g.rect, cw, ch) {
                                set.glass.push(GlassUse {
                                    rect: (r[0] as usize, r[1] as usize, (r[2] - r[0]) as usize, (r[3] - r[1]) as usize),
                                    sigma: g.sigma as f32,
                                    mask,
                                });
                            }
                        }
                    }
                }
                for (bi, bl) in st.blends.iter().enumerate() {
                    let Some(mode) = Mode::parse(&bl.mode) else { continue };
                    if let Some(bx) = bl.bbox.and_then(|b| align(b, cw, ch))
                        && let Some(id) = shoot(&mut page, "B", bi, bx, &mut stats)?
                    {
                        set.blends.push((mode, id));
                    }
                }
            }
            stats.capture_ms += t.elapsed().as_secs_f64() * 1000.0;
            let set = Arc::new(set);
            prev = Some((st.sig, set.clone()));
            frames.push(set);
        }
        Ok(())
    })();
    page.close();
    r?;
    stats.unique_stickers = store.list.len();
    Ok(SceneStickers { frames, stickers: store.list, stats })
}

/// Slices of one scene, in frame order, as one run: sticker ids of later slices are shifted past the earlier ones.
pub fn merge(parts: Vec<SceneStickers>) -> SceneStickers {
    let mut out = SceneStickers { frames: Vec::new(), stickers: Vec::new(), stats: StickerStats::default() };
    for part in parts {
        let off = out.stickers.len() as u32;
        let mut seen: HashMap<*const FrameSet, Arc<FrameSet>> = HashMap::new();
        for fr in &part.frames {
            let moved = seen
                .entry(Arc::as_ptr(fr))
                .or_insert_with(|| {
                    Arc::new(FrameSet {
                        a: fr.a.map(|a| a + off),
                        glass: fr.glass.iter().map(|g| GlassUse { mask: g.mask + off, ..g.clone() }).collect(),
                        blends: fr.blends.iter().map(|(m, id)| (*m, id + off)).collect(),
                        unsup: fr.unsup.clone(),
                    })
                })
                .clone();
            out.frames.push(moved);
        }
        out.stickers.extend(part.stickers);
        let (a, b) = (&mut out.stats, &part.stats);
        a.frames += b.frames;
        a.frames_probed_unchanged += b.frames_probed_unchanged;
        a.chromium_captures += b.chromium_captures;
        a.captured_pixels += b.captured_pixels;
        a.unique_stickers += b.unique_stickers;
        a.seek_probe_ms += b.seek_probe_ms;
        a.capture_ms += b.capture_ms;
        a.decode_prep_ms += b.decode_prep_ms;
    }
    out
}
