use super::*;

// --------------------------------------------------------------------------------------------------- curves

pub fn ease(name: &str, x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    match name {
        "ease_in" => x * x * x,
        "ease_out" => 1.0 - (1.0 - x).powi(3),
        "ease_in_out" => {
            if x < 0.5 {
                4.0 * x * x * x
            } else {
                1.0 - (-2.0 * x + 2.0).powi(3) / 2.0
            }
        }
        "sine_in_out" => -((std::f64::consts::PI * x).cos() - 1.0) / 2.0,
        "back_out" => {
            let (c1, c3) = (1.70158, 2.70158);
            1.0 + c3 * (x - 1.0).powi(3) + c1 * (x - 1.0).powi(2)
        }
        _ => x,
    }
}

pub(super) fn r9(x: f64) -> f64 {
    let y = (x * 1e9).round() / 1e9;
    if y == 0.0 { 0.0 } else { y }
}

/// Eased progress 0..1 of frame `f` over the span `[t0, t1]` seconds (held before and after).
pub fn progress(f: u32, fps: u32, t0: f64, t1: f64, ease_name: &str) -> f64 {
    let t = f as f64 / fps as f64;
    ease(ease_name, ((t - t0) / (t1 - t0)).clamp(0.0, 1.0))
}

pub(super) fn lerp(a: f64, b: f64, u: f64) -> f64 {
    a + (b - a) * u
}

/// Catmull-Rom through `pts` at `u` in 0..1 (uniform parameter, end points repeated).
pub(super) fn spline(pts: &[[f64; 3]], u: f64, smooth: bool) -> [f64; 3] {
    let n = pts.len();
    let x = u.clamp(0.0, 1.0) * (n - 1) as f64;
    let i = (x.floor() as usize).min(n - 2);
    let t = x - i as f64;
    let p = |k: isize| pts[k.clamp(0, n as isize - 1) as usize];
    let (p0, p1, p2, p3) = (p(i as isize - 1), p(i as isize), p(i as isize + 1), p(i as isize + 2));
    let mut o = [0.0; 3];
    for a in 0..3 {
        o[a] = if smooth {
            0.5 * ((2.0 * p1[a])
                + (-p0[a] + p2[a]) * t
                + (2.0 * p0[a] - 5.0 * p1[a] + 4.0 * p2[a] - p3[a]) * t * t
                + (-p0[a] + 3.0 * p1[a] - 3.0 * p2[a] + p3[a]) * t * t * t)
        } else {
            lerp(p1[a], p2[a], t)
        };
    }
    o
}

/// One keyframed channel (position / rotation / scale of a model) per frame, from the keys that set it.
pub(super) fn channel(
    keys: &[Key],
    get: impl Fn(&Key) -> Option<Vec<f64>>,
    frames: u32,
    fps: u32,
    default_ease: &str,
) -> Option<Vec<Vec<f64>>> {
    let set: Vec<(f64, Vec<f64>, &str)> =
        keys.iter().filter_map(|k| get(k).map(|v| (k.t_s, v, k.ease.as_deref().unwrap_or(default_ease)))).collect();
    if set.is_empty() {
        return None;
    }
    Some(
        (0..frames)
            .map(|f| {
                let t = f as f64 / fps as f64;
                let vals = if t <= set[0].0 {
                    set[0].1.clone()
                } else if t >= set[set.len() - 1].0 {
                    set[set.len() - 1].1.clone()
                } else {
                    let i = set.iter().rposition(|k| k.0 <= t).unwrap_or(0);
                    let (a, b) = (&set[i], &set[i + 1]);
                    let u = ease(a.2, (t - a.0) / (b.0 - a.0));
                    a.1.iter().zip(&b.1).map(|(x, y)| lerp(*x, *y, u)).collect()
                };
                vals.into_iter().map(r9).collect()
            })
            .collect(),
    )
}

pub(super) fn curve(f: impl Fn(u32) -> f64, frames: u32) -> Vec<f64> {
    (0..frames).map(|k| r9(f(k))).collect()
}

pub(super) fn rgb_tint(hex: &str, tint: Option<&str>) -> String {
    let Some(t) = tint else { return hex.to_string() };
    let ch = |s: &str, i: usize| u8::from_str_radix(&s[1 + 2 * i..3 + 2 * i], 16).unwrap_or(255) as u32;
    format!("#{:02x}{:02x}{:02x}", ch(hex, 0) * ch(t, 0) / 255, ch(hex, 1) * ch(t, 1) / 255, ch(hex, 2) * ch(t, 2) / 255)
}

// ------------------------------------------------------------------------------------------------- the plan

