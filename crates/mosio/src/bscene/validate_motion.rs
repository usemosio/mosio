//! Validation of the camera path and the animations.

use super::*;

pub(super) fn validate_path(v: &mut V, p: &CamPath) {
    let at = "/camera/path";
    v.choice(&format!("{at}/kind"), &p.kind, PATH_KINDS);
    v.ease(&format!("{at}/ease"), &p.ease);
    v.span(at, p.t0_s, p.t1_s);
    for (n, x) in [("azimuth_deg", p.azimuth_deg), ("elevation_deg", p.elevation_deg), ("distance", p.distance), ("height", p.height)] {
        for (i, y) in x.iter().flat_map(|x| x.vals()).enumerate() {
            let (lo, hi) = match n {
                "azimuth_deg" => (-3600.0, 3600.0),
                "elevation_deg" => (-89.0, 89.0),
                "distance" => (1e-6, 100000.0),
                _ => (-1000.0, 1000.0),
            };
            v.range(&format!("{at}/{n}/{i}"), y, lo, hi);
        }
    }
    let pair = |x: Option<Num2>| matches!(x, Some(Num2::Pair(_)));
    let has_pts = !p.points.is_empty();
    match p.kind.as_str() {
        "orbit" => v.inapplicable(
            at,
            "orbit",
            &[
                ("height", p.height.is_some()),
                ("points", has_pts),
                ("interpolation", p.interpolation.is_some()),
                ("distance as a pair (a dolly moves, an orbit turns)", pair(p.distance)),
            ],
        ),
        "dolly" => v.inapplicable(
            at,
            "dolly",
            &[
                ("height", p.height.is_some()),
                ("points", has_pts),
                ("interpolation", p.interpolation.is_some()),
                ("azimuth_deg as a pair (a dolly moves along one line)", pair(p.azimuth_deg)),
                ("elevation_deg as a pair", pair(p.elevation_deg)),
            ],
        ),
        "crane" => v.inapplicable(
            at,
            "crane",
            &[
                ("elevation_deg (a crane rises by height)", p.elevation_deg.is_some()),
                ("points", has_pts),
                ("interpolation", p.interpolation.is_some()),
                ("distance as a pair", pair(p.distance)),
            ],
        ),
        "points" => {
            v.inapplicable(
                at,
                "points",
                &[
                    ("azimuth_deg", p.azimuth_deg.is_some()),
                    ("elevation_deg", p.elevation_deg.is_some()),
                    ("distance", p.distance.is_some()),
                    ("height", p.height.is_some()),
                ],
            );
            if p.points.len() < 2 || p.points.len() > MAX_POINTS {
                v.out.push(prob(
                    "E_BSCENE_VALUE",
                    &format!("{at}/points"),
                    format!("{} points", p.points.len()),
                    format!("give 2..{MAX_POINTS} world positions"),
                ));
            }
            for (i, q) in p.points.iter().enumerate() {
                v.point(&format!("{at}/points/{i}"), q);
            }
            if let Some(i) = &p.interpolation {
                v.choice(&format!("{at}/interpolation"), i, &["smooth", "linear"]);
            }
        }
        _ => {}
    }
}

