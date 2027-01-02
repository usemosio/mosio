//! What a 2D canvas is told in frames that are only gone past. Nobody sees it then, and most pages clear the canvas and
//! draw it anew in every frame, so the calls are kept until the canvas is looked at (`catch_up`). What was drawn before
//! the last call that covers all of the canvas is then left out; what those calls set is kept.
use super::{BlendMode, Canvas2D, Fonts, Matrix, Rect, Style, sk};
use crate::media::Media;
use std::collections::HashMap;

/// As many numbers of calls are kept (16 MB).
const MOST: usize = 2 << 20;

/// Calls that wait, and what the context is set to after them as far as `covers` has to know.
#[derive(Default)]
pub(super) struct Held { runs: Vec<(Vec<f64>, Vec<String>)>, len: usize, now: Option<Now>, stack: Vec<Now> }

#[derive(Clone)]
struct Now { /* None: not known */ at: Option<sk::M44>, clipped: bool, /* `fillRect` leaves nothing of what was there: each of its conditions */ solid: bool, whole: bool, over: bool, plain: bool }

/// How many numbers follow a call's own in the buffer.
pub(super) fn size(op: u32, a: &[f64]) -> usize {
    match op {
        1 | 2 | 8 | 9 | 10 | 17 | 23 | 24 | 31 => 0,
        4 | 22 | 30 | 32 | 40..=47 | 49..=53 | 55..=59 | 66 | 67 | 72..=75 => 1,
        3 | 5 | 11 | 12 | 54 | 68 => 2,
        63 => 3,
        14 | 16 | 33..=35 | 62 | 70 | 71 => 4,
        19 | 20 | 60 | 64 => 5,
        6 | 7 | 13 | 15 => 6,
        61 | 65 => 7,
        18 => 8,
        80 | 81 => 9,
        21 => 12,
        48 => 1 + a[0] as usize,
        _ => panic!("canvas2d: unknown op {op}"),
    }
}

