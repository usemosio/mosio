//! Measured colours of a captured frame, reported by `mosio stills` / `preview` as `palette`.
//!
//! The frame is box-averaged down to at most [`GRID`] px on its long side (96x54 for a 16:9 frame), converted to
//! OKLab, and split by chroma: pixels below [`NEUTRAL_CHROMA`] are ground, the rest are accents. Each group is
//! clustered by a k-means with a fixed seed and a fixed iteration count, so the same pixels always give the same
//! output. Pure and cheap (well under 5 ms for one still), so it is unit-tested without a browser.

use serde_json::{Value, json};

/// Long side of the downsampled grid.
const GRID: u32 = 96;
/// OKLCH chroma below which a pixel is neutral (ground). Warm paper and cool greys sit around 0.005 to 0.03; a
/// muted teal like #6a9f9f is about 0.05, saturated brand colours 0.1 to 0.3.
pub const NEUTRAL_CHROMA: f64 = 0.04;
const GROUND_K: usize = 3;
const ACCENT_K: usize = 5;
const ITERATIONS: usize = 12;
const SEED: u64 = 0x6d6f_7369_6f21;
/// Clusters closer than this in OKLab are one colour (noise and anti-aliased edges split a flat colour in two).
const MERGE_GROUND: f64 = 0.03;
const MERGE_ACCENT: f64 = 0.05;
/// A cluster under this fraction of its group is dropped (frame area for ground, chromatic area for accents).
const MIN_SHARE: f64 = 0.01;

/// The downsampled pixels of one frame (sRGB).
pub type Grid = Vec<[u8; 3]>;

