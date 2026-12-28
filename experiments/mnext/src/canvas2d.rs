//! Canvas 2D on Skia. The page's context (canvas2d.js) writes its calls into a buffer of numbers; `Canvas2D::run`
//! plays that buffer on a raster surface.
use skia_safe::{
    self as sk, gradient_shader, surfaces, BlendMode, Color4f, Data, Font, FontMgr, ImageInfo, Matrix, Paint, PaintStyle, PathBuilder,
    PathFillType, RRect, Rect, Shader, Surface, TileMode, Typeface,
};
use std::collections::HashMap;

#[derive(Clone)]
enum Style { Color(Color4f), Gradient(u32) }

struct Gradient { kind: [f32; 7], stops: Vec<(f32, Color4f)> }

#[derive(Clone)]
struct State {
    fill: Style, stroke: Style, line_width: f32, cap: sk::PaintCap, join: sk::PaintJoin, miter: f32, dash: Vec<f32>, dash_offset: f32,
    alpha: f32, blend: BlendMode, shadow_color: Color4f, shadow_blur: f32, shadow_offset: (f32, f32), font: Font, align: u8, baseline: u8, /* families of the font when none has a file */ nofont: Option<String>,
}

/// Canvas text asked for in a family no font file was given for: Chromium would take a font of the machine.
pub static MISSING_FONTS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
pub struct Fonts { faces: Vec<(String, i32, Typeface)> }
impl Fonts {
    pub fn new(files: &[Vec<u8>]) -> Self {
        let mgr = FontMgr::new();
        let faces = files.iter().filter_map(|f| mgr.new_from_data(Data::new_copy(f), None)).map(|t| (t.family_name().to_lowercase(), *t.font_style().weight(), t)).collect();
        Fonts { faces }
    }
    /// A CSS font shorthand as canvas takes it: `[style] [weight] <size>px <family>[, ...]`.
    /// The font, and the families asked for when none of them has a font file (the first file is used then).
    fn font(&self, css: &str) -> Option<(Font, Option<String>)> {
        let mut weight = 400;
        let mut size = None;
        let mut rest = "";
        let mut it = css.split_whitespace();
        while let Some(tok) = it.next() {
            let t = tok.split('/').next().unwrap();
            if let Some(px) = t.strip_suffix("px").and_then(|v| v.parse::<f32>().ok()) {
                size = Some(px);
                rest = css[css.find(tok).unwrap() + tok.len()..].trim();
                break;
            }
            match t { "bold" => weight = 700, "normal" | "italic" | "oblique" => {}, _ => { if let Ok(w) = t.parse::<i32>() { weight = w } } }
        }
        let size = size?;
        let face = rest.split(',').map(|f| f.trim().trim_matches(|c| c == '"' || c == '\'').to_lowercase()).find_map(|fam| {
            self.faces.iter().filter(|f| f.0 == fam).min_by_key(|f| (f.1 - weight).abs()).map(|f| f.2.clone())
        });
        let missing = face.is_none().then(|| rest.trim().to_string());
        let face = face.or_else(|| self.faces.first().map(|f| f.2.clone())).or_else(|| FontMgr::new().legacy_make_typeface(None, Default::default()))?;
        let mut font = Font::new(face, size);
        font.set_subpixel(true);
        font.set_edging(sk::font::Edging::AntiAlias);
        font.set_hinting(sk::FontHinting::None);
        font.set_linear_metrics(true);
        Some((font, missing))
    }
}

pub struct Canvas2D {
    surface: Surface, pub w: i32, pub h: i32, /* the size drawn at: w and h times `scale` */ pub sw: i32, pub sh: i32, scale: f32, path: PathBuilder, st: State, stack: Vec<State>, gradients: HashMap<u32, Gradient>,
    pub dirty: bool, pub unsup: Vec<String>,
}

fn color(s: &str) -> Color4f {
    match csscolorparser::parse(s) { Ok(c) => Color4f::new(c.r, c.g, c.b, c.a), Err(_) => Color4f::new(0.0, 0.0, 0.0, 1.0) }
}

