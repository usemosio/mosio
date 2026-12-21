//! Clip colour correction (`grade` on a clip): exposure, contrast, saturation and temperature applied to the decoded
//! picture before it is composited.
//!
//! Exposure and temperature are gains in linear light (sRGB transfer undone, gain applied, transfer redone), contrast
//! pivots on mid grey in the encoded values, the three folded into one 256-entry table per channel. Saturation then
//! mixes each pixel with its Rec. 709 luma in integer arithmetic. Everything after the tables is integer, so the
//! same frame and grade give the same bytes on every machine.

use crate::composite::Alpha;
use crate::project::Grade;

/// Per-channel gains at temperature +1 (warmer: red up, blue down). About 1 000 K of a camera's white balance.
const WARM: [f64; 3] = [1.12, 1.0, 0.86];

#[derive(Debug, Clone)]
pub struct GradeLut {
    lut: [[u8; 256]; 3],
    /// saturation x 256
    sat: i32,
    alpha: Alpha,
}

fn to_linear(x: f64) -> f64 {
    if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
}

fn to_srgb(x: f64) -> f64 {
    if x <= 0.003_130_8 { x * 12.92 } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 }
}

impl GradeLut {
    /// `None` when the grade changes nothing (no work per frame, and the clip keeps every fast path).
    pub fn new(g: &Grade, alpha: Alpha) -> Option<GradeLut> {
        let ev = g.exposure.unwrap_or(0.0);
        let contrast = g.contrast.unwrap_or(1.0);
        let sat = g.saturation.unwrap_or(1.0);
        let t = g.temperature.unwrap_or(0.0);
        if ev == 0.0 && contrast == 1.0 && sat == 1.0 && t == 0.0 {
            return None;
        }
        let mut lut = [[0u8; 256]; 3];
        for (c, table) in lut.iter_mut().enumerate() {
            let gain = 2f64.powf(ev) * if t >= 0.0 { 1.0 + t * (WARM[c] - 1.0) } else { 1.0 / (1.0 - t * (WARM[c] - 1.0)) };
            for (v, out) in table.iter_mut().enumerate() {
                let s = to_srgb((to_linear(v as f64 / 255.0) * gain).min(1.0));
                let y = ((s - 0.5) * contrast + 0.5).clamp(0.0, 1.0);
                *out = (y * 255.0).round() as u8;
            }
        }
        Some(GradeLut { lut, sat: (sat * 256.0).round() as i32, alpha })
    }

    /// Grade RGBA pixels in place. Straight alpha is graded on its colour; premultiplied colour is kept at or under
    /// its alpha.
    pub fn apply(&self, rgba: &mut [u8]) {
        let pre = self.alpha == Alpha::Premultiplied;
        for px in rgba.as_chunks_mut::<4>().0 {
            let mut c = [self.lut[0][px[0] as usize] as i32, self.lut[1][px[1] as usize] as i32, self.lut[2][px[2] as usize] as i32];
            if self.sat != 256 {
                let l = (54 * c[0] + 183 * c[1] + 19 * c[2] + 128) >> 8;
                for v in &mut c {
                    *v = l + (((*v - l) * self.sat + 128) >> 8);
                }
            }
            let max = if pre { px[3] as i32 } else { 255 };
            for k in 0..3 {
                px[k] = c[k].clamp(0, max) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(exposure: f64, contrast: f64, saturation: f64, temperature: f64) -> Grade {
        Grade { exposure: Some(exposure), contrast: Some(contrast), saturation: Some(saturation), temperature: Some(temperature) }
    }

    fn graded(gr: &Grade, px: [u8; 4]) -> [u8; 4] {
        let mut b = px.to_vec();
        GradeLut::new(gr, Alpha::Straight).unwrap().apply(&mut b);
        [b[0], b[1], b[2], b[3]]
    }

    #[test]
    fn identity_is_none() {
        assert!(GradeLut::new(&Grade::default(), Alpha::Straight).is_none());
        assert!(GradeLut::new(&g(0.0, 1.0, 1.0, 0.0), Alpha::Straight).is_none());
    }

    #[test]
    fn exposure_is_a_stop_in_linear_light() {
        // mid grey (sRGB 118 is about 18 % linear) up one stop is about 36 % linear, sRGB 163
        let p = graded(&g(1.0, 1.0, 1.0, 0.0), [118, 118, 118, 255]);
        assert!((p[0] as i32 - 163).abs() <= 1, "{p:?}");
        // black stays black, white clips, alpha untouched
        assert_eq!(graded(&g(1.0, 1.0, 1.0, 0.0), [0, 0, 0, 77]), [0, 0, 0, 77]);
        assert_eq!(graded(&g(1.0, 1.0, 1.0, 0.0), [250, 250, 250, 255])[0], 255);
        assert!(graded(&g(-1.0, 1.0, 1.0, 0.0), [118, 118, 118, 255])[0] < 118);
    }

    #[test]
    fn contrast_pivots_on_mid_grey_and_saturation_keeps_luma() {
        let lo = graded(&g(0.0, 1.5, 1.0, 0.0), [64, 64, 64, 255]);
        let hi = graded(&g(0.0, 1.5, 1.0, 0.0), [192, 192, 192, 255]);
        assert!(lo[0] < 64 && hi[0] > 192, "{lo:?} {hi:?}");
        assert!((graded(&g(0.0, 1.5, 1.0, 0.0), [128, 128, 128, 255])[0] as i32 - 128).abs() <= 1);
        let bw = graded(&g(0.0, 1.0, 0.0, 0.0), [200, 40, 40, 255]);
        assert!(bw[0] == bw[1] && bw[1] == bw[2], "{bw:?}");
        let vivid = graded(&g(0.0, 1.0, 1.5, 0.0), [200, 100, 100, 255]);
        assert!(vivid[0] > 200 && vivid[1] < 100, "{vivid:?}");
    }

    #[test]
    fn temperature_warms_and_cools() {
        let warm = graded(&g(0.0, 1.0, 1.0, 1.0), [128, 128, 128, 255]);
        let cool = graded(&g(0.0, 1.0, 1.0, -1.0), [128, 128, 128, 255]);
        assert!(warm[0] > warm[2] && cool[2] > cool[0], "{warm:?} {cool:?}");
        assert_eq!(warm[1], 128);
    }

    #[test]
    fn premultiplied_colour_stays_under_alpha() {
        let mut b = vec![100, 100, 100, 110];
        GradeLut::new(&g(2.0, 1.0, 1.0, 0.0), Alpha::Premultiplied).unwrap().apply(&mut b);
        assert!(b[..3].iter().all(|&v| v <= 110), "{b:?}");
    }
}
