//! Blending stickers into a planar YUV 4:2:0 frame (BT.709, limited range), inside the sticker's box only.
//! Plain stickers blend in YUV; glass (backdrop blur) and the blend modes multiply/screen are computed in RGB for their
//! box and written back.

/// A planar 4:2:0 frame: Y (w*h), then U and V ((w/2)*(h/2) each).
pub struct Yuv<'a> {
    pub w: usize,
    pub h: usize,
    pub data: &'a mut [u8],
}

pub fn yuv_len(w: u32, h: u32) -> usize {
    w as usize * h as usize + 2 * (w as usize / 2) * (h as usize / 2)
}

#[inline]
fn rgb_to_yuv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let yf = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    (16.0 + yf * (219.0 / 255.0), 128.0 + (b - yf) / 1.8556 * (224.0 / 255.0), 128.0 + (r - yf) / 1.5748 * (224.0 / 255.0))
}

#[inline]
fn yuv_to_rgb(y: f32, u: f32, v: f32) -> (f32, f32, f32) {
    let yf = (y - 16.0) * (255.0 / 219.0);
    let r = yf + 1.5748 * (v - 128.0) * (255.0 / 224.0);
    let b = yf + 1.8556 * (u - 128.0) * (255.0 / 224.0);
    let g = (yf - 0.2126 * r - 0.0722 * b) / 0.7152;
    (r, g, b)
}