/// Box-average an RGBA frame down to the grid; `None` when the buffer does not match `w` x `h`.
pub fn grid(rgba: &[u8], w: u32, h: u32) -> Option<Grid> {
    let (wu, hu) = (w as usize, h as usize);
    if w == 0 || h == 0 || rgba.len() != wu.checked_mul(hu)?.checked_mul(4)? {
        return None;
    }
    let long = w.max(h);
    let (tw, th) = if long <= GRID {
        (wu, hu)
    } else {
        let f = f64::from(GRID) / f64::from(long);
        (((f64::from(w) * f).round() as usize).max(1), ((f64::from(h) * f).round() as usize).max(1))
    };
    let mut out = Vec::with_capacity(tw * th);
    for ty in 0..th {
        let (y0, y1) = (ty * hu / th, ((ty + 1) * hu / th).max(ty * hu / th + 1));
        for tx in 0..tw {
            let (x0, x1) = (tx * wu / tw, ((tx + 1) * wu / tw).max(tx * wu / tw + 1));
            let mut sum = [0u64; 3];
            for y in y0..y1 {
                for px in rgba[(y * wu + x0) * 4..(y * wu + x1) * 4].as_chunks::<4>().0 {
                    for (s, &c) in sum.iter_mut().zip(px) {
                        *s += u64::from(c);
                    }
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u64;
            out.push(sum.map(|s| ((s + n / 2) / n) as u8));
        }
    }
    Some(out)
}

type Lab = [f64; 3];

fn to_linear(c: u8) -> f64 {
    let c = f64::from(c) / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn from_linear(c: f64) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let v = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (v * 255.0).round() as u8
}

fn to_oklab(p: [u8; 3]) -> Lab {
    let (r, g, b) = (to_linear(p[0]), to_linear(p[1]), to_linear(p[2]));
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    [
        0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s,
    ]
}

fn to_hex(c: Lab) -> String {
    let l = (c[0] + 0.396_337_777_4 * c[1] + 0.215_803_757_3 * c[2]).powi(3);
    let m = (c[0] - 0.105_561_345_8 * c[1] - 0.063_854_172_8 * c[2]).powi(3);
    let s = (c[0] - 0.089_484_177_5 * c[1] - 1.291_485_548 * c[2]).powi(3);
    let r = 4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s;
    let g = -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s;
    let b = -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701 * s;
    format!("#{:02x}{:02x}{:02x}", from_linear(r), from_linear(g), from_linear(b))
}

fn chroma(c: Lab) -> f64 {
    c[1].hypot(c[2])
}

/// Colour family from the OKLCH hue (degrees), by fixed boundaries: red/pink 345 to 40, orange 40 to 75,
/// gold/yellow 75 to 115, green 115 to 170, teal/cyan 170 to 225, blue 225 to 285, violet 285 to 315,
/// magenta 315 to 345.
pub fn family(c: Lab) -> &'static str {
    let h = c[2].atan2(c[1]).to_degrees().rem_euclid(360.0);
    match h {
        h if !(40.0..345.0).contains(&h) => "red/pink",
        h if h < 75.0 => "orange",
        h if h < 115.0 => "gold/yellow",
        h if h < 170.0 => "green",
        h if h < 225.0 => "teal/cyan",
        h if h < 285.0 => "blue",
        h if h < 315.0 => "violet",
        _ => "magenta",
    }
}

fn dist2(a: Lab, b: Lab) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

/// SplitMix64: a fixed, portable stream, so the seeding never depends on a library version.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// k-means++ seeding from `SEED`, then `ITERATIONS` Lloyd steps; returns `(centre, pixel count)` per non-empty cluster.
fn kmeans(points: &[Lab], k: usize) -> Vec<(Lab, usize)> {
    if points.is_empty() {
        return Vec::new();
    }
    let mut rng = Rng(SEED);
    let mut centres = vec![points[(rng.next() % points.len() as u64) as usize]];
    let mut d2: Vec<f64> = points.iter().map(|&p| dist2(p, centres[0])).collect();
    while centres.len() < k {
        let total: f64 = d2.iter().sum();
        if total <= 0.0 {
            break;
        }
        let target = rng.unit() * total;
        let mut acc = 0.0;
        let mut pick = points.len() - 1;
        for (i, d) in d2.iter().enumerate() {
            acc += d;
            if acc > target && *d > 0.0 {
                pick = i;
                break;
            }
        }
        centres.push(points[pick]);
        for (d, &p) in d2.iter_mut().zip(points) {
            *d = d.min(dist2(p, points[pick]));
        }
    }
    let mut assign = vec![0usize; points.len()];
    for _ in 0..ITERATIONS {
        for (a, &p) in assign.iter_mut().zip(points) {
            let mut best = (f64::MAX, 0);
            for (j, &c) in centres.iter().enumerate() {
                let d = dist2(p, c);
                if d < best.0 {
                    best = (d, j);
                }
            }
            *a = best.1;
        }
        let mut sums = vec![([0.0; 3], 0usize); centres.len()];
        for (&a, p) in assign.iter().zip(points) {
            for (s, v) in sums[a].0.iter_mut().zip(p) {
                *s += v;
            }
            sums[a].1 += 1;
        }
        for (c, (s, n)) in centres.iter_mut().zip(&sums) {
            if *n > 0 {
                *c = s.map(|v| v / *n as f64);
            }
        }
    }
    let mut counts = vec![0usize; centres.len()];
    for &a in &assign {
        counts[a] += 1;
    }
    centres.into_iter().zip(counts).filter(|&(_, n)| n > 0).collect()
}

/// Merge clusters closer than `thr` (weighted mean), nearest pair first.
fn merge(mut cl: Vec<(Lab, usize)>, thr: f64) -> Vec<(Lab, usize)> {
    loop {
        let mut best: Option<(f64, usize, usize)> = None;
        for i in 0..cl.len() {
            for j in i + 1..cl.len() {
                let d = dist2(cl[i].0, cl[j].0).sqrt();
                if d < thr && best.is_none_or(|b| d < b.0) {
                    best = Some((d, i, j));
                }
            }
        }
        let Some((_, i, j)) = best else { return cl };
        let (b, a) = (cl.remove(j), cl[i]);
        let n = (a.1 + b.1) as f64;
        let c = [0, 1, 2].map(|k| (a.0[k] * a.1 as f64 + b.0[k] * b.1 as f64) / n);
        cl[i] = (c, a.1 + b.1);
    }
}

fn round4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

/// Clusters of `points`, largest first, as `(centre, pixels)`; ties break on lightness so the order is total.
fn clusters(points: &[Lab], k: usize, thr: f64, denom: usize) -> Vec<(Lab, usize)> {
    let mut cl = merge(kmeans(points, k), thr);
    cl.retain(|c| c.1 as f64 >= MIN_SHARE * denom as f64);
    cl.sort_by(|a, b| b.1.cmp(&a.1).then(b.0[0].total_cmp(&a.0[0])));
    cl
}

/// The palette of one or more frames (pixels pooled): `{ground, accents, chromatic_share}`.
///
/// `ground`: up to 3 neutral clusters, `share` = fraction of the whole frame. `accents`: up to 5 chromatic
/// clusters with their colour `family`, `share` = fraction of the chromatic area. `chromatic_share`: fraction of
/// the frame that is chromatic. All shares are rounded to 4 decimals.
pub fn measure(grids: &[&Grid]) -> Value {
    let (mut neutral, mut chromatic) = (Vec::new(), Vec::new());
    let mut total = 0usize;
    for &p in grids.iter().flat_map(|g| g.iter()) {
        total += 1;
        let lab = to_oklab(p);
        if chroma(lab) < NEUTRAL_CHROMA { neutral.push(lab) } else { chromatic.push(lab) }
    }
    let ground: Vec<Value> = clusters(&neutral, GROUND_K, MERGE_GROUND, total)
        .into_iter()
        .take(GROUND_K)
        .map(|(c, n)| json!({ "hex": to_hex(c), "share": round4(n as f64 / total as f64) }))
        .collect();
    let accents: Vec<Value> = clusters(&chromatic, ACCENT_K, MERGE_ACCENT, chromatic.len())
        .into_iter()
        .take(ACCENT_K)
        .map(|(c, n)| json!({ "hex": to_hex(c), "share": round4(n as f64 / chromatic.len() as f64), "family": family(c) }))
        .collect();
    let chromatic_share = if total == 0 { 0.0 } else { chromatic.len() as f64 / total as f64 };
    json!({ "ground": ground, "accents": accents, "chromatic_share": round4(chromatic_share) })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROUND: [u8; 3] = [0xea, 0xe8, 0xe3];
    const TEAL: [u8; 3] = [0x6a, 0x9f, 0x9f];
    const ORANGE: [u8; 3] = [0xe8, 0x7a, 0x1e];

    fn canvas(w: u32, h: u32, bg: [u8; 3], blocks: &[(u32, u32, u32, u32, [u8; 3])]) -> Vec<u8> {
        let mut v = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let c = blocks.iter().find(|b| x >= b.0 && x < b.0 + b.2 && y >= b.1 && y < b.1 + b.3).map_or(bg, |b| b.4);
                v.extend([c[0], c[1], c[2], 255]);
            }
        }
        v
    }

    fn palette(rgba: &[u8], w: u32, h: u32) -> Value {
        measure(&[&grid(rgba, w, h).unwrap()])
    }

    #[test]
    fn a_teal_block_on_a_neutral_ground_is_one_teal_accent_with_its_share() {
        // 192x108 -> 96x54 (2x2 boxes); the block is 48x36 px: 24 x 18 cells of 96 x 54 = 432 / 5184
        let p = palette(&canvas(192, 108, GROUND, &[(40, 20, 48, 36, TEAL)]), 192, 108);
        let accents = p["accents"].as_array().unwrap();
        assert_eq!(accents.len(), 1, "{p}");
        assert_eq!((accents[0]["hex"].as_str(), accents[0]["family"].as_str()), (Some("#6a9f9f"), Some("teal/cyan")));
        assert_eq!(accents[0]["share"].as_f64(), Some(1.0));
        let want = round4(432.0 / 5184.0);
        assert_eq!(p["chromatic_share"].as_f64(), Some(want));
        let ground = p["ground"].as_array().unwrap();
        assert_eq!(ground[0]["hex"].as_str(), Some("#eae8e3"));
        assert_eq!(ground[0]["share"].as_f64(), Some(round4(1.0 - 432.0 / 5184.0)));
    }

    #[test]
    fn accents_split_by_area_and_are_named_by_family() {
        let p = palette(&canvas(96, 54, GROUND, &[(0, 0, 30, 10, TEAL), (0, 20, 10, 10, ORANGE)]), 96, 54);
        let a = p["accents"].as_array().unwrap();
        assert_eq!(a.len(), 2, "{p}");
        assert_eq!((a[0]["family"].as_str(), a[0]["share"].as_f64()), (Some("teal/cyan"), Some(0.75)));
        assert_eq!((a[1]["family"].as_str(), a[1]["share"].as_f64(), a[1]["hex"].as_str()), (Some("orange"), Some(0.25), Some("#e87a1e")));
    }

    #[test]
    fn all_grey_has_no_accents() {
        let p = palette(&canvas(96, 54, [128, 128, 128], &[(0, 0, 40, 20, [40, 40, 40])]), 96, 54);
        assert_eq!(p["accents"], json!([]));
        assert_eq!(p["chromatic_share"].as_f64(), Some(0.0));
        assert_eq!(p["ground"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn families_follow_the_oklch_hue() {
        for (rgb, want) in [
            ([0xe0, 0x20, 0x20], "red/pink"),
            ([0xff, 0x69, 0xb4], "red/pink"),
            ([0xff, 0x80, 0x00], "orange"),
            ([0xd4, 0xa0, 0x17], "gold/yellow"),
            ([0x20, 0xb0, 0x40], "green"),
            ([0x00, 0xb0, 0xb0], "teal/cyan"),
            ([0x30, 0x60, 0xf0], "blue"),
            ([0x80, 0x30, 0xf0], "violet"),
            ([0xe0, 0x20, 0xd0], "magenta"),
        ] {
            assert_eq!(family(to_oklab(rgb)), want, "{rgb:?}");
        }
    }

    #[test]
    fn the_same_pixels_give_the_same_palette() {
        // a noisy, many-coloured frame, larger than the grid, from a fixed generator
        let (w, h) = (400u32, 300u32);
        let mut s = 12_345u32;
        let rgba: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let band = ((i % w) / 80) as u8 * 50;
                [band.wrapping_add((s >> 24) as u8 % 40), (s >> 16) as u8 % 90 + 60, (s >> 8) as u8 % 200, 255]
            })
            .collect();
        let a = palette(&rgba, w, h);
        let b = palette(&rgba, w, h);
        assert_eq!(a, b);
        assert!(a["accents"].as_array().unwrap().len() <= ACCENT_K && a["ground"].as_array().unwrap().len() <= GROUND_K);
        assert_eq!(serde_json::to_string(&a).unwrap(), serde_json::to_string(&b).unwrap());
    }

    #[test]
    fn pooling_stills_weighs_every_pixel_alike() {
        let a = grid(&canvas(96, 54, GROUND, &[]), 96, 54).unwrap();
        let b = grid(&canvas(96, 54, GROUND, &[(0, 0, 96, 54, TEAL)]), 96, 54).unwrap();
        let p = measure(&[&a, &b]);
        assert_eq!(p["chromatic_share"].as_f64(), Some(0.5));
    }

    #[test]
    fn grid_downsamples_the_long_side_and_refuses_a_mismatched_buffer() {
        assert_eq!(grid(&canvas(1920, 1080, GROUND, &[]), 1920, 1080).unwrap().len(), 96 * 54);
        assert_eq!(grid(&canvas(1080, 1920, GROUND, &[]), 1080, 1920).unwrap().len(), 54 * 96);
        assert!(grid(&[0; 12], 2, 2).is_none());
    }
}