/// Everything the driver is told, and the only thing it is told. `models` carries the project-relative path only; the
/// driver gets the resolved absolute file from the job (host-verified), so the plan hash is path independent.
pub fn plan(s: &Spec, frames: u32, fps: u32) -> Value {
    let dur = frames as f64 / fps as f64;
    // materials: preset expanded, explicit fields on top; the driver sets only what is present
    let mut materials = serde_json::Map::new();
    for m in &s.models {
        let mut per = serde_json::Map::new();
        for (name, o) in &m.materials {
            per.insert(name.clone(), material_values(o));
        }
        materials.insert(m.id.clone(), Value::Object(per));
    }
    let ground = s.ground.as_ref().map(|g| {
        let o =
            MaterialOverride { preset: Some(g.preset.clone()), color: g.color.clone(), roughness: None, metallic: None, emission: None };
        json!({ "size": g.size, "z": g.z, "material": material_values(&o) })
    });
    let tint = s.lighting.color.as_deref();
    let rig: Vec<Value> = rig_lights(&s.lighting.rig)
        .iter()
        .map(|(kind, az, el, dist, size, w, col)| {
            json!({ "kind": kind, "azimuth_deg": az + s.lighting.rotation_deg, "elevation_deg": el, "distance_r": dist, "size_r": size,
                    "energy": r9(w * s.lighting.intensity), "color": rgb_tint(col, tint) })
        })
        .collect();
    let wkind = s.world.kind.clone().unwrap_or_else(|| if s.lighting.rig == "hdri" { "sky".into() } else { "color".into() });
    let sun = (wkind == "sky")
        .then(|| s.world.sun.clone().unwrap_or(Sun { elevation_deg: 35.0, azimuth_deg: 40.0, energy: 3.0, color: warm_white() }));
    let world = json!({
        "kind": wkind, "color": s.world.color, "strength": s.world.strength * if wkind == "sky" { s.lighting.intensity } else { 1.0 },
        "horizon": s.world.horizon.clone().unwrap_or_else(|| if wkind == "sky" { "#dfe8f1".into() } else { "#2a2f3a".into() }),
        "zenith": s.world.zenith.clone().unwrap_or_else(|| if wkind == "sky" { "#5f8fc4".into() } else { "#0b0d12".into() }),
        "ground": "#3b3d40", "sun": sun, "visible_to_camera": s.world.visible_to_camera,
    });
    // camera curve
    let mut cam = serde_json::Map::new();
    if let Some(p) = &s.camera.path {
        let (t0, t1) = (p.t0_s.unwrap_or(0.0), p.t1_s.unwrap_or(dur));
        cam.insert("u".into(), json!(curve(|f| progress(f, fps, t0, t1, &p.ease), frames)));
        if p.kind == "points" {
            let smooth = p.interpolation.as_deref() != Some("linear");
            let u: Vec<f64> = (0..frames).map(|f| progress(f, fps, t0, t1, &p.ease)).collect();
            cam.insert("positions".into(), json!(u.iter().map(|u| spline(&p.points, *u, smooth).map(r9)).collect::<Vec<_>>()));
        }
    }
    let mut anims = Vec::new();
    for a in &s.animations {
        let (t0, t1) = (a.t0_s.unwrap_or(0.0), a.t1_s.unwrap_or(dur));
        let o = match a.kind.as_str() {
            "turntable" => {
                let turns = a.turns.unwrap_or(1.0);
                json!({ "angle_deg": curve(|f| 360.0 * turns * progress(f, fps, t0, t1, &a.ease), frames), "axis": a.axis.clone().unwrap_or_else(|| "z".into()) })
            }
            "exploded" => {
                let (from, to) = (a.from.unwrap_or(0.0), a.to.unwrap_or(1.0));
                json!({ "amount": curve(|f| lerp(from, to, progress(f, fps, t0, t1, &a.ease)), frames), "factor": a.factor.unwrap_or(1.0),
                        "mode": a.mode.clone().unwrap_or_else(|| "radial".into()), "axis": a.axis })
            }
            _ => json!({
                "position": channel(&a.keys, |k| k.position.map(|p| p.to_vec()), frames, fps, &a.ease),
                "rotation_deg": channel(&a.keys, |k| k.rotation_deg.map(|p| p.to_vec()), frames, fps, &a.ease),
                "scale": channel(&a.keys, |k| k.scale.map(|x| vec![x]), frames, fps, &a.ease),
            }),
        };
        let mut o = o;
        o["kind"] = json!(a.kind);
        o["model"] = json!(a.model);
        anims.push(o);
    }
    json!({
        "schema": "mosio.blender-plan/1", "frames": frames, "fps": fps, "spec": s,
        "expanded": { "materials": materials, "ground": ground, "rig_lights": rig, "world": world },
        "curves": { "camera": cam, "animations": anims },
    })
}

pub(super) fn material_values(o: &MaterialOverride) -> Value {
    let base = o.preset.as_deref().and_then(|p| PRESETS.iter().find(|x| x.0 == p));
    let mut m = serde_json::Map::new();
    if let Some((_, col, metal, rough, trans, ior, em)) = base {
        m.insert("base_color".into(), json!(col));
        m.insert("metallic".into(), json!(metal));
        m.insert("roughness".into(), json!(rough));
        m.insert("transmission".into(), json!(trans));
        m.insert("ior".into(), json!(ior));
        if *em > 0.0 {
            m.insert("emission_color".into(), json!("#ffffff"));
            m.insert("emission_strength".into(), json!(em));
        }
    }
    if let Some(c) = &o.color {
        m.insert("base_color".into(), json!(c));
    }
    if let Some(x) = o.roughness {
        m.insert("roughness".into(), json!(x));
    }
    if let Some(x) = o.metallic {
        m.insert("metallic".into(), json!(x));
    }
    if let Some(e) = &o.emission {
        m.insert("emission_color".into(), json!(e.color));
        m.insert("emission_strength".into(), json!(e.strength));
    }
    Value::Object(m)
}
