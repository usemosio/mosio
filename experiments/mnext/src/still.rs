//! mnext: what does not change between frames is not drawn again. A frame is the list of what is painted; the items
//! of this one that are not in the last one (and the other way round) say which pixels can differ. Only those
//! rectangles are drawn, the rest of the last frame's pixels stay. The result is bit for bit what drawing the whole
//! frame gives: everything that touches a rectangle is drawn, in order and as in a whole frame (into a second
//! buffer, from which only the rectangle is taken), so nothing depends on how Skia draws under a narrower clip.
//! A draw is clipped to the rectangle only where that cannot change a pixel (see `How`).

use anyrender::recording::RenderCommand as C;
use anyrender::Paint;
use anyrender_skia::{SkiaImageRenderer, SkiaScenePainter};
use kurbo::{Affine, PathEl, Rect, Shape};
use std::collections::HashMap;
use std::ops::Range;

/// One draw, or one whole layer, under the clips open around it.
struct Item { clips: Vec<usize>, at: Range<usize> }

/// The items of a drawing; `None` when a mask applies to the frame itself (it takes away all that is outside it).
fn items(cmds: &[C]) -> Option<Vec<Item>> {
    let (mut out, mut clips, mut i) = (vec![], vec![], 0);
    while i < cmds.len() {
        match cmds[i] {
            C::PushClipLayer(_) => clips.push(i),
            C::PopLayer => { clips.pop(); }
            C::PushMaskLayer(_) => return None,
            C::PushLayer(_) => {
                let (from, mut depth) = (i, 1);
                while depth > 0 && i + 1 < cmds.len() {
                    i += 1;
                    match cmds[i] { C::PushLayer(_) | C::PushClipLayer(_) | C::PushMaskLayer(_) => depth += 1, C::PopLayer => depth -= 1, _ => {} }
                }
                out.push(Item { clips: clips.clone(), at: from..i + 1 });
            }
            _ => out.push(Item { clips: clips.clone(), at: i..i + 1 }),
        }
        i += 1;
    }
    Some(out)
}

/// A quick number of an item, to find the ones that may be equal; equality itself is the commands'.
fn key(cmds: &[C], it: &Item) -> u64 {
    let mut k = (it.at.len() as u64) ^ ((it.clips.len() as u64) << 32);
    let mut mix = |v: u64| k = (k ^ v).wrapping_mul(0x100000001b3);
    let cmd = &cmds[it.at.start];
    let (t, p) = match cmd {
        C::Fill(c) => (c.transform, c.shape.elements().first()),
        C::Stroke(c) => (c.transform, c.shape.elements().first()),
        C::GlyphRun(c) => { if let Some(g) = c.glyphs.first() { mix(g.id as u64); mix(g.x.to_bits() as u64); mix(g.y.to_bits() as u64); } mix(c.glyphs.len() as u64); (c.transform, None) }
        C::BoxShadow(c) => { mix(c.box_shape.rect.x0.to_bits()); mix(c.box_shape.rect.y0.to_bits()); mix(c.std_dev.to_bits()); (c.transform, None) }
        C::PushLayer(c) => { mix(c.alpha.to_bits() as u64); (c.transform, c.clip.elements().first()) }
        _ => (Affine::IDENTITY, None),
    };
    for v in t.as_coeffs() { mix(v.to_bits()); }
    if let Some(PathEl::MoveTo(p)) = p { mix(p.x.to_bits()); mix(p.y.to_bits()); }
    k
}

fn equal(a: &[C], x: &Item, b: &[C], y: &Item) -> bool {
    x.at.len() == y.at.len() && x.clips.len() == y.clips.len() && a[x.at.clone()] == b[y.at.clone()]
        && x.clips.iter().zip(&y.clips).all(|(&i, &j)| a[i] == b[j])
}