fn blend(s: &str) -> Option<BlendMode> {
    Some(match s {
        "source-over" => BlendMode::SrcOver, "lighter" => BlendMode::Plus, "multiply" => BlendMode::Multiply, "screen" => BlendMode::Screen, "overlay" => BlendMode::Overlay,
        "darken" => BlendMode::Darken, "lighten" => BlendMode::Lighten, "color-dodge" => BlendMode::ColorDodge, "color-burn" => BlendMode::ColorBurn,
        "hard-light" => BlendMode::HardLight, "soft-light" => BlendMode::SoftLight, "difference" => BlendMode::Difference, "exclusion" => BlendMode::Exclusion,
        "hue" => BlendMode::Hue, "saturation" => BlendMode::Saturation, "color" => BlendMode::Color, "luminosity" => BlendMode::Luminosity,
        "source-in" => BlendMode::SrcIn, "source-out" => BlendMode::SrcOut, "source-atop" => BlendMode::SrcATop, "destination-over" => BlendMode::DstOver,
        "destination-in" => BlendMode::DstIn, "destination-out" => BlendMode::DstOut, "destination-atop" => BlendMode::DstATop, "xor" => BlendMode::Xor, "copy" => BlendMode::Src,
        _ => return None,
    })
}

impl Canvas2D {
    /// `scale` draws the canvas smaller than the page asked for (draft); the page still sees `w` by `h`.
    /// With `gpu`, the canvas is a texture of that context.
    pub fn new(w: i32, h: i32, scale: f32, fonts: &Fonts, gpu: Option<&mut sk::gpu::DirectContext>) -> Self {
        let (w, h) = (w.max(1), h.max(1));
        let (sw, sh) = (((w as f32 * scale).ceil() as i32).max(1), ((h as f32 * scale).ceil() as i32).max(1));
        let info = ImageInfo::new_n32_premul((sw, sh), None);
        let mut surface = gpu.and_then(|g| sk::gpu::surfaces::render_target(g, sk::gpu::Budgeted::Yes, &info, None, sk::gpu::SurfaceOrigin::TopLeft, None, false, None))
            .unwrap_or_else(|| surfaces::raster_n32_premul((sw, sh)).unwrap());
        surface.canvas().clear(sk::Color::TRANSPARENT);
        if scale != 1.0 { surface.canvas().scale((scale, scale)); }
        let black = Color4f::new(0.0, 0.0, 0.0, 1.0);
        let st = State {
            fill: Style::Color(black), stroke: Style::Color(black), line_width: 1.0, cap: sk::PaintCap::Butt, join: sk::PaintJoin::Miter, miter: 10.0, dash: vec![], dash_offset: 0.0,
            alpha: 1.0, blend: BlendMode::SrcOver, shadow_color: Color4f::new(0.0, 0.0, 0.0, 0.0), shadow_blur: 0.0, shadow_offset: (0.0, 0.0),
            font: fonts.font("10px sans-serif").map(|f| f.0).unwrap_or_default(), align: 0, baseline: 0, nofont: Some("sans-serif".into()),
        };
        Canvas2D { surface, w, h, sw, sh, scale, path: PathBuilder::new(), st, stack: vec![], gradients: HashMap::new(), dirty: true, unsup: vec![] }
    }