impl Canvas2D {
    fn now(&mut self) -> Now {
        let c = self.surface.canvas();
        let clipped = !c.is_clip_rect() || c.device_clip_bounds() != Some(sk::IRect::from_wh(self.sw, self.sh));
        Now { at: Some(c.local_to_device()), clipped, solid: matches!(self.st.fill, Style::Color(c) if c.a >= 1.0), whole: self.st.alpha >= 1.0, over: self.st.blend == BlendMode::SrcOver, plain: self.st.filter.is_none() }
    }
    /// Whether this rectangle has every pixel of the canvas in it.
    fn covers(&self, now: &Now, r: &[f64]) -> bool {
        let Some(at) = now.at.as_ref().filter(|_| !now.clipped) else { return false };
        let m = at.to_m33();
        if !m.is_scale_translate() { return false; }
        let (d, _) = m.map_rect(Rect::from_xywh(r[0] as f32, r[1] as f32, r[2] as f32, r[3] as f32));
        d.left <= 0.0 && d.top <= 0.0 && d.right >= self.sw as f32 && d.bottom >= self.sh as f32
    }
    /// Takes calls for later. Those that read a picture are played at once: the picture can be another one by then.
    /// (What they read of other canvases has to be up to date: `reads`.)
    pub fn hold(&mut self, buf: &[f64], strs: Vec<String>, fonts: &Fonts, others: &mut HashMap<u32, Canvas2D>, media: &mut Media) {
        let mut now = match self.held.now.take() { Some(now) => now, None => self.now() };
        let (mut i, mut from, mut read, mut picture) = (0, None, false, false);
        while i < buf.len() {
            let (op, a) = (buf[i] as u32, &buf[i + 1..]);
            let f = |k: usize| a[k] as f32;
            let mut cover = false;
            match op {
                1 => self.held.stack.push(now.clone()),
                // (what was saved before the first call that is kept is not known)
                2 => now = self.held.stack.pop().unwrap_or(Now { at: None, clipped: true, solid: false, whole: false, over: false, plain: false }),
                3 => if let Some(m) = &mut now.at { m.pre_translate(f(0), f(1), None); },
                4 => if let Some(m) = &mut now.at { m.pre_concat(&Matrix::rotate_deg(f(0).to_degrees()).into()); },
                5 => if let Some(m) = &mut now.at { m.pre_scale(f(0), f(1)); },
                6 | 7 => {
                    let m = Matrix::new_all(f(0), f(2), f(4), f(1), f(3), f(5), 0.0, 0.0, 1.0);
                    if op == 7 { now.at = Some(Matrix::concat(&Matrix::scale((self.scale, self.scale)), &m).into()); } else if let Some(at) = &mut now.at { at.pre_concat(&m.into()); }
                }
                8 => {
                    self.held.stack.clear();
                    now = Now { at: Some(Matrix::scale((self.scale, self.scale)).into()), clipped: false, solid: true, whole: true, over: true, plain: true };
                    cover = true;
                }
                32 => now.clipped = true,
                33 => cover = now.solid && now.whole && now.over && now.plain && self.covers(&now, a),
                35 => cover = self.covers(&now, a),
                // (a colour written another way may be opaque too; then the canvas is drawn for nothing)
                40 => now.solid = { let s = &strs[a[0] as usize]; matches!(s.len(), 4 | 7) && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit()) },
                41 | 66 => now.solid = false,
                50 => now.whole = a[0] >= 1.0,
                51 => now.over = strs[a[0] as usize] == "source-over",
                59 => now.plain = strs[a[0] as usize] == "none",
                64 | 80 => read = true,
                81 => picture = true,
                _ => {}
            }
            // (not past a call that can read this canvas itself)
            if cover && !read { from = Some(i); }
            i += 1 + size(op, a);
        }
        self.held.now = Some(now);
        if let Some(from) = from {
            self.blind = true;
            self.play(fonts);
            self.run(&buf[..from], &strs, fonts, others, media);
            self.blind = false;
        }
        let rest = &buf[from.unwrap_or(0)..];
        self.held.len += rest.len();
        if read || picture || self.held.len > MOST {
            self.catch_up(fonts);
            self.run(rest, &strs, fonts, others, media);
        } else { self.held.runs.push((rest.to_vec(), strs)); }
    }
    fn play(&mut self, fonts: &Fonts) {
        // (none of them asks for another canvas or a picture)
        for (buf, strs) in std::mem::take(&mut self.held.runs) { self.run(&buf, &strs, fonts, &mut HashMap::new(), &mut Media::default()); }
        self.held.len = 0;
    }
    /// Goes through the calls that wait for a canvas that is thrown away: what they report is still reported.
    pub fn drop_held(&mut self, fonts: &Fonts) { self.blind = true; self.play(fonts); }
    /// Plays the calls that wait, before the canvas is looked at, asked something or drawn on.
    pub fn catch_up(&mut self, fonts: &Fonts) {
        self.play(fonts);
        (self.held.now, self.held.stack) = (None, vec![]);
    }
}
/// Whether these calls read a canvas or another picture.
pub fn reads(buf: &[f64]) -> bool {
    let mut i = 0;
    while i < buf.len() {
        if matches!(buf[i] as u32, 64 | 80 | 81) { return true; }
        i += 1 + size(buf[i] as u32, &buf[i + 1..]);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Calls by chance, in frames that are gone past and frames that are looked at: the canvas has the pixels and the
    /// settings it has when everything is drawn at once.
    #[test]
    fn the_same_canvas_later() {
        let fonts = Fonts::new(&[], &[]);
        let mut seed = 7u64;
        let mut chance = move |n: u64| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed % n };
        let words: Vec<String> = ["#102030", "#abc", "rgba(200, 30, 40, 0.5)", "red", "source-over", "multiply", "copy", "none", "blur(2px)"].map(String::from).to_vec();
        let mut left_out = 0;
        for round in 0..300 {
            let scale = [1.0, 0.5][round % 2];
            let (w, h) = (40, 31);
            let new = || Canvas2D::new(w, h, scale, &fonts, None);
            let (mut now, mut later, mut other) = (new(), new(), HashMap::from([(5, new())]));
            let mut media = Media::default();
            other.get_mut(&5).unwrap().run(&[40.0, 3.0, 33.0, 3.0, 3.0, 20.0, 9.0], &words, &fonts, &mut HashMap::new(), &mut media);
            let mut depth = 0;
            for frame in 0..8 {
                let mut buf: Vec<f64> = vec![];
                for _ in 0..chance(14) {
                    let (x, y) = (chance(50) as f64 - 5.0, chance(40) as f64 - 5.0);
                    match chance(26) {
                        0 => { depth += 1; buf.push(1.0) }
                        1 => if depth > 0 { depth -= 1; buf.push(2.0) },
                        2 => buf.extend([3.0, x / 7.0, y / 7.0]),
                        3 => buf.extend([4.0, x / 20.0]),
                        4 => buf.extend([5.0, 1.0 + x / 30.0, 1.3]),
                        5 => buf.extend([6.0, 1.0, 0.1, 0.0, 1.0, x / 9.0, 0.0]),
                        6 | 7 => buf.extend([7.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0]),
                        8 => { buf.push(8.0); depth = 0 }
                        9 => buf.extend([10.0, 11.0, x, y, 12.0, y, x, 12.0, 30.0, 4.0, 30.0, 0.0]),
                        10 => buf.extend([10.0, 16.0, x, y, 30.0, 20.0, 32.0, 0.0]),
                        11 => buf.extend([31.0]),
                        12 | 13 => buf.extend([33.0, x, y, 9.0, 12.0]),
                        14 | 15 => buf.extend([33.0, 0.0, 0.0, w as f64, h as f64]),
                        16..=18 => buf.extend([35.0, 0.0, 0.0, w as f64, h as f64]),
                        19 => buf.extend([35.0, x, y, 20.0, 20.0]),
                        20 | 21 => buf.extend([40.0, chance(4) as f64]),
                        22 => buf.extend([50.0, [1.0, 0.4][chance(2) as usize]]),
                        23 => buf.extend([51.0, 4.0 + chance(3) as f64]),
                        24 => buf.extend([59.0, 7.0 + chance(2) as f64]),
                        _ => buf.extend([80.0, [5.0, 1.0][chance(2) as usize], 0.0, 0.0, 30.0, 30.0, x, y, 25.0, 25.0]),
                    }
                }
                now.run(&buf, &words, &fonts, &mut other, &mut media);
                later.hold(&buf, words.clone(), &fonts, &mut other, &mut media);
                left_out += later.held.runs.len();
                if frame == 7 || chance(4) == 0 {
                    later.catch_up(&fonts);
                    assert!(now.pixels() == later.pixels(), "round {round}, frame {frame}");
                    assert_eq!(now.transform(), later.transform());
                }
            }
        }
        assert!(left_out > 0);
    }
}
