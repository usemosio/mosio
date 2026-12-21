use super::*;

// ------------------------------------------------------------------------------------------------ validation

/// One problem: a stable code, where it is, what is wrong and how to fix it.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub code: &'static str,
    pub message: String,
    pub fix: String,
}

pub(super) fn prob(code: &'static str, at: &str, message: impl std::fmt::Display, fix: impl std::fmt::Display) -> Problem {
    Problem { code, message: format!("{at}: {message}"), fix: fix.to_string() }
}

impl Problem {
    pub fn issue(&self, scene: &str) -> Issue {
        Issue { code: self.code, message: format!("{scene}: {}", self.message), fix: format!("{} (see {DOC})", self.fix) }
    }
}

pub(super) fn is_hex(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

pub(super) fn ok_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 48 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub(super) fn oneof(list: &[&str]) -> String {
    list.join(", ")
}

pub(super) struct V<'a> {
    pub(super) out: Vec<Problem>,
    pub(super) models: BTreeSet<&'a str>,
    pub(super) duration: f64,
}

impl V<'_> {
    pub(super) fn range(&mut self, at: &str, x: f64, lo: f64, hi: f64) {
        if !(x.is_finite() && x >= lo && x <= hi) {
            self.out.push(prob("E_BSCENE_VALUE", at, format!("{x} is outside {lo}..{hi}"), format!("use a value from {lo} to {hi}")));
        }
    }
    pub(super) fn positive(&mut self, at: &str, x: f64, hi: f64) {
        if !(x.is_finite() && x > 0.0 && x <= hi) {
            self.out.push(prob("E_BSCENE_VALUE", at, format!("{x} must be above 0 and at most {hi}"), format!("use a value in (0, {hi}]")));
        }
    }
    pub(super) fn point(&mut self, at: &str, p: &[f64; 3]) {
        for (i, x) in p.iter().enumerate() {
            self.range(&format!("{at}/{i}"), *x, -1000.0, 1000.0);
        }
    }
    pub(super) fn hex(&mut self, at: &str, s: &str) {
        if !is_hex(s) {
            self.out.push(prob("E_BSCENE_VALUE", at, format!("colour {s:?} is not #rrggbb"), "write colours as #rrggbb, e.g. \"#ffcc00\""));
        }
    }
    pub(super) fn choice(&mut self, at: &str, s: &str, list: &[&str]) {
        if !list.contains(&s) {
            self.out.push(prob("E_BSCENE_VALUE", at, format!("{s:?} is not valid"), format!("use one of: {}", oneof(list))));
        }
    }
    pub(super) fn ease(&mut self, at: &str, s: &str) {
        if !EASES.contains(&s) {
            self.out.push(prob("E_BSCENE_VALUE", at, format!("unknown ease {s:?}"), format!("use one of: {}", oneof(EASES))));
        }
    }
    pub(super) fn reference(&mut self, at: &str, r: &Ref) {
        match r {
            Ref::Model(id) if !self.models.contains(id.as_str()) => {
                let known: Vec<&str> = self.models.iter().copied().collect();
                self.out.push(prob(
                    "E_BSCENE_REF",
                    at,
                    format!("no model with id {id:?}"),
                    format!(
                        "use a model id ({}) or a point [x, y, z]",
                        if known.is_empty() { "none defined".into() } else { known.join(", ") }
                    ),
                ));
            }
            Ref::Model(_) => {}
            Ref::Point(p) => self.point(at, p),
        }
    }
    pub(super) fn span(&mut self, at: &str, t0: Option<f64>, t1: Option<f64>) {
        let (a, b) = (t0.unwrap_or(0.0), t1.unwrap_or(self.duration));
        for (n, t) in [("t0_s", t0), ("t1_s", t1)] {
            if let Some(t) = t
                && !(t.is_finite() && (0.0..=self.duration + 1e-9).contains(&t))
            {
                self.out.push(prob(
                    "E_BSCENE_TIME",
                    &format!("{at}/{n}"),
                    format!("{t} s is outside the render (0..{:.4} s)", self.duration),
                    "times are seconds from the start; the render is frames/fps long",
                ));
            }
        }
        if a >= b {
            self.out.push(prob("E_BSCENE_TIME", at, format!("t0_s {a} must be before t1_s {b}"), "make the span positive"));
        }
    }
    pub(super) fn inapplicable(&mut self, at: &str, kind: &str, fields: &[(&str, bool)]) {
        for (name, present) in fields {
            if *present {
                self.out.push(prob(
                    "E_BSCENE_VALUE",
                    &format!("{at}/{name}"),
                    format!("does not apply to kind {kind:?}"),
                    format!("remove {name}"),
                ));
            }
        }
    }
}