/// Which items of each drawing have a partner in the other, partners in the same order in both.
fn matched(a: &[C], old: &[Item], b: &[C], new: &[Item]) -> (Vec<bool>, Vec<bool>) {
    let (mut in_old, mut in_new) = (vec![false; old.len()], vec![false; new.len()]);
    let mut from = 0;
    while from < old.len() && from < new.len() && equal(a, &old[from], b, &new[from]) { in_old[from] = true; in_new[from] = true; from += 1; }
    let (mut eo, mut en) = (old.len(), new.len());
    while eo > from && en > from && equal(a, &old[eo - 1], b, &new[en - 1]) { eo -= 1; en -= 1; in_old[eo] = true; in_new[en] = true; }
    let mut places: HashMap<u64, Vec<usize>> = HashMap::new();
    for i in from..eo { places.entry(key(a, &old[i])).or_default().push(i); }
    let mut next = from;
    for j in from..en {
        let Some(at) = places.get(&key(b, &new[j])) else { continue };
        let start = at.partition_point(|&i| i < next);
        // (a partner far ahead would leave all between without one; a few candidates are enough)
        if let Some(&i) = at[start..].iter().take(8).find(|&&i| equal(a, &old[i], b, &new[j])) { in_old[i] = true; in_new[j] = true; next = i + 1; }
    }
    (in_old, in_new)
}

/// Where a path's own transform puts it, as far as it can be said.
fn placed(t: Affine, r: Rect) -> Option<Rect> {
    let r = t.transform_rect_bbox(r);
    (r.is_finite() && r.x0 > -1e7 && r.y0 > -1e7 && r.x1 < 1e7 && r.y1 < 1e7).then_some(r)
}

/// blitz-paint's marks are layers whose "clip" says something else: `RASTER` (a `will-change: transform` layer,
/// its two numbers the scale its picture is made at) and a projection (a 3D transform).
const RASTER: f64 = -9.876543212348e250;

fn raster(c: &C) -> Option<f64> {
    let C::PushLayer(l) = c else { return None };
    match (l.clip.elements().first(), l.clip.elements().get(1)) {
        (Some(PathEl::MoveTo(a)), Some(PathEl::LineTo(b))) if b.y == RASTER => {
            // how far one pixel of the picture can reach on the screen
            let m = l.transform.as_coeffs();
            Some((m[0].hypot(m[1]) / a.x).max(m[2].hypot(m[3]) / a.y))
        }
        _ => None,
    }
}

fn projection(c: &C) -> bool {
    matches!(c, C::PushLayer(l) if matches!(l.clip.elements().get(1), Some(PathEl::LineTo(q)) if q.y < -1e200 && q.y != RASTER))
}

/// The pixels an item can draw: what is drawn in it, inside the clips around it (and a layer inside its own).
fn bounds(p: &mut SkiaScenePainter<'_>, cmds: &[C], it: &Item, frame: Rect) -> Option<Rect> {
    let own = &cmds[it.at.clone()];
    // a projection moves what is in it: it can be anywhere
    if own.iter().any(projection) { return None; }
    let mut b = p.drawn_bounds(own);
    // a raster layer's picture is resampled: its edge pixels reach a little past what is drawn in it
    let mut reach = 0.0f64;
    for c in own { if let Some(r) = raster(c) { if !r.is_finite() { return None; } reach = reach.max(2.0 * r + 4.0); } }
    if reach > 0.0 { b = b.map(|b| b.inflate(reach, reach)); }
    if let C::PushLayer(l) = &cmds[it.at.start] {
        if raster(&cmds[it.at.start]).is_none() {
            if let Some(c) = placed(l.transform, l.clip.bounding_box()) {
                let c = c.inflate(2.0, 2.0);
                b = Some(b.map_or(c, |b| b.intersect(c)));
            }
        }
    }
    let mut b = b?.intersect(frame);
    for &i in &it.clips {
        let C::PushClipLayer(c) = &cmds[i] else { continue };
        if let Some(c) = placed(c.transform, c.clip.bounding_box()) { b = b.intersect(c.inflate(2.0, 2.0)); }
    }
    Some(b)
}

/// Whether two rectangles share pixels (rectangles of no size share none).
fn meet(a: Rect, b: Rect) -> bool { a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1 && a.area() > 0.0 && b.area() > 0.0 }

