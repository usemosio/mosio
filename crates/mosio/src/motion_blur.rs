//! Motion blur by sub-frame accumulation (`__mosio.motionBlur({ samples, shutter, ranges })` in a scene script).
//!
//! A captured frame `f` becomes the mean of `samples` images taken at scene times spread evenly over the open shutter,
//! which closes on the frame itself: `f - shutter * k / samples` for `k = samples - 1 .. 0`. The schedule comes from
//! the page (`__mosio._blurPlan(f)`), so every capture samples the same instants. Time comes only from the
//! (fractional) frame number, so the result is as deterministic as any frame. The mean is exact integer arithmetic
//! (rounded half up), so the same sub-images always give the same bytes.

use anyhow::{Result, bail};

#[derive(Debug, Clone, PartialEq)]
pub struct Blur {
    pub samples: u32,
    pub shutter: f64,
    /// scene seconds; `None` = the whole scene
    pub ranges: Option<Vec<(f64, f64)>>,
}

impl Blur {
    /// The page's `__mosio._blur()` answer: `null` (no blur) or `{samples, shutter, ranges}` as the runtime checked it.
    pub fn from_page(v: &serde_json::Value) -> Result<Option<Blur>> {
        if v.is_null() {
            return Ok(None);
        }
        let samples = v["samples"].as_u64().filter(|n| (2..=32).contains(n));
        let shutter = v["shutter"].as_f64().filter(|s| *s > 0.0 && *s <= 1.0);
        let (Some(samples), Some(shutter)) = (samples, shutter) else {
            bail!("E_MOTION_BLUR: bad motion blur settings {v}");
        };
        let ranges = match v["ranges"].as_array() {
            None => None,
            Some(a) => Some(
                a.iter()
                    .map(|r| match (r[0].as_f64(), r[1].as_f64()) {
                        (Some(x), Some(y)) if x <= y => Ok((x, y)),
                        _ => bail!("E_MOTION_BLUR: bad range {r}"),
                    })
                    .collect::<Result<Vec<_>>>()?,
            ),
        };
        Ok(Some(Blur { samples: samples as u32, shutter, ranges }))
    }
}

/// The sub-frame positions of one frame from the page's `__mosio._blurPlan(f)` (the one schedule every capture path
/// shares): empty when the frame is not blurred.
pub fn subs_of(plan: &serde_json::Value) -> Result<Vec<f64>> {
    if plan.is_null() {
        return Ok(vec![]);
    }
    let Some(a) = plan["subs"].as_array() else { bail!("E_MOTION_BLUR: bad blur plan {plan}") };
    a.iter()
        .map(|x| x.as_f64().filter(|v| v.is_finite() && *v >= 0.0).ok_or_else(|| anyhow::anyhow!("E_MOTION_BLUR: bad sub-frame {x}")))
        .collect()
}

/// Running sum of RGBA images of one size.
#[derive(Default)]
pub struct Acc {
    sum: Vec<u32>,
    n: u32,
    w: u32,
    h: u32,
}

impl Acc {
    pub fn add(&mut self, rgba: &[u8], w: u32, h: u32) -> Result<()> {
        if self.n == 0 {
            self.sum = vec![0; rgba.len()];
            (self.w, self.h) = (w, h);
        } else if (w, h) != (self.w, self.h) || rgba.len() != self.sum.len() {
            bail!("E_MOTION_BLUR: sub-frame is {w}x{h}, expected {}x{}", self.w, self.h);
        }
        for (s, &p) in self.sum.iter_mut().zip(rgba) {
            *s += u32::from(p);
        }
        self.n += 1;
        Ok(())
    }

    /// The mean image (rounded half up), as RGBA bytes.
    pub fn mean(&self) -> Vec<u8> {
        let n = self.n.max(1);
        self.sum.iter().map(|&s| ((s + n / 2) / n) as u8).collect()
    }

    /// The mean image as a PNG (what the capture pipeline carries).
    pub fn png(&self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, self.w, self.h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        enc.write_header()?.write_image_data(&self.mean())?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_page_settings() {
        assert_eq!(Blur::from_page(&serde_json::Value::Null).unwrap(), None);
        let b = Blur::from_page(&json!({"samples": 4, "shutter": 0.5, "ranges": [[1.0, 2.0]]})).unwrap().unwrap();
        assert_eq!(b, Blur { samples: 4, shutter: 0.5, ranges: Some(vec![(1.0, 2.0)]) });
        assert!(Blur::from_page(&json!({"samples": 1, "shutter": 0.5})).is_err());
        assert!(Blur::from_page(&json!({"samples": 4, "shutter": 0})).is_err());
        assert!(Blur::from_page(&json!({"samples": 4, "shutter": 0.5, "ranges": [[2.0, 1.0]]})).is_err());
    }

    #[test]
    fn reads_the_page_plan() {
        assert!(subs_of(&serde_json::Value::Null).unwrap().is_empty());
        assert_eq!(subs_of(&json!({"samples": 4, "shutter": 0.5, "subs": [9.625, 9.75, 9.875]})).unwrap(), vec![9.625, 9.75, 9.875]);
        assert!(subs_of(&json!({"subs": [-1.0]})).is_err());
        assert!(subs_of(&json!({})).is_err());
    }

    #[test]
    fn mean_is_exact_and_rounded() {
        let mut a = Acc::default();
        a.add(&[0, 10, 255, 255], 1, 1).unwrap();
        a.add(&[1, 11, 254, 255], 1, 1).unwrap();
        assert_eq!(a.mean(), vec![1, 11, 255, 255]);
        assert!(a.add(&[0; 8], 2, 1).is_err());
        assert!(!a.png().unwrap().is_empty());
    }
}