    /// The canvas as unpremultiplied RGBA8, `sw` by `sh`.
    pub fn pixels(&mut self) -> Vec<u8> {
        let info = ImageInfo::new((self.sw, self.sh), sk::ColorType::RGBA8888, sk::AlphaType::Unpremul, None);
        let mut buf = vec![0u8; (self.sw * self.sh * 4) as usize];
        self.surface.read_pixels(&info, &mut buf, (self.sw * 4) as usize, (0, 0));
        buf
    }
    /// The canvas as unpremultiplied RGBA8 at the size the page asked for, as a texture upload wants it.
    pub fn page_pixels(&mut self) -> Vec<u8> {
        if self.scale == 1.0 { return self.pixels(); }
        let mut buf = vec![0u8; (self.w * self.h * 4) as usize];
        let (w, h) = (self.w, self.h);
        self.rect_pixels(0, 0, w, h, &mut buf, false);
        buf
    }
    /// Reads (`put` false) or writes a rectangle of unpremultiplied RGBA8, as getImageData and putImageData do.
    pub fn rect_pixels(&mut self, x: i32, y: i32, w: i32, h: i32, data: &mut [u8], put: bool) {
        let info = ImageInfo::new((w, h), sk::ColorType::RGBA8888, sk::AlphaType::Unpremul, None);
        let linear = sk::SamplingOptions::new(sk::FilterMode::Linear, sk::MipmapMode::None);
        let k = self.scale;
        if put {
            if k == 1.0 { self.surface.write_pixels_from_pixmap(&sk::Pixmap::new(&info, data, (w * 4) as usize).unwrap(), (x, y)); }
            else if let Some(img) = sk::images::raster_from_data(&info, sk::Data::new_copy(data), (w * 4) as usize) {
                // scaled first, then written straight into the pixels: putImageData ignores the transform and the clip
                let (tw, th) = (((w as f32 * k).round() as i32).max(1), ((h as f32 * k).round() as i32).max(1));
                let tinfo = ImageInfo::new((tw, th), sk::ColorType::RGBA8888, sk::AlphaType::Unpremul, None);
                if let Some(mut tmp) = surfaces::raster(&ImageInfo::new_n32_premul((tw, th), None), None, None) {
                    let mut p = Paint::default();
                    p.set_blend_mode(BlendMode::Src);
                    tmp.canvas().draw_image_rect_with_sampling_options(&img, None, Rect::from_xywh(0.0, 0.0, tw as f32, th as f32), linear, &p);
                    let mut small = vec![0u8; (tw * th * 4) as usize];
                    tmp.read_pixels(&tinfo, &mut small, (tw * 4) as usize, (0, 0));
                    self.surface.write_pixels_from_pixmap(&sk::Pixmap::new(&tinfo, &mut small, (tw * 4) as usize).unwrap(), ((x as f32 * k).round() as i32, (y as f32 * k).round() as i32));
                }
            }
            self.dirty = true;
        } else if k == 1.0 { self.surface.read_pixels(&info, data, (w * 4) as usize, (x, y)); }
        else if let Some(mut tmp) = surfaces::raster(&ImageInfo::new_n32_premul((w, h), None), None, None) {
            let img = self.surface.image_snapshot();
            let mut p = Paint::default();
            p.set_blend_mode(BlendMode::Src);
            tmp.canvas().draw_image_rect_with_sampling_options(&img, Some((&Rect::from_xywh(x as f32 * k, y as f32 * k, w as f32 * k, h as f32 * k), sk::canvas::SrcRectConstraint::Fast)), Rect::from_xywh(0.0, 0.0, w as f32, h as f32), linear, &p);
            tmp.read_pixels(&info, data, (w * 4) as usize, (0, 0));
        }
    }
    pub fn measure(&self, text: &str) -> String {
        let (w, _) = self.st.font.measure_str(text, None);
        let (_, m) = self.st.font.metrics();
        format!("{},{},{}", w, -m.ascent, m.descent)
    }
    pub fn image(&mut self) -> sk::Image { self.surface.image_snapshot() }