/// Whether an edge of the path, `reach` wide on each side, may pass through `r` (curves by their control points).
fn edge_in(path: &kurbo::BezPath, t: Affine, reach: f64, r: Rect) -> bool {
    let (mut last, mut first) = (kurbo::Point::ZERO, kurbo::Point::ZERO);
    let near = |pts: &[kurbo::Point]| {
        let mut b = Rect::from_points(pts[0], pts[0]);
        for &q in &pts[1..] { b = b.union_pt(q); }
        let b = t.transform_rect_bbox(b.inflate(reach, reach)).inflate(1.5, 1.5);
        !b.is_finite() || (b.x0 < r.x1 && r.x0 < b.x1 && b.y0 < r.y1 && r.y0 < b.y1)
    };
    for &el in path.elements() {
        let hit = match el {
            PathEl::MoveTo(a) => { let open = last != first && near(&[last, first]); first = a; last = a; open }
            PathEl::LineTo(a) => { let h = near(&[last, a]); last = a; h }
            PathEl::QuadTo(a, b) => { let h = near(&[last, a, b]); last = b; h }
            PathEl::CurveTo(a, b, c) => { let h = near(&[last, a, b, c]); last = c; h }
            PathEl::ClosePath => { let h = near(&[last, first]); last = first; h }
        };
        if hit { return true; }
    }
    last != first && near(&[last, first])
}

/// How an item is drawn for a rectangle.
enum How {
    /// it cannot touch a pixel of it
    Not,
    /// as in a whole frame
    Whole,
    /// clipped to the rectangle: the shape is an upright rectangle or no edge of it passes through, and the colour of
    /// each pixel is a function of its place alone (a solid colour or a gradient)
    Clipped,
    /// clipped to the rectangle's rows only: a picture is sampled along a row, from the row's start, and a translucent
    /// colour is blended along it
    Rows,
}

fn how(cmds: &[C], it: &Item, b: Option<Rect>, r: Rect) -> How {
    if b.is_some_and(|b| !meet(b, r)) { return How::Not; }
    if it.at.len() != 1 { return How::Whole; }
    match &cmds[it.at.start] {
        C::Fill(f) => {
            // the colour of a pixel is then a function of its place alone, not of where its row began
            // (a colour that is not opaque is blended several pixels at a time, and what is left at the end of the row is
            // rounded another way: its rows are drawn from end to end)
            let flat = match f.brush { Paint::Solid(c) => c.components[3] == 1.0, Paint::Gradient(_) => true, _ => false };
            let rows = matches!(f.brush, Paint::Solid(_));
            // an upright rectangle: its sides stay where they are however much of it is drawn
            let c = f.transform.as_coeffs();
            let upright = c[1] == 0.0 && c[2] == 0.0 && f.shape.elements().len() <= 6 && f.shape.segments().all(|s| matches!(s, kurbo::PathSeg::Line(l) if l.p0.x == l.p1.x || l.p0.y == l.p1.y));
            if !edge_in(&f.shape, f.transform, 0.0, r) {
                // all of the rectangle is inside the shape, or none of it
                if f.transform.determinant() != 0.0 && !f.shape.contains(f.transform.inverse() * r.center()) { return How::Not; }
                if flat { return How::Clipped; }
                if rows && upright { return How::Rows; }
            }
            if !upright { How::Whole } else if flat { How::Clipped } else { How::Rows }
        }
        C::Stroke(s) => if edge_in(&s.shape, s.transform, s.style.width * s.style.miter_limit.max(1.5), r) { How::Whole } else { How::Not },
        // an outer shadow is cut out inside its box
        C::BoxShadow(s) => {
            let c = s.transform.as_coeffs();
            let radii = s.box_shape.radii;
            let round = [radii.top_left, radii.top_right, radii.bottom_right, radii.bottom_left].iter().fold(0.0f64, |m, v| m.max(v.x).max(v.y));
            let inside = matches!(s.kind, anyrender::BoxShadowKind::Outset) && c[1] == 0.0 && c[2] == 0.0
                && placed(s.transform, s.box_shape.rect.inflate(-round, -round)).is_some_and(|i| s.box_shape.rect.width() > 2.0 * round && s.box_shape.rect.height() > 2.0 * round
                    && i.x0 + 2.0 <= r.x0 && i.y0 + 2.0 <= r.y0 && i.x1 - 2.0 >= r.x1 && i.y1 - 2.0 >= r.y1);
            if inside { How::Not } else { How::Whole }
        }
        _ => How::Whole,
    }
}

