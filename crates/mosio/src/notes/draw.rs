use super::*;

// ---- drawing the region on the capture ---------------------------------------------------------------------------

pub(super) const REGION: [u8; 3] = [255, 59, 48];
pub(super) const ELEMENT: [u8; 3] = [10, 132, 255];

pub(super) struct Canvas<'a> {
    pub(super) px: &'a mut [u8],
    pub(super) w: u32,
    pub(super) h: u32,
}

impl Canvas<'_> {
    fn blend(&mut self, x: i64, y: i64, c: [u8; 3], a: f64) {
        if x < 0 || y < 0 || x >= i64::from(self.w) || y >= i64::from(self.h) {
            return;
        }
        let i = ((y as usize) * self.w as usize + x as usize) * 4;
        for k in 0..3 {
            self.px[i + k] = (f64::from(self.px[i + k]) * (1.0 - a) + f64::from(c[k]) * a).round() as u8;
        }
        self.px[i + 3] = 255;
    }

    fn fill_rect(&mut self, r: &Rect, c: [u8; 3], a: f64) {
        let (x0, x1) = ((r.x.floor() as i64).max(0), ((r.x + r.width).ceil() as i64).min(i64::from(self.w)));
        let (y0, y1) = ((r.y.floor() as i64).max(0), ((r.y + r.height).ceil() as i64).min(i64::from(self.h)));
        for y in y0..y1 {
            for x in x0..x1 {
                self.blend(x, y, c, a);
            }
        }
    }

    fn rect_outline(&mut self, r: &Rect, c: [u8; 3], t: f64) {
        let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.width, r.y + r.height);
        for (a, b, p, q) in [(x0, y0, x1, y0), (x1, y0, x1, y1), (x1, y1, x0, y1), (x0, y1, x0, y0)] {
            self.line(Pt { x: a, y: b }, Pt { x: p, y: q }, c, t);
        }
    }

    /// A round-capped segment of thickness `t`: every pixel within `t / 2` of it.
    fn line(&mut self, a: Pt, b: Pt, c: [u8; 3], t: f64) {
        let r = t / 2.0;
        let (x0, x1) = ((a.x.min(b.x) - r - 1.0).floor() as i64, (a.x.max(b.x) + r + 1.0).ceil() as i64);
        let (y0, y1) = ((a.y.min(b.y) - r - 1.0).floor() as i64, (a.y.max(b.y) + r + 1.0).ceil() as i64);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len2 = dx * dx + dy * dy;
        for y in y0.max(0)..=y1.min(i64::from(self.h) - 1) {
            for x in x0.max(0)..=x1.min(i64::from(self.w) - 1) {
                let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                let u = if len2 == 0.0 { 0.0 } else { (((px - a.x) * dx + (py - a.y) * dy) / len2).clamp(0.0, 1.0) };
                let d = ((px - (a.x + u * dx)).powi(2) + (py - (a.y + u * dy)).powi(2)).sqrt();
                if d <= r {
                    self.blend(x, y, c, 1.0);
                } else if d <= r + 1.0 {
                    self.blend(x, y, c, r + 1.0 - d);
                }
            }
        }
    }

    fn ring(&mut self, at: Pt, radius: f64, c: [u8; 3], t: f64) {
        let r = radius + t;
        for y in ((at.y - r - 1.0).floor() as i64).max(0)..=((at.y + r + 1.0).ceil() as i64).min(i64::from(self.h) - 1) {
            for x in ((at.x - r - 1.0).floor() as i64).max(0)..=((at.x + r + 1.0).ceil() as i64).min(i64::from(self.w) - 1) {
                let d = (((x as f64 + 0.5) - at.x).powi(2) + ((y as f64 + 0.5) - at.y).powi(2)).sqrt();
                let e = (d - radius).abs();
                if e <= t / 2.0 {
                    self.blend(x, y, c, 1.0);
                } else if e <= t / 2.0 + 1.0 {
                    self.blend(x, y, c, t / 2.0 + 1.0 - e);
                }
            }
        }
    }
}

