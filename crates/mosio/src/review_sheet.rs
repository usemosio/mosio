//! `mosio review-sheet`: one labelled image of the places a film is most likely to break, the seams. For every
//! boundary between two scenes (a cut or a transition) it shows the last clean frame before it and the first clean
//! frame after it, plus the first and the last frame of the film, each labelled with its role, scene, scene-local
//! frame, film frame and film time. A JSON manifest describes every tile.
//!
//! The frames come from the same stills pipeline as `mosio stills` (one sequential page per scene); this module only
//! plans the frames and composes the sheet. Composition is in process and integer-sized: an area-average resample,
//! a built-in 5x7 bitmap font and a PNG encoder with fixed settings, so the same frames give the same bytes.

use crate::export::Opts;
use crate::project::{Project, Scene};
use crate::review;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

/// Most tiles of one sheet (a frame named by several roles is one tile). About 60 seams.
pub const MAX_TILES: usize = 128;
pub const DEFAULT_OUT: &str = "out/review-sheet";
/// Width a phone shows a full-width film at (CSS px of a typical phone held upright).
pub const PHONE_WIDTH: u32 = 390;
pub const MANIFEST_FORMAT: &str = "mosio.review-sheet/1";

/// How the sheet is laid out and what it shows.
#[derive(Debug, Clone, Copy)]
pub struct Args {
    /// width of one tile of the main sheet, px
    pub tile_width: u32,
    /// tiles per row
    pub columns: u32,
    /// draw each visible element's box and `data-mosio-id`
    pub ids: bool,
    /// also write a phone-size sheet with tiles this wide
    pub phone: Option<u32>,
}

impl Args {
    pub fn check(&self) -> Result<()> {
        anyhow::ensure!((96..=1920).contains(&self.tile_width), "E_ARGS: --tile-width must be 96..1920 (got {})", self.tile_width);
        anyhow::ensure!((1..=12).contains(&self.columns), "E_ARGS: --columns must be 1..12 (got {})", self.columns);
        if let Some(w) = self.phone {
            anyhow::ensure!((160..=1280).contains(&w), "E_ARGS: --phone-width must be 160..1280 (got {w})");
        }
        Ok(())
    }
}

/// A boundary between scene `from` and scene `from + 1`.
#[derive(Debug, Clone, PartialEq)]
pub struct Seam {
    /// 1-based, in film order
    pub index: usize,
    pub from: usize,
    pub to: usize,
    /// `cut`, or the transition kind
    pub kind: String,
    /// frames the two scenes overlap (0 for a cut)
    pub overlap: u32,
    /// last clean frame of `from` (scene-local): its last frame on a cut, the first frame of the overlap otherwise
    pub before: u32,
    /// first clean frame of `to` (scene-local): frame 0 on a cut, the first frame after the overlap otherwise
    pub after: u32,
}

/// The seams of a project and, per scene index, the frames to capture with their roles (`first`, `last`,
/// `seam-N-before`, `seam-N-after`), each frame once, in increasing order.
pub type Plan = (Vec<Seam>, BTreeMap<usize, BTreeMap<u32, Vec<String>>>);

pub fn plan(p: &Project) -> Plan {
    let mut seams = Vec::new();
    let mut frames: BTreeMap<usize, BTreeMap<u32, Vec<String>>> = BTreeMap::new();
    let mut add = |scene: usize, f: u32, role: String| frames.entry(scene).or_default().entry(f).or_default().push(role);
    let last = |s: &Scene| s.frames.saturating_sub(1);
    if !p.scenes.is_empty() {
        add(0, 0, "first".into());
    }
    for i in 1..p.scenes.len() {
        let (a, b) = (&p.scenes[i - 1], &p.scenes[i]);
        // the same pairing as the timeline (notes::scene_starts): a transition joins two adjacent scenes
        let t = p.transitions.iter().find(|t| t.from == a.id && t.to == b.id);
        let seam = Seam {
            index: i,
            from: i - 1,
            to: i,
            kind: t.map_or_else(|| "cut".to_string(), |t| t.kind.clone()),
            overlap: t.map_or(0, |t| t.frames),
            before: t.map_or(last(a), |t| a.frames.saturating_sub(t.frames).min(last(a))),
            after: t.map_or(0, |t| t.frames.min(last(b))),
        };
        add(i - 1, seam.before, format!("seam-{i}-before"));
        add(i, seam.after, format!("seam-{i}-after"));
        seams.push(seam);
    }
    if let Some(s) = p.scenes.last() {
        add(p.scenes.len() - 1, last(s), "last".into());
    }
    (seams, frames)
}

/// `seam-2-before` -> `seam 2 before`; the label a person reads.
fn role_text(role: &str) -> String {
    role.replace('-', " ")
}

fn fps_text(p: &Project) -> String {
    if p.fps.den == 1 { p.fps.num.to_string() } else { format!("{}/{}", p.fps.num, p.fps.den) }
}