/// Grown to whole multiples of 16 (dithering and sampling then fall where they do anyway) inside the frame.
fn grid(r: Rect, frame: Rect) -> Rect {
    Rect::new((r.x0 / 16.0).floor() * 16.0, (r.y0 / 16.0).floor() * 16.0, (r.x1 / 16.0).ceil() * 16.0, (r.y1 / 16.0).ceil() * 16.0).intersect(frame)
}

/// Adds a rectangle, keeping them apart from each other and few.
fn add(rects: &mut Vec<Rect>, mut r: Rect) {
    if r.area() <= 0.0 { return; }
    loop {
        let near = rects.iter().position(|o| meet(*o, r) || o.union(r).area() <= (o.area() + r.area()) * 1.25);
        match near { Some(i) => r = r.union(rects.swap_remove(i)), None => break }
    }
    rects.push(r);
    if rects.len() > 6 {
        let all = rects.drain(..).reduce(|a, b| a.union(b)).unwrap();
        rects.push(all);
    }
}

/// The rectangles outside which no pixel changes, what each item of the new drawing covers, and whether drawing only
/// those rectangles is less work than the whole frame.
pub struct Plan { items: Vec<Item>, pub bounds: Vec<Option<Rect>>, pub rects: Vec<Rect>, pub less: bool }

/// What is to be drawn to turn the pixels of `old` into those of `new`, or `None` where that is not known. The first `kept` commands of `new` are pixels already (the still layer), here as for a whole frame.
pub fn plan(renderer: &mut SkiaImageRenderer, old: &[C], new: &[C], w: u32, h: u32, kept: usize) -> Option<Plan> {
    let frame = Rect::new(0.0, 0.0, w as f64, h as f64);
    let (was, is) = (items(old)?, items(new)?);
    let (in_old, in_new) = matched(old, &was, new, &is);
    let mut plan = None;
    renderer.measure(|p| {
        let now: Vec<Option<Rect>> = is.iter().map(|i| bounds(p, new, i, frame)).collect();
        let mut rects = vec![];
        for (i, it) in was.iter().enumerate() {
            if !in_old[i] { match bounds(p, old, it, frame) { Some(b) if b.area() > 0.0 => add(&mut rects, grid(b, frame)), Some(_) => {} None => return } }
        }
        for (j, b) in now.iter().enumerate() {
            if !in_new[j] { match *b { Some(b) if b.area() > 0.0 => add(&mut rects, grid(b, frame)), Some(_) => {} None => return } }
        }
        // one inside a 3D projection reads the frame from where it is not known
        if is.iter().any(|it| new[it.at.clone()].iter().any(projection)
            && new[it.at.clone()].iter().any(|c| matches!(c, C::PushLayer(l) if l.backdrop_filter.is_some()))) { return; }
        // `backdrop-filter` reads what is under its box: the whole box is drawn when a part of it is
        let behind: Vec<Rect> = is.iter().filter_map(|it| match &new[it.at.start] {
            C::PushLayer(l) if l.backdrop_filter.is_some() => Some(placed(l.transform, l.clip.bounding_box()).map_or(frame, |b| grid(b.inflate(2.0, 2.0), frame))),
            _ => None,
        }).collect();
        loop {
            let Some(b) = behind.iter().find(|b| rects.iter().any(|r| meet(*r, **b) && r.union(**b) != *r)) else { break };
            add(&mut rects, *b);
        }
        // pixels touched, roughly: what an item covers, or the part of it in the rectangle where it is clipped
        let ink = |it: &Item, all: Rect| match &new[it.at.start] {
            // a line is thin however much it goes round
            C::Stroke(s) if it.at.len() == 1 => all.area().min(2.0 * (all.width() + all.height()) * (s.style.width + 2.0)),
            // a raster layer's picture is made again each time it is drawn
            C::PushLayer(_) if new[it.at.clone()].iter().any(|c| raster(c).is_some()) => all.area() * 4.0,
            // a filter goes over its layer's pixels several times
            C::PushLayer(_) if new[it.at.clone()].iter().any(|c| matches!(c, C::PushLayer(l) if l.filter.is_some())) => all.area() * 4.0,
            // one colour on whole pixels is a fraction of the work of anything blended, sampled or computed
            C::Fill(f) if it.at.len() == 1 && matches!(f.brush, Paint::Solid(c) if c.components[3] == 1.0) => all.area() * 0.1,
            _ => all.area(),
        };
        let cost = |rects: &[Rect]| rects.iter().map(|&r| r.area() * 0.1 + is.iter().zip(&now).filter(|(it, _)| it.at.start >= kept).map(|(it, b)| {
            let all = b.unwrap_or(frame);
            match how(new, it, *b, r) { How::Not => 0.0, How::Whole => ink(it, all), How::Clipped => ink(it, all).min(all.intersect(r).area() * ink(it, all) / all.area().max(1.0)), How::Rows => all.intersect(Rect::new(all.x0, r.y0, all.x1, r.y1)).area() }
        }).sum::<f64>()).sum::<f64>();
        let whole = frame.area() * 0.2 + is.iter().zip(&now).filter(|(it, _)| it.at.start >= kept).map(|(it, b)| ink(it, b.unwrap_or(frame))).sum::<f64>();
        let mut least = cost(&rects);
        if rects.len() > 1 {
            let one = vec![rects.iter().copied().reduce(|a, b| a.union(b)).unwrap()];
            let c = cost(&one);
            if c < least && behind.is_empty() { least = c; rects = one; }
        }
        plan = Some((now, rects, least < whole * 0.8));
    });
    let (bounds, rects, less) = plan?;
    let (items, bounds) = is.into_iter().zip(bounds).filter(|(it, _)| it.at.start >= kept).unzip();
    Some(Plan { items, bounds, rects, less })
}