/// Draw the region (and, thinner and blue, the element it resolved to) on a captured frame, in place.
pub fn draw_region(rgba: &mut [u8], w: u32, h: u32, shape: &Shape, element: Option<&Rect>) {
    let s = (f64::from(w) / 640.0).clamp(1.0, 6.0);
    let t = (3.0 * s / 1.5).clamp(3.0, 9.0);
    let mut c = Canvas { px: rgba, w, h };
    if let Some(e) = element {
        c.rect_outline(e, ELEMENT, (t / 2.0).max(2.0));
    }
    match shape {
        Shape::Point { at } => {
            c.ring(*at, 14.0 * s / 1.5, REGION, t);
            c.ring(*at, 2.0, REGION, t);
        }
        Shape::Box { rect } => {
            c.fill_rect(rect, REGION, 0.12);
            c.rect_outline(rect, REGION, t);
        }
        Shape::Arrow { from, to } => {
            c.line(*from, *to, REGION, t);
            let ang = (from.y - to.y).atan2(from.x - to.x);
            let head = 22.0 * s / 1.5;
            for side in [-0.45f64, 0.45] {
                let p = Pt { x: to.x + head * (ang + side).cos(), y: to.y + head * (ang + side).sin() };
                c.line(*to, p, REGION, t);
            }
        }
        Shape::Stroke { points } => {
            for pair in points.windows(2) {
                c.line(pair[0], pair[1], REGION, t);
            }
        }
    }
}

/// Area-average downscale to `nw x nh` (a capture wider than [`MAX_CAPTURE_WIDTH`] is kept small).
pub(super) fn downscale(src: &[u8], w: u32, h: u32, nw: u32, nh: u32) -> Vec<u8> {
    let mut out = vec![0u8; nw as usize * nh as usize * 4];
    for ny in 0..nh {
        let (y0, y1) = (ny * h / nh, ((ny + 1) * h / nh).max(ny * h / nh + 1).min(h));
        for nx in 0..nw {
            let (x0, x1) = (nx * w / nw, ((nx + 1) * w / nw).max(nx * w / nw + 1).min(w));
            let mut acc = [0u32; 4];
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = (y as usize * w as usize + x as usize) * 4;
                    for k in 0..4 {
                        acc[k] += u32::from(src[i + k]);
                    }
                }
            }
            let n = (y1 - y0) * (x1 - x0);
            let o = (ny as usize * nw as usize + nx as usize) * 4;
            for k in 0..4 {
                out[o + k] = ((acc[k] + n / 2) / n) as u8;
            }
        }
    }
    out
}

pub(super) fn encode_png(rgba: &[u8], w: u32, h: u32) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(rgba)?;
    Ok(out)
}

/// The capture image: the frame with the region drawn on it, at most [`MAX_CAPTURE_WIDTH`] wide.
pub fn capture_png(mut rgba: Vec<u8>, w: u32, h: u32, shape: Option<&Shape>, element: Option<&Rect>) -> Result<(Vec<u8>, u32, u32)> {
    ensure!(rgba.len() == w as usize * h as usize * 4, "E_NOTE_CAPTURE: the captured frame is not {w}x{h} RGBA");
    if let Some(s) = shape {
        draw_region(&mut rgba, w, h, s, element);
    }
    if w > MAX_CAPTURE_WIDTH {
        let nh = ((u64::from(h) * u64::from(MAX_CAPTURE_WIDTH)).div_ceil(u64::from(w))).max(1) as u32;
        let small = downscale(&rgba, w, h, MAX_CAPTURE_WIDTH, nh);
        return Ok((encode_png(&small, MAX_CAPTURE_WIDTH, nh)?, MAX_CAPTURE_WIDTH, nh));
    }
    Ok((encode_png(&rgba, w, h)?, w, h))
}