pub(super) fn validate_anim(v: &mut V, a: &Animation, i: usize) {
    let at = format!("/animations/{i}");
    v.choice(&format!("{at}/kind"), &a.kind, ANIM_KINDS);
    v.ease(&format!("{at}/ease"), &a.ease);
    if !v.models.contains(a.model.as_str()) {
        let known: Vec<&str> = v.models.iter().copied().collect();
        v.out.push(prob(
            "E_BSCENE_REF",
            &format!("{at}/model"),
            format!("no model with id {:?}", a.model),
            format!("use one of: {}", known.join(", ")),
        ));
    }
    let has_keys = !a.keys.is_empty();
    match a.kind.as_str() {
        "turntable" => {
            v.span(&at, a.t0_s, a.t1_s);
            v.inapplicable(
                &at,
                "turntable",
                &[
                    ("factor", a.factor.is_some()),
                    ("mode", a.mode.is_some()),
                    ("from", a.from.is_some()),
                    ("to", a.to.is_some()),
                    ("keys", has_keys),
                ],
            );
            if let Some(t) = a.turns {
                v.range(&format!("{at}/turns"), t, -1000.0, 1000.0);
            }
            if let Some(x) = &a.axis {
                v.choice(&format!("{at}/axis"), x, &["x", "y", "z"]);
            }
        }
        "exploded" => {
            v.span(&at, a.t0_s, a.t1_s);
            v.inapplicable(&at, "exploded", &[("turns", a.turns.is_some()), ("keys", has_keys)]);
            if let Some(f) = a.factor {
                v.range(&format!("{at}/factor"), f, 0.0, 100.0);
            }
            for (n, x) in [("from", a.from), ("to", a.to)] {
                if let Some(x) = x {
                    v.range(&format!("{at}/{n}"), x, -10.0, 10.0);
                }
            }
            if let Some(m) = &a.mode {
                v.choice(&format!("{at}/mode"), m, &["radial", "axis"]);
            }
            if let Some(x) = &a.axis {
                v.choice(&format!("{at}/axis"), x, &["x", "y", "z"]);
                if a.mode.as_deref() != Some("axis") {
                    v.out.push(prob(
                        "E_BSCENE_VALUE",
                        &format!("{at}/axis"),
                        "axis only applies to mode \"axis\"",
                        "set mode to \"axis\" or remove axis",
                    ));
                }
            } else if a.mode.as_deref() == Some("axis") {
                v.out.push(prob("E_BSCENE_VALUE", &format!("{at}/axis"), "mode \"axis\" needs an axis", "add \"axis\": \"z\" (x, y or z)"));
            }
        }
        "keyframes" => {
            v.inapplicable(
                &at,
                "keyframes",
                &[
                    ("turns", a.turns.is_some()),
                    ("axis", a.axis.is_some()),
                    ("factor", a.factor.is_some()),
                    ("mode", a.mode.is_some()),
                    ("from", a.from.is_some()),
                    ("to", a.to.is_some()),
                    ("t0_s", a.t0_s.is_some()),
                    ("t1_s", a.t1_s.is_some()),
                ],
            );
            if a.keys.len() < 2 || a.keys.len() > MAX_KEYS {
                v.out.push(prob(
                    "E_BSCENE_LIMIT",
                    &format!("{at}/keys"),
                    format!("{} keys", a.keys.len()),
                    format!("give 2..{MAX_KEYS} keys"),
                ));
            }
            let mut last = -1.0f64;
            for (k, key) in a.keys.iter().enumerate() {
                let kat = format!("{at}/keys/{k}");
                if !(key.t_s.is_finite() && key.t_s >= 0.0 && key.t_s <= v.duration + 1e-9) {
                    v.out.push(prob(
                        "E_BSCENE_TIME",
                        &format!("{kat}/t_s"),
                        format!("{} s is outside the render (0..{:.4} s)", key.t_s, v.duration),
                        "keys are seconds from the start",
                    ));
                } else if key.t_s <= last {
                    v.out.push(prob(
                        "E_BSCENE_TIME",
                        &format!("{kat}/t_s"),
                        format!("{} s is not after the previous key ({last} s)", key.t_s),
                        "keys must be in strictly increasing time order",
                    ));
                }
                last = last.max(key.t_s);
                if key.position.is_none() && key.rotation_deg.is_none() && key.scale.is_none() {
                    v.out.push(prob("E_BSCENE_VALUE", &kat, "key sets no channel", "set position, rotation_deg or scale"));
                }
                if let Some(p) = &key.position {
                    v.point(&format!("{kat}/position"), p);
                }
                if let Some(r) = &key.rotation_deg {
                    for (j, x) in r.iter().enumerate() {
                        v.range(&format!("{kat}/rotation_deg/{j}"), *x, -3600.0, 3600.0);
                    }
                }
                if let Some(x) = key.scale {
                    v.positive(&format!("{kat}/scale"), x, 1000.0);
                }
                if let Some(e) = &key.ease {
                    v.ease(&format!("{kat}/ease"), e);
                }
            }
        }
        _ => {}
    }
}
