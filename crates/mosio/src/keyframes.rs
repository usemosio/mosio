//! Animated clip transform (`transform_keys`): resolve the keys once, then evaluate the transform at any clip-local
//! frame. Position and rotation interpolate linearly in value; scale interpolates in log space, so a zoom from 1x to
//! 2x feels as even as one from 2x to 4x. Pure arithmetic on the frame number: the same frame always gives the same
//! transform, whichever worker renders it.

use crate::project::{Transform, TransformKey};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ease {
    InOut,
    Linear,
    Hold,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    pub frame: u32,
    pub t: Transform,
    pub ease: Ease,
}

/// Full keys from the project's partial ones: a field a key leaves out keeps the previous key's value, and the
/// first key starts from `base` (the clip's static `transform`, else the identity).
pub fn resolve(keys: &[TransformKey], base: Option<&Transform>) -> Vec<Key> {
    let mut cur = base.cloned().unwrap_or(Transform { x: 0.0, y: 0.0, scale: 1.0, rotation: 0.0 });
    keys.iter()
        .map(|k| {
            cur = Transform {
                x: k.x.unwrap_or(cur.x),
                y: k.y.unwrap_or(cur.y),
                scale: k.scale.unwrap_or(cur.scale),
                rotation: k.rotation.unwrap_or(cur.rotation),
            };
            let ease = match k.ease.as_deref() {
                Some("linear") => Ease::Linear,
                Some("hold") => Ease::Hold,
                _ => Ease::InOut,
            };
            Key { frame: k.frame, t: cur.clone(), ease }
        })
        .collect()
}

/// The transform at clip-local frame `k`: the first key's before it, the last key's after it.
pub fn at(keys: &[Key], k: u32) -> Transform {
    let i = keys.partition_point(|key| key.frame <= k);
    if i == 0 {
        return keys[0].t.clone();
    }
    let a = &keys[i - 1];
    let Some(b) = keys.get(i) else { return a.t.clone() };
    let u = (k - a.frame) as f64 / (b.frame - a.frame) as f64;
    let u = match a.ease {
        Ease::Hold => 0.0,
        Ease::Linear => u,
        // smootherstep: zero velocity and acceleration at both keys, so chained moves do not jerk
        Ease::InOut => u * u * u * (u * (u * 6.0 - 15.0) + 10.0),
    };
    let lerp = |p: f64, q: f64| p + (q - p) * u;
    Transform {
        x: lerp(a.t.x, b.t.x),
        y: lerp(a.t.y, b.t.y),
        scale: (a.t.scale.ln() + (b.t.scale.ln() - a.t.scale.ln()) * u).exp(),
        rotation: lerp(a.t.rotation, b.t.rotation),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(frame: u32, x: Option<f64>, scale: Option<f64>, ease: Option<&str>) -> TransformKey {
        TransformKey { frame, x, scale, ease: ease.map(String::from), ..Default::default() }
    }

    #[test]
    fn missing_fields_carry_over_and_ends_hold() {
        let base = Transform { x: 10.0, y: 20.0, scale: 1.0, rotation: 0.0 };
        let keys = resolve(&[key(10, None, Some(2.0), Some("linear")), key(20, Some(50.0), None, None)], Some(&base));
        assert_eq!(keys[0].t, Transform { x: 10.0, y: 20.0, scale: 2.0, rotation: 0.0 });
        assert_eq!(keys[1].t, Transform { x: 50.0, y: 20.0, scale: 2.0, rotation: 0.0 });
        assert_eq!(at(&keys, 0), keys[0].t);
        assert_eq!(at(&keys, 10), keys[0].t);
        assert_eq!(at(&keys, 20), keys[1].t);
        assert_eq!(at(&keys, 99), keys[1].t);
        assert!((at(&keys, 15).x - 30.0).abs() < 1e-9);
    }

    #[test]
    fn scale_moves_evenly_in_log_space() {
        let keys = resolve(&[key(0, None, Some(1.0), Some("linear")), key(10, None, Some(4.0), None)], None);
        assert!((at(&keys, 5).scale - 2.0).abs() < 1e-9);
    }

    #[test]
    fn in_out_starts_and_ends_slowly_and_hold_jumps() {
        let keys = resolve(&[key(0, Some(0.0), None, None), key(100, Some(100.0), None, None)], None);
        let x = |k| at(&keys, k).x;
        assert!(x(1) < 0.1 && x(99) > 99.9, "{} {}", x(1), x(99));
        assert!((x(50) - 50.0).abs() < 1e-9);
        let keys = resolve(&[key(0, Some(0.0), None, Some("hold")), key(10, Some(100.0), None, None)], None);
        assert_eq!(at(&keys, 9).x, 0.0);
        assert_eq!(at(&keys, 10).x, 100.0);
    }
}