/// Seconds of film frame `f`, rounded to the millisecond.
fn seconds(p: &Project, f: u64) -> f64 {
    ((f as f64) * f64::from(p.fps.den.max(1)) / f64::from(p.fps.num.max(1)) * 1000.0).round() / 1000.0
}

/// `mosio review-sheet`: capture the planned frames through the stills pipeline, then compose the sheet(s) and the
/// manifest into the output directory.
pub fn run(lock: &Path, project: &Path, out: Option<&Path>, o: &Opts, a: &Args) -> Result<Value> {
    a.check()?;
    let p = Project::load_checked(project)?;
    let (seams, frames) = plan(&p);
    let pick = |p: &Project, s: &Scene| -> Vec<(u32, Vec<String>)> {
        let i = p.scenes.iter().position(|x| x.id == s.id);
        i.and_then(|i| frames.get(&i)).map(|m| m.iter().map(|(f, r)| (*f, r.clone())).collect()).unwrap_or_default()
    };
    let v = crate::inspect::capture_stills(lock, project, None, out, o, DEFAULT_OUT, Some(MAX_TILES), false, pick)?;
    let od = review::OutDir::open(project, out, DEFAULT_OUT)?;
    let starts = crate::notes::scene_starts(&p);
    let mut tiles = Vec::new();
    for st in v["stills"].as_array().into_iter().flatten() {
        let scene = st["scene"].as_str().context("E_INTERNAL: a still without a scene")?;
        let i = p.scenes.iter().position(|s| s.id == scene).context("E_INTERNAL: a still of an unknown scene")?;
        let frame = st["frame"].as_u64().and_then(|f| u32::try_from(f).ok()).context("E_INTERNAL: a still without a frame")?;
        let name = format!("{scene}-{frame:05}.png");
        let bytes = od.read(&name)?.with_context(|| format!("E_INTERNAL: the still {name} was not written"))?;
        let (rgba, w, h) = crate::render::decode_image(&bytes).with_context(|| format!("decoding the still {name}"))?;
        let boxes: Vec<BoxLabel> = st["boxes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|b| b["visible"].as_bool() == Some(true))
            .filter_map(|b| {
                let r = &b["rect"];
                let rect = [r["x"].as_f64()?, r["y"].as_f64()?, r["width"].as_f64()?, r["height"].as_f64()?];
                (rect[2] > 0.0 && rect[3] > 0.0).then(|| BoxLabel { id: b["id"].as_str().unwrap_or("").to_string(), rect })
            })
            .collect();
        let film = starts[i] + u64::from(frame);
        tiles.push(Tile {
            scene: scene.to_string(),
            frame,
            film_frame: film,
            time_s: seconds(&p, film),
            scene_time_s: seconds(&p, u64::from(frame)),
            roles: st["anchors"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect(),
            image: name,
            source: Source { rgba, w, h },
            boxes,
        });
    }
    anyhow::ensure!(!tiles.is_empty(), "E_REVIEW_SHEET: the project has no frame to show");
    let total = starts.last().copied().unwrap_or(0) + u64::from(p.scenes.last().map_or(0, |s| s.frames));
    let head = Header { name: p.name.clone(), width: p.width, height: p.height, fps: fps_text(&p), frames: total, seams: seams.len() };

    let main = compose(&head, &tiles, a.tile_width, a.columns, a.ids, (p.width, p.height));
    let main_png = encode_png(&main.canvas)?;
    let sheet_path = od.write("review-sheet.png", &main_png)?;
    let phone = match a.phone {
        Some(pw) => {
            let ph = compose(&head, &tiles, pw, a.columns, a.ids, (p.width, p.height));
            let bytes = encode_png(&ph.canvas)?;
            let path = od.write("review-sheet-phone.png", &bytes)?;
            Some((pw, ph, bytes, path))
        }
        None => None,
    };

    let tile_of = |scene: usize, f: u32| tiles.iter().position(|t| t.scene == p.scenes[scene].id && t.frame == f);
    let manifest = json!({
        "format": MANIFEST_FORMAT,
        "project": { "name": p.name, "width": p.width, "height": p.height, "fps": head.fps, "frames": total },
        "ids": a.ids,
        "sheet": sheet_json("review-sheet.png", &main, &main_png),
        "phone_sheet": phone.as_ref().map(|(pw, ph, b, _)| { let mut s = sheet_json("review-sheet-phone.png", ph, b); s["phone_width"] = json!(pw); s }),
        "seams": seams.iter().map(|s| json!({
            "index": s.index, "from": p.scenes[s.from].id, "to": p.scenes[s.to].id, "kind": s.kind, "overlap_frames": s.overlap,
            "film_frame": starts[s.to], "time_s": seconds(&p, starts[s.to]),
            "before": { "scene": p.scenes[s.from].id, "frame": s.before, "tile": tile_of(s.from, s.before) },
            "after": { "scene": p.scenes[s.to].id, "frame": s.after, "tile": tile_of(s.to, s.after) },
        })).collect::<Vec<_>>(),
        "tiles": tiles.iter().enumerate().map(|(n, t)| {
            let mut j = json!({
                "index": n, "scene": t.scene, "frame": t.frame, "scene_time_s": t.scene_time_s, "film_frame": t.film_frame,
                "time_s": t.time_s, "roles": t.roles, "image": t.image, "rect": rect_json(main.rects[n]),
                "elements": t.boxes.iter().map(|b| json!({ "id": b.id, "rect": { "x": b.rect[0], "y": b.rect[1], "width": b.rect[2], "height": b.rect[3] } })).collect::<Vec<_>>(),
            });
            if let Some((_, ph, _, _)) = &phone {
                j["phone_rect"] = rect_json(ph.rects[n]);
            }
            j
        }).collect::<Vec<_>>(),
    });
    let mut text = serde_json::to_string_pretty(&manifest)?;
    text.push('\n');
    let manifest_path = od.write("review-sheet.json", text.as_bytes())?;
    let mut res = json!({
        "ok": true, "sheet": sheet_path, "phone_sheet": phone.as_ref().map(|x| &x.3), "manifest": manifest_path,
        "tiles": tiles.len(), "seams": seams.len(), "blake3": blake3::hash(&main_png).to_hex().to_string(),
    });
    if let Some(w) = v.get("warnings") {
        res["warnings"] = w.clone();
    }
    Ok(res)
}

fn rect_json(r: [u32; 4]) -> Value {
    json!({ "x": r[0], "y": r[1], "width": r[2], "height": r[3] })
}

fn sheet_json(file: &str, s: &Composed, png: &[u8]) -> Value {
    json!({ "file": file, "width": s.canvas.w, "height": s.canvas.h, "tile_width": s.tile.0, "tile_height": s.tile.1,
            "columns": s.columns, "blake3": blake3::hash(png).to_hex().to_string() })
}

// ---- composition --------------------------------------------------------------------------------------------

/// A decoded still (RGBA, straight alpha).
pub struct Source {
    pub rgba: Vec<u8>,
    pub w: u32,
    pub h: u32,
}

/// One visible element: its id and box in canvas CSS px.
#[derive(Debug, Clone)]
pub struct BoxLabel {
    pub id: String,
    pub rect: [f64; 4],
}

pub struct Tile {
    pub scene: String,
    pub frame: u32,
    pub film_frame: u64,
    pub time_s: f64,
    pub scene_time_s: f64,
    pub roles: Vec<String>,
    pub image: String,
    pub source: Source,
    pub boxes: Vec<BoxLabel>,
}

pub struct Header {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub fps: String,
    pub frames: u64,
    pub seams: usize,
}

pub struct Composed {
    pub canvas: Canvas,
    /// where each tile's frame sits, `[x, y, w, h]` in sheet px
    pub rects: Vec<[u32; 4]>,
    pub tile: (u32, u32),
    pub columns: u32,
}

const PAD: u32 = 12;
/// label text: the 6x8 font cell drawn at 2x
const LABEL_SCALE: u32 = 2;
const LINE_H: u32 = 8 * LABEL_SCALE;
/// gap, line 1, gap, line 2
const BAND_H: u32 = 6 + LINE_H + 4 + LINE_H;
const BG: [u8; 3] = [0x16, 0x16, 0x18];
const TEXT: [u8; 3] = [0xee, 0xee, 0xee];
const DIM: [u8; 3] = [0xa8, 0xa8, 0xb0];
const FRAME_BG: [u8; 3] = [0, 0, 0];
const ROLE_EDGE: [u8; 3] = [0x9c, 0xcc, 0x65];
const ROLE_BEFORE: [u8; 3] = [0xff, 0xb0, 0x20];
const ROLE_AFTER: [u8; 3] = [0x4f, 0xc3, 0xf7];
/// element outlines, by element order in the tile
const BOX_COLORS: [[u8; 3]; 6] =
    [[0xff, 0x3d, 0x8b], [0x00, 0xe6, 0x76], [0xff, 0xd6, 0x00], [0x29, 0xb6, 0xf6], [0xff, 0x91, 0x00], [0xd5, 0x00, 0xf9]];
/// most element labels drawn on one tile (the manifest lists them all)
const MAX_BOXES_DRAWN: usize = 200;

fn role_color(roles: &[String]) -> [u8; 3] {
    match roles.first().map(String::as_str) {
        Some(r) if r.ends_with("-before") => ROLE_BEFORE,
        Some(r) if r.ends_with("-after") => ROLE_AFTER,
        _ => ROLE_EDGE,
    }
}

/// Lay the tiles out in film order, `columns` per row, each `tile_width` wide with the film's aspect ratio.
pub fn compose(head: &Header, tiles: &[Tile], tile_width: u32, columns: u32, ids: bool, canvas: (u32, u32)) -> Composed {
    let tw = tile_width;
    let th = ((u64::from(tw) * u64::from(canvas.1.max(1)) + u64::from(canvas.0.max(1)) / 2) / u64::from(canvas.0.max(1))).max(1) as u32;
    let n = tiles.len() as u32;
    let cols = columns.min(n).max(1);
    let rows = n.div_ceil(cols).max(1);
    let top = PAD + LINE_H + PAD;
    let w = PAD + cols * (tw + PAD);
    let h = top + rows * (th + BAND_H + PAD);
    let mut c = Canvas::new(w, h, BG);
    let header = format!(
        "{}  {}x{}  {} fps  {} frames  {} seam{}",
        head.name,
        head.width,
        head.height,
        head.fps,
        head.frames,
        head.seams,
        if head.seams == 1 { "" } else { "s" }
    );
    c.text(PAD, PAD, &fit(&header, w - 2 * PAD, LABEL_SCALE), LABEL_SCALE, TEXT);
    let mut rects = Vec::with_capacity(tiles.len());
    let thick = if tw >= 480 { 2 } else { 1 };
    for (k, t) in tiles.iter().enumerate() {
        let (col, row) = (k as u32 % cols, k as u32 / cols);
        let (x, y) = (PAD + col * (tw + PAD), top + row * (th + BAND_H + PAD));
        let img = resample(&t.source, tw, th, FRAME_BG);
        c.blit(x, y, tw, th, &img);
        if ids {
            let sx = f64::from(tw) / f64::from(canvas.0.max(1));
            let sy = f64::from(th) / f64::from(canvas.1.max(1));
            for (bi, b) in t.boxes.iter().take(MAX_BOXES_DRAWN).enumerate() {
                let color = BOX_COLORS[bi % BOX_COLORS.len()];
                let bx0 = (b.rect[0] * sx).floor().clamp(0.0, f64::from(tw - 1)) as u32;
                let by0 = (b.rect[1] * sy).floor().clamp(0.0, f64::from(th - 1)) as u32;
                let bx1 = ((b.rect[0] + b.rect[2]) * sx).ceil().clamp(f64::from(bx0 + 1), f64::from(tw)) as u32;
                let by1 = ((b.rect[1] + b.rect[3]) * sy).ceil().clamp(f64::from(by0 + 1), f64::from(th)) as u32;
                c.outline(x + bx0, y + by0, bx1 - bx0, by1 - by0, thick, color);
                // the id on a filled tag at the box's top-left corner, kept inside the tile
                let label = fit(&b.id, tw.saturating_sub(4), 1);
                let lw = text_width(&label, 1) + 2;
                let lx = (x + bx0).min(x + tw - lw.min(tw));
                let tag_h = 9u32.min(th);
                let ly = (y + by0).min(y + th - tag_h);
                c.fill(lx, ly, lw.min(tw), tag_h, color);
                c.text(lx + 1, ly + 1, &label, 1, [0, 0, 0]);
            }
        }
        let roles = t.roles.iter().map(|r| role_text(r)).collect::<Vec<_>>().join(", ");
        let line1 = format!("{}  {}", k + 1, roles);
        let line2 = format!("{}  f{}  #{}  {:.3}s", t.scene, t.frame, t.film_frame, t.time_s);
        c.text(x, y + th + 6, &fit(&line1, tw, LABEL_SCALE), LABEL_SCALE, role_color(&t.roles));
        c.text(x, y + th + 6 + LINE_H + 4, &fit(&line2, tw, LABEL_SCALE), LABEL_SCALE, DIM);
        rects.push([x, y, tw, th]);
    }
    Composed { canvas: c, rects, tile: (tw, th), columns: cols }
}

/// `s` cut to what fits in `width` px at `scale` (a cut line ends in `~`); characters outside the font become `?`.
pub fn fit(s: &str, width: u32, scale: u32) -> String {
    let max = (width / (6 * scale)) as usize;
    let n = s.chars().count();
    if n <= max {
        return s.to_string();
    }
    let mut t: String = s.chars().take(max.saturating_sub(1)).collect();
    if max > 0 {
        t.push('~');
    }
    t
}

fn text_width(s: &str, scale: u32) -> u32 {
    s.chars().count() as u32 * 6 * scale
}

/// An RGB image the sheet is drawn on.
pub struct Canvas {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

impl Canvas {
    pub fn new(w: u32, h: u32, bg: [u8; 3]) -> Canvas {
        let mut px = Vec::with_capacity((w as usize) * (h as usize) * 3);
        for _ in 0..(w as usize) * (h as usize) {
            px.extend_from_slice(&bg);
        }
        Canvas { w, h, px }
    }

    /// Fill a rectangle, clipped to the canvas.
    pub fn fill(&mut self, x: u32, y: u32, w: u32, h: u32, c: [u8; 3]) {
        let (x1, y1) = ((x.saturating_add(w)).min(self.w), (y.saturating_add(h)).min(self.h));
        for yy in y.min(self.h)..y1 {
            for xx in x.min(self.w)..x1 {
                let i = ((yy as usize) * (self.w as usize) + xx as usize) * 3;
                self.px[i..i + 3].copy_from_slice(&c);
            }
        }
    }

    pub fn outline(&mut self, x: u32, y: u32, w: u32, h: u32, t: u32, c: [u8; 3]) {
        let t = t.min(w).min(h).max(1);
        self.fill(x, y, w, t, c);
        self.fill(x, (y + h).saturating_sub(t), w, t, c);
        self.fill(x, y, t, h, c);
        self.fill((x + w).saturating_sub(t), y, t, h, c);
    }

    /// Copy a `w`x`h` RGB image to `(x, y)`, clipped to the canvas.
    pub fn blit(&mut self, x: u32, y: u32, w: u32, h: u32, rgb: &[u8]) {
        for row in 0..h {
            let yy = y + row;
            if yy >= self.h || x >= self.w {
                continue;
            }
            let n = w.min(self.w - x) as usize;
            let dst = ((yy as usize) * (self.w as usize) + x as usize) * 3;
            let src = (row as usize) * (w as usize) * 3;
            self.px[dst..dst + n * 3].copy_from_slice(&rgb[src..src + n * 3]);
        }
    }

    /// Draw `s` with the built-in font; each glyph is a 6x8 cell drawn `scale` times larger.
    pub fn text(&mut self, x: u32, y: u32, s: &str, scale: u32, c: [u8; 3]) {
        for (k, ch) in s.chars().enumerate() {
            let g = glyph(ch);
            let gx = x + k as u32 * 6 * scale;
            for (col, &bits) in g.iter().enumerate() {
                for row in 0..8u32 {
                    if (bits >> row) & 1 == 1 {
                        self.fill(gx + col as u32 * scale, y + row * scale, scale, scale, c);
                    }
                }
            }
        }
    }
}

/// Area-average resample of a straight-alpha RGBA image to `dw`x`dh` RGB, composited over `bg`. Every output pixel
/// is the coverage-weighted mean of the source pixels under it, so downscaling keeps thin strokes as grey instead of
/// dropping them (what a phone screen does too). The arithmetic order is fixed, so the bytes are reproducible.
pub fn resample(src: &Source, dw: u32, dh: u32, bg: [u8; 3]) -> Vec<u8> {
    let (sw, sh) = (src.w.max(1) as usize, src.h.max(1) as usize);
    let (dw, dh) = (dw.max(1) as usize, dh.max(1) as usize);
    let xs = weights(sw, dw);
    let ys = weights(sh, dh);
    let px = |x: usize, y: usize| -> [f64; 3] {
        let i = (y * sw + x) * 4;
        match src.rgba.get(i..i + 4) {
            Some(p) => {
                let a = f64::from(p[3]) / 255.0;
                [0, 1, 2].map(|c| f64::from(p[c]) * a + f64::from(bg[c]) * (1.0 - a))
            }
            None => bg.map(f64::from),
        }
    };
    // horizontal pass: sh rows of dw pixels
    let mut hrow = vec![[0f64; 3]; sh * dw];
    for y in 0..sh {
        for (dx, ws) in xs.iter().enumerate() {
            let mut acc = [0f64; 3];
            for &(sx, w) in ws {
                for (a, v) in acc.iter_mut().zip(px(sx, y)) {
                    *a += v * w;
                }
            }
            hrow[y * dw + dx] = acc;
        }
    }
    let mut out = Vec::with_capacity(dw * dh * 3);
    for ws in &ys {
        for dx in 0..dw {
            let mut acc = [0f64; 3];
            for &(sy, w) in ws {
                for (a, v) in acc.iter_mut().zip(hrow[sy * dw + dx]) {
                    *a += v * w;
                }
            }
            out.extend(acc.map(|v| v.round().clamp(0.0, 255.0) as u8));
        }
    }
    out
}

/// For each of `dst` output cells, the source indices it covers and their normalised weights.
fn weights(src: usize, dst: usize) -> Vec<Vec<(usize, f64)>> {
    let scale = src as f64 / dst as f64;
    (0..dst)
        .map(|d| {
            let (a, b) = (d as f64 * scale, (d + 1) as f64 * scale);
            let mut v = Vec::new();
            let mut i = a.floor() as usize;
            while (i as f64) < b && i < src {
                let w = (b.min((i + 1) as f64) - a.max(i as f64)).max(0.0);
                if w > 0.0 {
                    v.push((i, w));
                }
                i += 1;
            }
            if v.is_empty() {
                v.push((a.floor().min((src - 1) as f64) as usize, 1.0));
            }
            let total: f64 = v.iter().map(|x| x.1).sum();
            v.iter_mut().for_each(|x| x.1 /= total);
            v
        })
        .collect()
}

/// PNG with fixed settings (8-bit RGB, default compression and filter), so equal pixels give equal bytes.
pub fn encode_png(c: &Canvas) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, c.w, c.h);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Default);
    enc.set_filter(png::FilterType::Sub);
    enc.write_header()?.write_image_data(&c.px)?;
    Ok(out)
}