/// Validate a parsed spec against the render it belongs to (`frames` and `fps` give the time range).
pub fn validate(s: &Spec, frames: u32, fps: u32) -> Vec<Problem> {
    let mut v = V { out: vec![], models: s.models.iter().map(|m| m.id.as_str()).collect(), duration: frames as f64 / fps.max(1) as f64 };
    if s.schema != SCHEMA {
        v.out.push(prob(
            "E_BSCENE_VERSION",
            "/schema",
            format!("{:?} is not a version this engine reads", s.schema),
            format!("set \"schema\": \"{SCHEMA}\""),
        ));
    }
    if frames == 0 || frames > MAX_FRAMES {
        v.out.push(prob("E_BSCENE_LIMIT", "/frames", format!("the render has {frames} frames"), format!("use 1..{MAX_FRAMES} frames")));
    }
    if s.models.len() > MAX_MODELS {
        v.out.push(prob("E_BSCENE_LIMIT", "/models", format!("{} models", s.models.len()), format!("at most {MAX_MODELS}")));
    }
    let mut ids = BTreeSet::new();
    for (i, m) in s.models.iter().enumerate() {
        let at = format!("/models/{i}");
        if !ok_id(&m.id) || !ids.insert(m.id.as_str()) {
            v.out.push(prob(
                "E_BSCENE_VALUE",
                &format!("{at}/id"),
                format!("{:?} is empty, duplicated or not [A-Za-z0-9_-]{{1,48}}", m.id),
                "give every model a unique short id",
            ));
        }
        v.point(&format!("{at}/position"), &m.position);
        for (k, x) in m.rotation_deg.iter().enumerate() {
            v.range(&format!("{at}/rotation_deg/{k}"), *x, -3600.0, 3600.0);
        }
        v.positive(&format!("{at}/scale"), m.scale, 1000.0);
        if let Some(f) = &m.fit {
            if let Some(sz) = f.size {
                v.positive(&format!("{at}/fit/size"), sz, 1000.0);
            }
            v.choice(&format!("{at}/fit/align"), &f.align, ALIGNS);
        }
        if m.materials.len() > MAX_OVERRIDES {
            v.out.push(prob(
                "E_BSCENE_LIMIT",
                &format!("{at}/materials"),
                format!("{} overrides", m.materials.len()),
                format!("at most {MAX_OVERRIDES}"),
            ));
        }
        for (name, o) in &m.materials {
            let at = format!("{at}/materials/{name}");
            if name.is_empty() || name.len() > 128 {
                v.out.push(prob("E_BSCENE_VALUE", &at, "material name is empty or too long", "use the glTF material name or \"*\""));
            }
            if let Some(p) = &o.preset
                && !PRESETS.iter().any(|x| x.0 == p)
            {
                v.out.push(prob(
                    "E_BSCENE_MATERIAL",
                    &format!("{at}/preset"),
                    format!("unknown preset {p:?}"),
                    format!("use one of: {}", preset_names().join(", ")),
                ));
            }
            if let Some(c) = &o.color {
                v.hex(&format!("{at}/color"), c);
            }
            for (n, x) in [("roughness", o.roughness), ("metallic", o.metallic)] {
                if let Some(x) = x {
                    v.range(&format!("{at}/{n}"), x, 0.0, 1.0);
                }
            }
            if let Some(e) = &o.emission {
                v.hex(&format!("{at}/emission/color"), &e.color);
                v.range(&format!("{at}/emission/strength"), e.strength, 0.0, 1000.0);
            }
            if o.preset.is_none() && o.color.is_none() && o.roughness.is_none() && o.metallic.is_none() && o.emission.is_none() {
                v.out.push(prob("E_BSCENE_VALUE", &at, "override sets nothing", "set preset, color, roughness, metallic or emission"));
            }
        }
    }
    if let Some(g) = &s.ground {
        if !PRESETS.iter().any(|x| x.0 == g.preset) {
            v.out.push(prob(
                "E_BSCENE_MATERIAL",
                "/ground/preset",
                format!("unknown preset {:?}", g.preset),
                format!("use one of: {}", preset_names().join(", ")),
            ));
        }
        if let Some(c) = &g.color {
            v.hex("/ground/color", c);
        }
        v.positive("/ground/size", g.size, 1000.0);
        v.range("/ground/z", g.z, -1000.0, 1000.0);
    }
    // lighting
    let l = &s.lighting;
    v.choice("/lighting/rig", &l.rig, RIGS);
    v.positive("/lighting/intensity", l.intensity, 100.0);
    v.range("/lighting/rotation_deg", l.rotation_deg, -3600.0, 3600.0);
    if let Some(c) = &l.color {
        v.hex("/lighting/color", c);
    }
    if let Some(t) = &l.target {
        v.reference("/lighting/target", t);
    }
    if l.lights.len() > MAX_LIGHTS {
        v.out.push(prob("E_BSCENE_LIMIT", "/lighting/lights", format!("{} lights", l.lights.len()), format!("at most {MAX_LIGHTS}")));
    }
    for (i, x) in l.lights.iter().enumerate() {
        let at = format!("/lighting/lights/{i}");
        v.choice(&format!("{at}/kind"), &x.kind, LIGHT_KINDS);
        v.point(&format!("{at}/position"), &x.position);
        if let Some(r) = &x.look_at {
            v.reference(&format!("{at}/look_at"), r);
        }
        v.positive(&format!("{at}/energy"), x.energy, 1.0e6);
        v.hex(&format!("{at}/color"), &x.color);
        v.positive(&format!("{at}/size_m"), x.size_m, 1000.0);
        match (x.kind.as_str(), x.spot_deg) {
            ("spot", Some(d)) => v.range(&format!("{at}/spot_deg"), d, 1.0, 180.0),
            (_, Some(_)) => v.out.push(prob(
                "E_BSCENE_VALUE",
                &format!("{at}/spot_deg"),
                "only a spot light has a cone",
                "remove spot_deg or use kind \"spot\"",
            )),
            _ => {}
        }
    }
    // world
    let w = &s.world;
    let wkind = w.kind.clone().unwrap_or_else(|| if l.rig == "hdri" { "sky".into() } else { "color".into() });
    v.choice("/world/kind", &wkind, WORLD_KINDS);
    v.hex("/world/color", &w.color);
    v.range("/world/strength", w.strength, 0.0, 100.0);
    for (n, c) in [("horizon", &w.horizon), ("zenith", &w.zenith)] {
        if let Some(c) = c {
            v.hex(&format!("/world/{n}"), c);
            if wkind == "color" {
                v.out.push(prob(
                    "E_BSCENE_VALUE",
                    &format!("/world/{n}"),
                    "a colour world has no gradient",
                    "use kind \"gradient\" or \"sky\"",
                ));
            }
        }
    }
    if let Some(sun) = &w.sun {
        if wkind != "sky" {
            v.out.push(prob("E_BSCENE_VALUE", "/world/sun", "only a sky world has a sun", "use kind \"sky\" (or the hdri rig)"));
        }
        v.range("/world/sun/elevation_deg", sun.elevation_deg, -90.0, 90.0);
        v.range("/world/sun/azimuth_deg", sun.azimuth_deg, -3600.0, 3600.0);
        v.range("/world/sun/energy", sun.energy, 0.0, 1000.0);
        v.hex("/world/sun/color", &sun.color);
    }
    if l.rig == "hdri" && wkind != "sky" {
        v.out.push(prob(
            "E_BSCENE_VALUE",
            "/lighting/rig",
            "the hdri rig lights the scene with the sky world",
            "leave world.kind out or set it to \"sky\"",
        ));
    }
    // camera
    let c = &s.camera;
    v.range("/camera/lens_mm", c.lens_mm, 4.0, 600.0);
    v.range("/camera/sensor_mm", c.sensor_mm, 1.0, 100.0);
    if !(c.clip[0] > 0.0 && c.clip[1] > c.clip[0] && c.clip[1].is_finite()) {
        v.out.push(prob(
            "E_BSCENE_VALUE",
            "/camera/clip",
            format!("{:?} is not [near, far] with 0 < near < far", c.clip),
            "e.g. [0.01, 1000]",
        ));
    }
    if let Some(p) = &c.position {
        v.point("/camera/position", p);
        if c.path.is_some() {
            v.out.push(prob(
                "E_BSCENE_VALUE",
                "/camera/position",
                "position and path are exclusive",
                "use position for a fixed camera or path for a moving one",
            ));
        }
    }
    if let Some(r) = &c.look_at {
        v.reference("/camera/look_at", r);
        if let Ref::Point(l) = r {
            let same = c.position.as_ref() == Some(l) || c.path.as_ref().is_some_and(|p| p.points.contains(l));
            if same {
                v.out.push(prob(
                    "E_BSCENE_VALUE",
                    "/camera/look_at",
                    "the camera position equals the point it looks at",
                    "move the camera or the target",
                ));
            }
        }
    }
    if let Some(d) = &c.dof {
        v.range("/camera/dof/f_stop", d.f_stop, 0.1, 64.0);
        if let Some(x) = d.distance {
            v.positive("/camera/dof/distance", x, 100000.0);
        }
        if let Some(r) = &d.focus {
            v.reference("/camera/dof/focus", r);
        }
        if d.focus.is_some() && d.distance.is_some() {
            v.out.push(prob("E_BSCENE_VALUE", "/camera/dof", "focus and distance are exclusive", "name what is sharp, or give a distance"));
        }
    }
    if let Some(p) = &c.path {
        validate_path(&mut v, p);
    }
    // animations
    if s.animations.len() > MAX_ANIMS {
        v.out.push(prob("E_BSCENE_LIMIT", "/animations", format!("{} animations", s.animations.len()), format!("at most {MAX_ANIMS}")));
    }
    let mut spun = BTreeSet::new();
    let mut exploded = BTreeSet::new();
    let mut keyed = BTreeSet::new();
    for (i, a) in s.animations.iter().enumerate() {
        validate_anim(&mut v, a, i);
        let seen = match a.kind.as_str() {
            "turntable" => &mut spun,
            "exploded" => &mut exploded,
            _ => &mut keyed,
        };
        if !seen.insert(a.model.as_str()) {
            v.out.push(prob(
                "E_BSCENE_VALUE",
                &format!("/animations/{i}"),
                format!("model {:?} already has a {} animation", a.model, a.kind),
                "one animation of each kind per model",
            ));
        }
    }
    // render
    let r = &s.render;
    v.choice("/render/engine", &r.engine, &["eevee", "cycles"]);
    v.choice("/render/device", &r.device, &["cpu", "gpu"]);
    v.choice("/render/view", &r.view, &["standard", "agx", "filmic"]);
    if let Some(n) = r.samples {
        v.range("/render/samples", n as f64, 1.0, 4096.0);
    }
    v.positive("/render/motion_blur/shutter", r.motion_blur.shutter, 1.0);
    if r.engine == "eevee" && r.device == "gpu" {
        v.out.push(prob(
            "E_BSCENE_RENDER",
            "/render/device",
            "device \"gpu\" is only supported with engine \"cycles\"",
            "use device cpu for eevee, or engine cycles",
        ));
    }
    v.out
}