    fn shader(&self, s: &Style) -> Option<Shader> {
        let Style::Gradient(id) = s else { return None };
        let g = self.gradients.get(id)?;
        let mut stops = g.stops.clone();
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        if stops.is_empty() { return Some(sk::shaders::color(sk::Color::TRANSPARENT)); }
        let colors: Vec<Color4f> = stops.iter().map(|s| s.1).collect();
        let pos: Vec<f32> = stops.iter().map(|s| s.0).collect();
        let colors = gradient_shader::GradientShaderColors::ColorsInSpace(&colors, None);
        let k = &g.kind;
        match k[0] as u8 {
            0 => Shader::linear_gradient(((k[1], k[2]), (k[3], k[4])), colors, Some(&pos[..]), TileMode::Clamp, None, None),
            1 => Shader::two_point_conical_gradient((k[1], k[2]), k[3], (k[4], k[5]), k[6], colors, Some(&pos[..]), TileMode::Clamp, None, None),
            _ => Shader::sweep_gradient((k[2], k[3]), colors, Some(&pos[..]), TileMode::Clamp, None, None, Some(&Matrix::rotate_deg_pivot(k[1].to_degrees(), (k[2], k[3])))),
        }
    }
    fn paint(&self, stroke: bool) -> Paint {
        let s = &self.st;
        let mut p = Paint::default();
        p.set_anti_alias(true);
        p.set_blend_mode(s.blend);
        let style = if stroke { &s.stroke } else { &s.fill };
        match style {
            Style::Color(c) => { p.set_color4f(Color4f::new(c.r, c.g, c.b, c.a * s.alpha), None); }
            Style::Gradient(_) => { p.set_shader(self.shader(style)); p.set_alpha_f(s.alpha); }
        }
        if stroke {
            p.set_style(PaintStyle::Stroke);
            p.set_stroke_width(s.line_width);
            p.set_stroke_cap(s.cap);
            p.set_stroke_join(s.join);
            p.set_stroke_miter(s.miter);
            if !s.dash.is_empty() { p.set_path_effect(sk::PathEffect::dash(&s.dash, s.dash_offset)); }
        }
        p
    }
    /// Draws with the fill or stroke paint, and first its shadow if there is one. As in Chromium, the shadow is the
    /// same drawing with its colour replaced by the shadow colour (keeping the drawing's own alpha, so a gradient's
    /// fade stays) and its coverage blurred, moved by the offset. Blur and offset are in device pixels.
    fn draw(&mut self, stroke: bool, f: impl Fn(&sk::Canvas, &Paint)) {
        let p = self.paint(stroke);
        let s = &self.st;
        if s.shadow_color.a > 0.0 && (s.shadow_blur > 0.0 || s.shadow_offset != (0.0, 0.0)) {
            let mut sp = p.clone();
            if s.shadow_blur > 0.0 { sp.set_mask_filter(sk::MaskFilter::blur(sk::BlurStyle::Normal, s.shadow_blur / 2.0 * self.scale, false)); }
            sp.set_color_filter(sk::color_filters::blend_with_color_space(s.shadow_color, None, BlendMode::SrcIn));
            let (dx, dy) = (s.shadow_offset.0 * self.scale, s.shadow_offset.1 * self.scale);
            let c = self.surface.canvas();
            let m = c.local_to_device_as_3x3();
            c.save();
            c.set_matrix(&Matrix::concat(&Matrix::translate((dx, dy)), &m).into());
            f(c, &sp);
            c.restore();
        }
        f(self.surface.canvas(), &p);
        self.dirty = true;
    }
    /// The path is kept in the coordinates of the current transform: when the transform changes, the points move with it.
    fn retransform(&mut self, old: Matrix) {
        if self.path.is_empty() { return; }
        let new = self.surface.canvas().local_to_device_as_3x3();
        if let Some(inv) = new.invert() { self.path.transform(&Matrix::concat(&inv, &old)); }
    }
    fn arc(&mut self, x: f32, y: f32, rx: f32, ry: f32, rot: f32, start: f32, end: f32, ccw: bool) {
        let tau = std::f32::consts::TAU;
        let mut sweep = end - start;
        if !ccw { if sweep >= tau { sweep = tau } else { sweep = sweep.rem_euclid(tau) } } else if sweep <= -tau { sweep = -tau } else { sweep = -((-sweep).rem_euclid(tau)); if sweep == 0.0 && end != start { sweep = 0.0 } }
        let oval = Rect::from_ltrb(-rx, -ry, rx, ry);
        let mut arc = PathBuilder::new();
        let (s, w) = (start.to_degrees(), sweep.to_degrees());
        // two halves: one arc of a full turn has no start for Skia
        arc.arc_to(oval, s, w / 2.0, true);
        arc.arc_to(oval, s + w / 2.0, w / 2.0, false);
        let mut m = Matrix::translate((x, y));
        m.pre_rotate(rot.to_degrees(), None);
        let arc = arc.detach().with_transform(&m);
        self.path.add_path_with_transform(&arc, &Matrix::new_identity(), if self.path.is_empty() { sk::path::AddPathMode::Append } else { sk::path::AddPathMode::Extend });
    }