/// A 5x7 glyph (plus descender row) as five columns, bit 0 at the top. Characters without a glyph draw as `?`.
fn glyph(c: char) -> [u8; 5] {
    match c {
        ' ' => [0x00, 0x00, 0x00, 0x00, 0x00],
        '!' => [0x00, 0x00, 0x5F, 0x00, 0x00],
        '"' => [0x00, 0x07, 0x00, 0x07, 0x00],
        '#' => [0x14, 0x7F, 0x14, 0x7F, 0x14],
        '%' => [0x23, 0x13, 0x08, 0x64, 0x62],
        '&' => [0x36, 0x49, 0x55, 0x22, 0x50],
        '\'' => [0x00, 0x05, 0x03, 0x00, 0x00],
        '(' => [0x00, 0x1C, 0x22, 0x41, 0x00],
        ')' => [0x00, 0x41, 0x22, 0x1C, 0x00],
        '*' => [0x14, 0x08, 0x3E, 0x08, 0x14],
        '+' => [0x08, 0x08, 0x3E, 0x08, 0x08],
        ',' => [0x00, 0x50, 0x30, 0x00, 0x00],
        '-' => [0x08, 0x08, 0x08, 0x08, 0x08],
        '.' => [0x00, 0x60, 0x60, 0x00, 0x00],
        '/' => [0x20, 0x10, 0x08, 0x04, 0x02],
        '0' => [0x3E, 0x51, 0x49, 0x45, 0x3E],
        '1' => [0x00, 0x42, 0x7F, 0x40, 0x00],
        '2' => [0x42, 0x61, 0x51, 0x49, 0x46],
        '3' => [0x21, 0x41, 0x45, 0x4B, 0x31],
        '4' => [0x18, 0x14, 0x12, 0x7F, 0x10],
        '5' => [0x27, 0x45, 0x45, 0x45, 0x39],
        '6' => [0x3C, 0x4A, 0x49, 0x49, 0x30],
        '7' => [0x01, 0x71, 0x09, 0x05, 0x03],
        '8' => [0x36, 0x49, 0x49, 0x49, 0x36],
        '9' => [0x06, 0x49, 0x49, 0x29, 0x1E],
        ':' => [0x00, 0x36, 0x36, 0x00, 0x00],
        ';' => [0x00, 0x56, 0x36, 0x00, 0x00],
        '<' => [0x08, 0x14, 0x22, 0x41, 0x00],
        '=' => [0x14, 0x14, 0x14, 0x14, 0x14],
        '>' => [0x00, 0x41, 0x22, 0x14, 0x08],
        '?' => [0x02, 0x01, 0x51, 0x09, 0x06],
        '@' => [0x32, 0x49, 0x79, 0x41, 0x3E],
        'A' => [0x7E, 0x11, 0x11, 0x11, 0x7E],
        'B' => [0x7F, 0x49, 0x49, 0x49, 0x36],
        'C' => [0x3E, 0x41, 0x41, 0x41, 0x22],
        'D' => [0x7F, 0x41, 0x41, 0x22, 0x1C],
        'E' => [0x7F, 0x49, 0x49, 0x49, 0x41],
        'F' => [0x7F, 0x09, 0x09, 0x09, 0x01],
        'G' => [0x3E, 0x41, 0x49, 0x49, 0x7A],
        'H' => [0x7F, 0x08, 0x08, 0x08, 0x7F],
        'I' => [0x00, 0x41, 0x7F, 0x41, 0x00],
        'J' => [0x20, 0x40, 0x41, 0x3F, 0x01],
        'K' => [0x7F, 0x08, 0x14, 0x22, 0x41],
        'L' => [0x7F, 0x40, 0x40, 0x40, 0x40],
        'M' => [0x7F, 0x02, 0x0C, 0x02, 0x7F],
        'N' => [0x7F, 0x04, 0x08, 0x10, 0x7F],
        'O' => [0x3E, 0x41, 0x41, 0x41, 0x3E],
        'P' => [0x7F, 0x09, 0x09, 0x09, 0x06],
        'Q' => [0x3E, 0x41, 0x51, 0x21, 0x5E],
        'R' => [0x7F, 0x09, 0x19, 0x29, 0x46],
        'S' => [0x46, 0x49, 0x49, 0x49, 0x31],
        'T' => [0x01, 0x01, 0x7F, 0x01, 0x01],
        'U' => [0x3F, 0x40, 0x40, 0x40, 0x3F],
        'V' => [0x1F, 0x20, 0x40, 0x20, 0x1F],
        'W' => [0x3F, 0x40, 0x38, 0x40, 0x3F],
        'X' => [0x63, 0x14, 0x08, 0x14, 0x63],
        'Y' => [0x07, 0x08, 0x70, 0x08, 0x07],
        'Z' => [0x61, 0x51, 0x49, 0x45, 0x43],
        '[' => [0x00, 0x7F, 0x41, 0x41, 0x00],
        '\\' => [0x02, 0x04, 0x08, 0x10, 0x20],
        ']' => [0x00, 0x41, 0x41, 0x7F, 0x00],
        '_' => [0x40, 0x40, 0x40, 0x40, 0x40],
        'a' => [0x20, 0x54, 0x54, 0x54, 0x78],
        'b' => [0x7F, 0x48, 0x44, 0x44, 0x38],
        'c' => [0x38, 0x44, 0x44, 0x44, 0x20],
        'd' => [0x38, 0x44, 0x44, 0x48, 0x7F],
        'e' => [0x38, 0x54, 0x54, 0x54, 0x18],
        'f' => [0x08, 0x7E, 0x09, 0x01, 0x02],
        'g' => [0x18, 0xA4, 0xA4, 0xA4, 0x7C],
        'h' => [0x7F, 0x08, 0x04, 0x04, 0x78],
        'i' => [0x00, 0x44, 0x7D, 0x40, 0x00],
        'j' => [0x40, 0x80, 0x84, 0x7D, 0x00],
        'k' => [0x7F, 0x10, 0x28, 0x44, 0x00],
        'l' => [0x00, 0x41, 0x7F, 0x40, 0x00],
        'm' => [0x7C, 0x04, 0x18, 0x04, 0x78],
        'n' => [0x7C, 0x08, 0x04, 0x04, 0x78],
        'o' => [0x38, 0x44, 0x44, 0x44, 0x38],
        'p' => [0xFC, 0x24, 0x24, 0x24, 0x18],
        'q' => [0x18, 0x24, 0x24, 0x28, 0xFC],
        'r' => [0x7C, 0x08, 0x04, 0x04, 0x08],
        's' => [0x48, 0x54, 0x54, 0x54, 0x20],
        't' => [0x04, 0x3F, 0x44, 0x40, 0x20],
        'u' => [0x3C, 0x40, 0x40, 0x20, 0x7C],
        'v' => [0x1C, 0x20, 0x40, 0x20, 0x1C],
        'w' => [0x3C, 0x40, 0x30, 0x40, 0x3C],
        'x' => [0x44, 0x28, 0x10, 0x28, 0x44],
        'y' => [0x1C, 0xA0, 0xA0, 0xA0, 0x7C],
        'z' => [0x44, 0x64, 0x54, 0x4C, 0x44],
        '|' => [0x00, 0x00, 0x7F, 0x00, 0x00],
        '~' => [0x08, 0x04, 0x08, 0x10, 0x08],
        _ => [0x02, 0x01, 0x51, 0x09, 0x06],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(scenes: &[(&str, u32)], transitions: &[(&str, &str, u32)]) -> Project {
        let sc: Vec<Value> = scenes.iter().map(|(id, f)| json!({ "id": id, "src": format!("scenes/{id}.html"), "frames": f })).collect();
        let tr: Vec<Value> = transitions.iter().map(|(a, b, f)| json!({ "from": a, "to": b, "kind": "crossfade", "frames": f })).collect();
        let j = json!({ "mosio": 1, "name": "t", "width": 1920, "height": 1080, "fps": 30, "scenes": sc, "transitions": tr });
        Project::parse(&j.to_string()).expect("test project parses")
    }

    fn roles(pl: &Plan, scene: usize) -> Vec<(u32, Vec<String>)> {
        pl.1.get(&scene).map(|m| m.iter().map(|(f, r)| (*f, r.clone())).collect()).unwrap_or_default()
    }

    #[test]
    fn a_cut_shows_the_last_and_first_frame() {
        let p = project(&[("a", 60), ("b", 90)], &[]);
        let pl = plan(&p);
        assert_eq!(pl.0.len(), 1);
        assert_eq!(pl.0[0].kind, "cut");
        assert_eq!(roles(&pl, 0), vec![(0, vec!["first".to_string()]), (59, vec!["seam-1-before".to_string()])]);
        assert_eq!(roles(&pl, 1), vec![(0, vec!["seam-1-after".to_string()]), (89, vec!["last".to_string()])]);
    }

    #[test]
    fn a_transition_shows_the_clean_frames_around_the_overlap() {
        let p = project(&[("a", 60), ("b", 90), ("c", 30)], &[("a", "b", 15)]);
        let pl = plan(&p);
        assert_eq!(pl.0[0], Seam { index: 1, from: 0, to: 1, kind: "crossfade".into(), overlap: 15, before: 45, after: 15 });
        assert_eq!(pl.0[1].kind, "cut");
        assert_eq!(roles(&pl, 1), vec![(15, vec!["seam-1-after".to_string()]), (89, vec!["seam-2-before".to_string()])]);
        // the timeline agrees: scene b starts 15 frames before a ends
        assert_eq!(crate::notes::scene_starts(&p), vec![0, 45, 135]);
    }

    #[test]
    fn a_frame_with_several_roles_is_one_tile() {
        let p = project(&[("only", 1)], &[]);
        assert_eq!(roles(&plan(&p), 0), vec![(0, vec!["first".to_string(), "last".to_string()])]);
        let p = project(&[("a", 30), ("b", 1), ("c", 30)], &[]);
        assert_eq!(roles(&plan(&p), 1), vec![(0, vec!["seam-1-after".to_string(), "seam-2-before".to_string()])]);
    }

    #[test]
    fn args_are_bounded() {
        let ok = Args { tile_width: 480, columns: 4, ids: false, phone: Some(PHONE_WIDTH) };
        assert!(ok.check().is_ok());
        assert!(Args { tile_width: 10, ..ok }.check().is_err());
        assert!(Args { columns: 0, ..ok }.check().is_err());
        assert!(Args { phone: Some(5000), ..ok }.check().is_err());
    }

    #[test]
    fn fit_cuts_long_labels() {
        assert_eq!(fit("intro", 120, 2), "intro");
        assert_eq!(fit("a-very-long-scene-id", 72, 2), "a-ver~");
        assert_eq!(fit("x", 0, 2), "");
    }

    #[test]
    fn resample_averages_area() {
        // 2x2 black/white checker -> one grey pixel; a 1x1 source upscales to a flat block
        let src = Source { rgba: vec![0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 255], w: 2, h: 2 };
        assert_eq!(resample(&src, 1, 1, [0, 0, 0]), vec![128, 128, 128]);
        let one = Source { rgba: vec![10, 20, 30, 255], w: 1, h: 1 };
        assert_eq!(resample(&one, 3, 2, [0, 0, 0]), [10, 20, 30].repeat(6));
        // transparent pixels show the background
        let clear = Source { rgba: vec![255, 0, 0, 0], w: 1, h: 1 };
        assert_eq!(resample(&clear, 1, 1, [1, 2, 3]), vec![1, 2, 3]);
    }

    fn sample_tiles() -> Vec<Tile> {
        let grad = |seed: u8| {
            let (w, h) = (64u32, 36u32);
            let mut rgba = Vec::new();
            for y in 0..h {
                for x in 0..w {
                    rgba.extend_from_slice(&[(x * 4) as u8 ^ seed, (y * 7) as u8, seed, 255]);
                }
            }
            Source { rgba, w, h }
        };
        (0..3u8)
            .map(|k| Tile {
                scene: format!("s{k}"),
                frame: u32::from(k) * 10,
                film_frame: u64::from(k) * 40,
                time_s: f64::from(k) * 1.333,
                scene_time_s: 0.0,
                roles: vec![if k == 0 { "first".into() } else { format!("seam-{k}-after") }],
                image: format!("s{k}-00000.png"),
                source: grad(k * 50),
                boxes: vec![BoxLabel { id: format!("s{k}/title"), rect: [100.0, 200.0, 800.0, 120.0] }],
            })
            .collect()
    }

    fn header() -> Header {
        Header { name: "demo".into(), width: 1920, height: 1080, fps: "30".into(), frames: 120, seams: 2 }
    }

    #[test]
    fn the_sheet_is_reproducible_and_sized_by_layout() {
        let tiles = sample_tiles();
        let a = compose(&header(), &tiles, 480, 2, true, (1920, 1080));
        let b = compose(&header(), &tiles, 480, 2, true, (1920, 1080));
        assert_eq!(encode_png(&a.canvas).expect("png"), encode_png(&b.canvas).expect("png"));
        assert_eq!(a.tile, (480, 270));
        assert_eq!((a.canvas.w, a.canvas.h), (PAD + 2 * (480 + PAD), PAD + LINE_H + PAD + 2 * (270 + BAND_H + PAD)));
        assert_eq!(a.rects[2], [PAD, PAD + LINE_H + PAD + 270 + BAND_H + PAD, 480, 270]);
    }

    #[test]
    fn element_ids_are_drawn_only_when_asked() {
        let tiles = sample_tiles();
        let with = compose(&header(), &tiles, 480, 3, true, (1920, 1080));
        let without = compose(&header(), &tiles, 480, 3, false, (1920, 1080));
        assert_ne!(with.canvas.px, without.canvas.px);
        // the outline of s0/title starts at (100, 200) css px = (25, 50) in a 480 px tile, in the first box colour
        let [x, y, _, _] = with.rects[0];
        let i = (((y + 50 + 4) * with.canvas.w + x + 25) * 3) as usize;
        assert_eq!(with.canvas.px[i..i + 3], BOX_COLORS[0]);
    }

    #[test]
    fn the_phone_sheet_uses_phone_width_tiles() {
        let tiles = sample_tiles();
        let ph = compose(&header(), &tiles, PHONE_WIDTH, 4, false, (1080, 1920));
        assert_eq!(ph.tile, (390, 693));
        assert_eq!(ph.columns, 3);
    }

    #[test]
    fn every_printable_ascii_character_has_a_glyph_or_the_fallback() {
        let fallback = glyph('?');
        for c in (0x21u8..0x7f).map(char::from) {
            let g = glyph(c);
            assert!(g.iter().any(|&b| b != 0), "{c} draws nothing");
        }
        assert_eq!(glyph('\u{e9}'), fallback);
    }
}