/// Draws the plan's rectangles of `new` into `buf`, which holds the last frame; `side` is the second buffer and `kept`
/// the pixels of the commands the plan leaves out, if it does.
pub fn draw(renderer: &mut SkiaImageRenderer, plan: &Plan, new: &[C], tolerance: f64, w: u32, kept: Option<&[u8]>, side: &mut Vec<u8>, buf: &mut [u8]) {
    side.resize(buf.len(), 0);
    let scene = |commands: Vec<C>| anyrender::Scene { tolerance, commands };
    for &r in &plan.rects {
        let rows = (r.y0 as usize..r.y1 as usize).map(|y| (y * w as usize + r.x0 as usize) * 4..(y * w as usize + r.x1 as usize) * 4);
        for row in rows.clone() { match kept { Some(k) => side[row.clone()].copy_from_slice(&k[row]), None => side[row].fill(0) } }
        renderer.render_over(|p| {
            let mut open: &[usize] = &[];
            for (it, b) in plan.items.iter().zip(&plan.bounds) {
                let how = how(new, it, *b, r);
                if matches!(how, How::Not) { continue; }
                // the clips around this item: those it shares with the one before stay
                let same = open.iter().zip(&it.clips).take_while(|(a, b)| a == b).count();
                if same < open.len() { p.replay_bounded(&scene(vec![C::PopLayer; open.len() - same])); }
                if same < it.clips.len() { p.replay_bounded(&scene(it.clips[same..].iter().map(|&i| new[i].clone()).collect())); }
                open = &it.clips;
                // (the box itself is another item)
                p.cover_next(new, it.at.start);
                match how {
                    How::Clipped => p.replay_clipped(&scene(new[it.at.clone()].to_vec()), Some((r.x0 as i32, r.x1 as i32)), r.y0 as i32, r.y1 as i32),
                    How::Rows => p.replay_clipped(&scene(new[it.at.clone()].to_vec()), None, r.y0 as i32, r.y1 as i32),
                    _ => p.replay_bounded(&scene(new[it.at.clone()].to_vec())),
                }
            }
            p.replay_bounded(&scene(vec![C::PopLayer; open.len()]));
        }, side);
        for row in rows { buf[row.clone()].copy_from_slice(&side[row]); }
    }
}