    /// Plays `n` numbers of commands. `strs` are the strings the commands point into.
    pub fn run(&mut self, buf: &[f64], strs: &[String], fonts: &Fonts, others: &mut HashMap<u32, Canvas2D>, media: &mut crate::media::Media) {
        let mut i = 0;
        let f = |k: usize| buf[k] as f32;
        while i < buf.len() {
            let op = buf[i] as u32;
            let a = i + 1;
            let old = self.surface.canvas().local_to_device_as_3x3();
            let n = match op {
                1 => { self.surface.canvas().save(); self.stack.push(self.st.clone()); 0 }
                2 => { if let Some(s) = self.stack.pop() { self.st = s; self.surface.canvas().restore(); self.retransform(old); } 0 }
                3 => { self.surface.canvas().translate((f(a), f(a + 1))); self.retransform(old); 2 }
                4 => { self.surface.canvas().rotate(f(a).to_degrees(), None); self.retransform(old); 1 }
                5 => { self.surface.canvas().scale((f(a), f(a + 1))); self.retransform(old); 2 }
                6 | 7 => {
                    let m = Matrix::new_all(f(a), f(a + 2), f(a + 4), f(a + 1), f(a + 3), f(a + 5), 0.0, 0.0, 1.0);
                    if op == 6 { self.surface.canvas().concat(&m); } else { self.surface.canvas().set_matrix(&Matrix::concat(&Matrix::scale((self.scale, self.scale)), &m).into()); }
                    self.retransform(old);
                    6
                }
                10 => { self.path = PathBuilder::new(); 0 }
                11 => { self.path.move_to((f(a), f(a + 1))); 2 }
                12 => { if self.path.is_empty() { self.path.move_to((f(a), f(a + 1))); } else { self.path.line_to((f(a), f(a + 1))); } 2 }
                13 => { if self.path.is_empty() { self.path.move_to((f(a), f(a + 1))); } self.path.cubic_to((f(a), f(a + 1)), (f(a + 2), f(a + 3)), (f(a + 4), f(a + 5))); 6 }
                14 => { if self.path.is_empty() { self.path.move_to((f(a), f(a + 1))); } self.path.quad_to((f(a), f(a + 1)), (f(a + 2), f(a + 3))); 4 }
                15 => { self.arc(f(a), f(a + 1), f(a + 2), f(a + 2), 0.0, f(a + 3), f(a + 4), buf[a + 5] != 0.0); 6 }
                16 => { self.path.add_rect(Rect::from_xywh(f(a), f(a + 1), f(a + 2), f(a + 3)), None, None); self.path.move_to((f(a), f(a + 1))); 4 }
                17 => { self.path.close(); 0 }
                18 => { self.arc(f(a), f(a + 1), f(a + 2), f(a + 3), f(a + 4), f(a + 5), f(a + 6), buf[a + 7] != 0.0); 8 }
                19 => { if self.path.is_empty() { self.path.move_to((f(a), f(a + 1))); } self.path.arc_to_tangent((f(a), f(a + 1)), (f(a + 2), f(a + 3)), f(a + 4)); 5 }
                20 => { self.path.add_rrect(RRect::new_rect_xy(Rect::from_xywh(f(a), f(a + 1), f(a + 2), f(a + 3)), f(a + 4), f(a + 4)), None, None); 5 }
                30 | 31 => {
                    let mut path = self.path.snapshot();
                    if op == 30 { path.set_fill_type(if buf[a] != 0.0 { PathFillType::EvenOdd } else { PathFillType::Winding }); }
                    self.draw(op == 31, |c, p| { c.draw_path(&path, p); });
                    if op == 30 { 1 } else { 0 }
                }
                32 => {
                    let mut path = self.path.snapshot();
                    path.set_fill_type(if buf[a] != 0.0 { PathFillType::EvenOdd } else { PathFillType::Winding });
                    self.surface.canvas().clip_path(&path, None, true);
                    1
                }
                33 | 34 => { let r = Rect::from_xywh(f(a), f(a + 1), f(a + 2), f(a + 3)); self.draw(op == 34, |c, p| { c.draw_rect(r, p); }); 4 }
                35 => {
                    let mut p = Paint::default();
                    p.set_blend_mode(BlendMode::Clear);
                    self.surface.canvas().draw_rect(Rect::from_xywh(f(a), f(a + 1), f(a + 2), f(a + 3)), &p);
                    self.dirty = true;
                    4
                }
                40 => { self.st.fill = Style::Color(color(&strs[buf[a] as usize])); 1 }
                41 => { self.st.fill = Style::Gradient(buf[a] as u32); 1 }
                42 => { self.st.stroke = Style::Color(color(&strs[buf[a] as usize])); 1 }
                43 => { self.st.stroke = Style::Gradient(buf[a] as u32); 1 }
                44 => { self.st.line_width = f(a); 1 }
                45 => { self.st.cap = [sk::PaintCap::Butt, sk::PaintCap::Round, sk::PaintCap::Square][buf[a] as usize % 3]; 1 }
                46 => { self.st.join = [sk::PaintJoin::Miter, sk::PaintJoin::Round, sk::PaintJoin::Bevel][buf[a] as usize % 3]; 1 }
                47 => { self.st.miter = f(a); 1 }
                48 => {
                    let k = buf[a] as usize;
                    let mut d: Vec<f32> = (0..k).map(|j| f(a + 1 + j)).collect();
                    if d.len() % 2 == 1 { d.extend(d.clone()); }
                    self.st.dash = d;
                    1 + k
                }
                49 => { self.st.dash_offset = f(a); 1 }
                50 => { self.st.alpha = f(a).clamp(0.0, 1.0); 1 }
                51 => { match blend(&strs[buf[a] as usize]) { Some(b) => self.st.blend = b, None => self.unsup.push(format!("globalCompositeOperation {}", strs[buf[a] as usize])) } 1 }
                52 => { self.st.shadow_color = color(&strs[buf[a] as usize]); 1 }
                53 => { self.st.shadow_blur = f(a); 1 }
                54 => { self.st.shadow_offset = (f(a), f(a + 1)); 2 }
                55 => { if let Some((font, missing)) = fonts.font(&strs[buf[a] as usize]) { self.st.font = font; self.st.nofont = missing; } 1 }
                56 => { self.st.align = buf[a] as u8; 1 }
                57 => { self.st.baseline = buf[a] as u8; 1 }
                60 => { self.gradients.insert(buf[a] as u32, Gradient { kind: [0.0, f(a + 1), f(a + 2), f(a + 3), f(a + 4), 0.0, 0.0], stops: vec![] }); 5 }
                61 => { self.gradients.insert(buf[a] as u32, Gradient { kind: [1.0, f(a + 1), f(a + 2), f(a + 3), f(a + 4), f(a + 5), f(a + 6)], stops: vec![] }); 7 }
                62 => { self.gradients.insert(buf[a] as u32, Gradient { kind: [2.0, f(a + 1), f(a + 2), f(a + 3), 0.0, 0.0, 0.0], stops: vec![] }); 4 }
                63 => { let c = color(&strs[buf[a + 2] as usize]); if let Some(g) = self.gradients.get_mut(&(buf[a] as u32)) { g.stops.push((f(a + 1), c)); } 3 }
                70 | 71 => {
                    let text = &strs[buf[a] as usize];
                    let font = self.st.font.clone();
                    let (width, _) = font.measure_str(text, None);
                    let (_, m) = font.metrics();
                    let x = f(a + 1) - match self.st.align { 1 => width / 2.0, 2 => width, _ => 0.0 };
                    let y = f(a + 2) + match self.st.baseline { 1 => -m.ascent, 2 => -(m.ascent + m.descent) / 2.0, 3 => -m.descent, _ => 0.0 };
                    if let Some(fam) = &self.st.nofont { let mut m = MISSING_FONTS.lock().unwrap(); let what = format!("font: no font file for the canvas font {fam}"); if !m.contains(&what) { m.push(what); } }
                    self.draw(op == 71, |c, p| { c.draw_str(text, (x, y), &font, p); });
                    4
                }
                80 => {
                    if let Some(src) = others.get_mut(&(buf[a] as u32)) {
                        let img = src.image();
                        let k = src.scale;
                        let (s, d) = (Rect::from_xywh(f(a + 1) * k, f(a + 2) * k, f(a + 3) * k, f(a + 4) * k), Rect::from_xywh(f(a + 5), f(a + 6), f(a + 7), f(a + 8)));
                        let mut p = Paint::default();
                        p.set_blend_mode(self.st.blend);
                        p.set_alpha_f(self.st.alpha);
                        self.surface.canvas().draw_image_rect_with_sampling_options(&img, Some((&s, sk::canvas::SrcRectConstraint::Strict)), d, sk::SamplingOptions::new(sk::FilterMode::Linear, sk::MipmapMode::None), &p);
                        self.dirty = true;
                    }
                    9
                }
                81 => {
                    if let Some(img) = media.source(buf[a] as u32).and_then(|p| p.image()) {
                        let (s, d) = (Rect::from_xywh(f(a + 1), f(a + 2), f(a + 3), f(a + 4)), Rect::from_xywh(f(a + 5), f(a + 6), f(a + 7), f(a + 8)));
                        let mut p = Paint::default();
                        p.set_blend_mode(self.st.blend);
                        p.set_alpha_f(self.st.alpha);
                        self.surface.canvas().draw_image_rect_with_sampling_options(&img, Some((&s, sk::canvas::SrcRectConstraint::Strict)), d, sk::SamplingOptions::new(sk::FilterMode::Linear, sk::MipmapMode::Linear), &p);
                        self.dirty = true;
                    }
                    9
                }
                _ => panic!("canvas2d: unknown op {op}"),
            };
            i = a + n;
        }
    }
}