#[inline]
fn clamp8(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

/// A sticker ready to blend: its box (even x, y, w, h), straight RGBA for the RGB paths and the planes for the YUV one.
pub struct Sticker {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
    alpha: Vec<u8>,
    luma: Vec<u8>,
    calpha: Vec<u8>,
    u: Vec<u8>,
    v: Vec<u8>,
}

impl Sticker {
    /// `rgba` is straight alpha, `w`/`h`/`x`/`y` even.
    pub fn new(x: usize, y: usize, w: usize, h: usize, rgba: Vec<u8>) -> Sticker {
        debug_assert!(x.is_multiple_of(2) && y.is_multiple_of(2) && w.is_multiple_of(2) && h.is_multiple_of(2) && rgba.len() == w * h * 4);
        let mut alpha = vec![0u8; w * h];
        let mut luma = vec![0u8; w * h];
        for i in 0..w * h {
            let p = &rgba[i * 4..i * 4 + 4];
            alpha[i] = p[3];
            luma[i] = clamp8(rgb_to_yuv(p[0] as f32, p[1] as f32, p[2] as f32).0);
        }
        let (cw, ch) = (w / 2, h / 2);
        let (mut calpha, mut u, mut v) = (vec![0u8; cw * ch], vec![128u8; cw * ch], vec![128u8; cw * ch]);
        for cy in 0..ch {
            for cx in 0..cw {
                let (mut sa, mut su, mut sv) = (0u32, 0f32, 0f32);
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let i = (cy * 2 + dy) * w + cx * 2 + dx;
                    let p = &rgba[i * 4..i * 4 + 4];
                    let a = p[3] as u32;
                    if a > 0 {
                        let (_, cb, cr) = rgb_to_yuv(p[0] as f32, p[1] as f32, p[2] as f32);
                        sa += a;
                        su += cb * a as f32;
                        sv += cr * a as f32;
                    }
                }
                let o = cy * cw + cx;
                calpha[o] = ((sa + 2) / 4) as u8;
                if sa > 0 {
                    u[o] = clamp8(su / sa as f32);
                    v[o] = clamp8(sv / sa as f32);
                }
            }
        }
        Sticker { x, y, w, h, rgba, alpha, luma, calpha, u, v }
    }

    /// Source-over, in YUV, inside the box.
    pub fn over(&self, f: &mut Yuv) {
        let (fw, fh) = (f.w, f.h);
        debug_assert!(self.x + self.w <= fw && self.y + self.h <= fh);
        let (ys, rest) = f.data.split_at_mut(fw * fh);
        let (us, vs) = rest.split_at_mut((fw / 2) * (fh / 2));
        for r in 0..self.h {
            let d = &mut ys[(self.y + r) * fw + self.x..][..self.w];
            let (s, a) = (&self.luma[r * self.w..][..self.w], &self.alpha[r * self.w..][..self.w]);
            for i in 0..self.w {
                let a = a[i] as u32;
                if a == 255 {
                    d[i] = s[i];
                } else if a != 0 {
                    d[i] = ((d[i] as u32 * (255 - a) + s[i] as u32 * a + 127) / 255) as u8;
                }
            }
        }
        let cw = fw / 2;
        for r in 0..self.h / 2 {
            let o = (self.y / 2 + r) * cw + self.x / 2;
            let (du, dv) = (&mut us[o..][..self.w / 2], &mut vs[o..][..self.w / 2]);
            let (su, sv, a) = (
                &self.u[r * (self.w / 2)..][..self.w / 2],
                &self.v[r * (self.w / 2)..][..self.w / 2],
                &self.calpha[r * (self.w / 2)..][..self.w / 2],
            );
            for i in 0..self.w / 2 {
                let a = a[i] as u32;
                if a == 255 {
                    du[i] = su[i];
                    dv[i] = sv[i];
                } else if a != 0 {
                    du[i] = ((du[i] as u32 * (255 - a) + su[i] as u32 * a + 127) / 255) as u8;
                    dv[i] = ((dv[i] as u32 * (255 - a) + sv[i] as u32 * a + 127) / 255) as u8;
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    Multiply,
    Screen,
}

impl Mode {
    pub fn parse(s: &str) -> Option<Mode> {
        match s {
            "multiply" => Some(Mode::Multiply),
            "screen" => Some(Mode::Screen),
            _ => None,
        }
    }
    #[inline]
    fn apply(self, back: f32, src: f32) -> f32 {
        match self {
            Mode::Multiply => back * src / 255.0,
            Mode::Screen => 255.0 - (255.0 - back) * (255.0 - src) / 255.0,
        }
    }
}

/// The RGB of a rectangle of the frame (chroma replicated), as f32 triples.
fn region_rgb(f: &Yuv, x: usize, y: usize, w: usize, h: usize) -> Vec<f32> {
    let (ys, rest) = f.data.split_at(f.w * f.h);
    let (us, vs) = rest.split_at((f.w / 2) * (f.h / 2));
    let cw = f.w / 2;
    let mut out = vec![0f32; w * h * 3];
    for r in 0..h {
        for c in 0..w {
            let (px, py) = (x + c, y + r);
            let (rr, g, b) = yuv_to_rgb(ys[py * f.w + px] as f32, us[(py / 2) * cw + px / 2] as f32, vs[(py / 2) * cw + px / 2] as f32);
            let o = (r * w + c) * 3;
            out[o] = rr;
            out[o + 1] = g;
            out[o + 2] = b;
        }
    }
    out
}

/// Write an RGB region back where `touched[i]` says the pixel changed. Luma per pixel; chroma per 2x2 block from the
/// block's four (new or original) RGB values, only for blocks with a touched pixel.
fn write_region(f: &mut Yuv, x: usize, y: usize, w: usize, h: usize, rgb: &[f32], touched: &[bool]) {
    let (fw, fh) = (f.w, f.h);
    let (ys, rest) = f.data.split_at_mut(fw * fh);
    let (us, vs) = rest.split_at_mut((fw / 2) * (fh / 2));
    let cw = fw / 2;
    for r in 0..h {
        for c in 0..w {
            if touched[r * w + c] {
                let o = (r * w + c) * 3;
                ys[(y + r) * fw + x + c] = clamp8(rgb_to_yuv(rgb[o], rgb[o + 1], rgb[o + 2]).0);
            }
        }
    }
    for br in 0..h / 2 {
        for bc in 0..w / 2 {
            let idx = [(br * 2) * w + bc * 2, (br * 2) * w + bc * 2 + 1, (br * 2 + 1) * w + bc * 2, (br * 2 + 1) * w + bc * 2 + 1];
            if idx.iter().all(|&i| !touched[i]) {
                continue;
            }
            let (mut su, mut sv) = (0f32, 0f32);
            for i in idx {
                let (_, cb, cr) = rgb_to_yuv(rgb[i * 3], rgb[i * 3 + 1], rgb[i * 3 + 2]);
                su += cb;
                sv += cr;
            }
            let o = (y / 2 + br) * cw + x / 2 + bc;
            us[o] = clamp8(su / 4.0);
            vs[o] = clamp8(sv / 4.0);
        }
    }
}

/// `src` blended into the frame with a blend mode, in RGB, inside the sticker's box:
/// `out = back·(1−a) + a·B(back, src)` (the backdrop is opaque video).
pub fn blend_mode(f: &mut Yuv, st: &Sticker, mode: Mode) {
    let mut rgb = region_rgb(f, st.x, st.y, st.w, st.h);
    let mut touched = vec![false; st.w * st.h];
    for i in 0..st.w * st.h {
        let a = st.rgba[i * 4 + 3] as f32 / 255.0;
        if a == 0.0 {
            continue;
        }
        touched[i] = true;
        for c in 0..3 {
            let back = rgb[i * 3 + c];
            let s = st.rgba[i * 4 + c] as f32;
            rgb[i * 3 + c] = back * (1.0 - a) + a * mode.apply(back, s);
        }
    }
    write_region(f, st.x, st.y, st.w, st.h, &rgb, &touched);
}

/// Gaussian-like blur (three box passes, mirrored edges) of an RGB region.
pub fn blur_rgb(px: &mut [f32], w: usize, h: usize, sigma: f32) {
    if sigma <= 0.0 || w == 0 || h == 0 {
        return;
    }
    // box sizes approximating a gaussian with three passes (Kovesi)
    let n = 3.0f32;
    let wi = ((12.0 * sigma * sigma / n) + 1.0).sqrt().floor();
    let wl = if wi as i64 % 2 == 0 { wi - 1.0 } else { wi } as i64;
    let wu = wl + 2;
    let m = ((12.0 * sigma * sigma - n * (wl * wl) as f32 - 4.0 * n * wl as f32 - 3.0 * n) / (-4.0 * wl as f32 - 4.0)).round() as i64;
    let sizes: Vec<usize> = (0..3).map(|i| if (i as i64) < m { wl } else { wu } as usize).collect();
    let mut tmp = vec![0f32; px.len()];
    for sz in sizes {
        let r = (sz / 2) as isize;
        box_pass(px, &mut tmp, w, h, r, true);
        box_pass(&tmp, px, w, h, r, false);
    }
}

#[inline]
fn mirror(i: isize, n: isize) -> usize {
    let mut i = i;
    if i < 0 {
        i = -i - 1;
    }
    if i >= n {
        i = 2 * n - i - 1;
    }
    i.clamp(0, n - 1) as usize
}

/// One box blur pass along rows (`horizontal`) or columns, window radius `r`, mirrored edges.
fn box_pass(src: &[f32], dst: &mut [f32], w: usize, h: usize, r: isize, horizontal: bool) {
    let (len, lines, stride_i, stride_l) = if horizontal { (w as isize, h, 3usize, w * 3) } else { (h as isize, w, w * 3, 3usize) };
    let inv = 1.0 / (2 * r + 1) as f32;
    for line in 0..lines {
        let base = line * stride_l;
        for c in 0..3 {
            let at = |i: isize| src[base + mirror(i, len) * stride_i + c];
            let mut acc = 0f32;
            for k in -r..=r {
                acc += at(k);
            }
            for i in 0..len {
                dst[base + i as usize * stride_i + c] = acc * inv;
                acc += at(i + r + 1) - at(i - r);
            }
        }
    }
}

/// The blur of an RGB region, at reduced resolution for a wide kernel (a gaussian this wide has no detail left to lose):
/// average down by `k`, blur with `sigma / k`, interpolate back up.
pub fn blur_fast(src: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    let k = ((sigma / 5.0).floor() as usize).clamp(1, 4);
    if k == 1 {
        let mut b = src.to_vec();
        blur_rgb(&mut b, w, h, sigma);
        return b;
    }
    let (lw, lh) = (w.div_ceil(k), h.div_ceil(k));
    let mut low = vec![0f32; lw * lh * 3];
    for ly in 0..lh {
        for lx in 0..lw {
            let (mut n, mut acc) = (0f32, [0f32; 3]);
            for y in ly * k..((ly + 1) * k).min(h) {
                for x in lx * k..((lx + 1) * k).min(w) {
                    n += 1.0;
                    for c in 0..3 {
                        acc[c] += src[(y * w + x) * 3 + c];
                    }
                }
            }
            for c in 0..3 {
                low[(ly * lw + lx) * 3 + c] = acc[c] / n;
            }
        }
    }
    blur_rgb(&mut low, lw, lh, sigma / k as f32);
    let mut out = vec![0f32; w * h * 3];
    for y in 0..h {
        let fy = ((y as f32 + 0.5) / k as f32 - 0.5).clamp(0.0, (lh - 1) as f32);
        let (y0, ty) = (fy.floor() as usize, fy.fract());
        let y1 = (y0 + 1).min(lh - 1);
        for x in 0..w {
            let fx = ((x as f32 + 0.5) / k as f32 - 0.5).clamp(0.0, (lw - 1) as f32);
            let (x0, tx) = (fx.floor() as usize, fx.fract());
            let x1 = (x0 + 1).min(lw - 1);
            for c in 0..3 {
                let a = low[(y0 * lw + x0) * 3 + c] * (1.0 - tx) + low[(y0 * lw + x1) * 3 + c] * tx;
                let b = low[(y1 * lw + x0) * 3 + c] * (1.0 - tx) + low[(y1 * lw + x1) * 3 + c] * tx;
                out[(y * w + x) * 3 + c] = a * (1.0 - ty) + b * ty;
            }
        }
    }
    out
}

/// Backdrop blur: inside `rect` (x, y, w, h; even) the frame is replaced by its blur where `mask` (alpha of the glass
/// shape, a sticker box) says so.
pub fn glass(f: &mut Yuv, rect: (usize, usize, usize, usize), sigma: f32, mask: &Sticker) {
    let (x, y, w, h) = rect;
    let orig = region_rgb(f, x, y, w, h);
    let blurred = blur_fast(&orig, w, h, sigma);
    let mut out = orig;
    let mut touched = vec![false; w * h];
    for r in 0..h {
        for c in 0..w {
            let (gx, gy) = (x + c, y + r);
            if gx < mask.x || gy < mask.y || gx >= mask.x + mask.w || gy >= mask.y + mask.h {
                continue;
            }
            let m = mask.rgba[((gy - mask.y) * mask.w + gx - mask.x) * 4 + 3] as f32 / 255.0;
            if m == 0.0 {
                continue;
            }
            let o = (r * w + c) * 3;
            touched[r * w + c] = true;
            for k in 0..3 {
                out[o + k] = out[o + k] * (1.0 - m) + blurred[o + k] * m;
            }
        }
    }
    write_region(f, x, y, w, h, &out, &touched);
}

/// A flat frame of one RGB colour.
pub fn flat(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
    let (y, u, v) = rgb_to_yuv(rgb[0] as f32, rgb[1] as f32, rgb[2] as f32);
    let n = w as usize * h as usize;
    let mut d = vec![clamp8(y); n];
    d.resize(yuv_len(w, h), clamp8(u));
    let ulen = (w as usize / 2) * (h as usize / 2);
    for b in &mut d[n + ulen..] {
        *b = clamp8(v);
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(w: usize, h: usize, rgb: [u8; 3]) -> Vec<u8> {
        flat(w as u32, h as u32, rgb)
    }

    #[test]
    fn opaque_sticker_replaces_its_box_and_nothing_else() {
        let mut d = frame(8, 8, [0, 0, 0]);
        let before = d.clone();
        let st = Sticker::new(2, 2, 4, 4, [255u8, 255, 255, 255].repeat(16));
        st.over(&mut Yuv { w: 8, h: 8, data: &mut d });
        assert_eq!(d[2 * 8 + 2], 235, "white luma");
        assert_eq!(d[0], before[0]);
        assert_eq!(d[8 * 7 + 7], before[8 * 7 + 7]);
        assert_eq!(d[64 + 5], 128, "chroma of white is neutral");
    }

    #[test]
    fn half_alpha_mixes_luma() {
        let mut d = frame(4, 4, [0, 0, 0]);
        let st = Sticker::new(0, 0, 4, 4, [255u8, 255, 255, 128].repeat(16));
        st.over(&mut Yuv { w: 4, h: 4, data: &mut d });
        assert!((d[0] as i32 - 126).abs() <= 1, "{}", d[0]);
    }

    #[test]
    fn screen_with_black_changes_nothing_and_with_white_gives_white() {
        let mut d = frame(4, 4, [100, 50, 20]);
        let before = d.clone();
        blend_mode(&mut Yuv { w: 4, h: 4, data: &mut d }, &Sticker::new(0, 0, 4, 4, [0u8, 0, 0, 255].repeat(16)), Mode::Screen);
        for (a, b) in d.iter().zip(&before) {
            assert!((*a as i32 - *b as i32).abs() <= 1);
        }
        blend_mode(&mut Yuv { w: 4, h: 4, data: &mut d }, &Sticker::new(0, 0, 4, 4, [255u8, 255, 255, 255].repeat(16)), Mode::Screen);
        assert!(d[0] >= 234);
    }

    #[test]
    fn multiply_darkens() {
        let mut d = frame(4, 4, [200, 200, 200]);
        let y0 = d[0];
        blend_mode(&mut Yuv { w: 4, h: 4, data: &mut d }, &Sticker::new(0, 0, 4, 4, [128u8, 128, 128, 255].repeat(16)), Mode::Multiply);
        assert!(d[0] < y0 - 40);
    }

    #[test]
    fn blur_keeps_flat_colour_and_spreads_an_edge() {
        let mut px = vec![100f32; 16 * 16 * 3];
        blur_rgb(&mut px, 16, 16, 3.0);
        assert!(px.iter().all(|v| (v - 100.0).abs() < 1e-3));
        let mut e = vec![0f32; 32 * 4 * 3];
        for r in 0..4 {
            for c in 16..32 {
                for k in 0..3 {
                    e[(r * 32 + c) * 3 + k] = 255.0;
                }
            }
        }
        blur_rgb(&mut e, 32, 4, 3.0);
        let mid = e[(16 * 3) - 3];
        assert!(mid > 5.0 && mid < 250.0, "{mid}");
    }

    #[test]
    fn glass_blurs_only_where_the_mask_is() {
        let (w, h) = (16usize, 16usize);
        let mut d = frame(w, h, [0, 0, 0]);
        // a bright stripe
        for r in 0..h {
            for c in 6..10 {
                d[r * w + c] = 235;
            }
        }
        let before = d.clone();
        let mask = Sticker::new(0, 0, 8, 16, [0u8, 0, 0, 255].repeat(8 * 16));
        glass(&mut Yuv { w, h, data: &mut d }, (0, 0, 16, 16), 2.0, &mask);
        assert_ne!(d[5], before[5], "inside the mask the stripe bled");
        assert_eq!(d[12], before[12], "outside the mask untouched");
    }
}
