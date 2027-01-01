//! Layers that Chromium does not make either. Not only slower: laying a picture of a colour over a page rounds
//! otherwise than drawing the paler colour does.
//!  - A layer of plain opacity around one single drawing is that drawing made paler (cc folds the alpha of a
//!    `SaveLayerAlpha` into the one operation in it).
//!  - A clip around one rectangle that lies in it cuts nothing (blitz-paint puts one around every picture).
//!  - A layer that blends, with nothing in it but a layer of plain opacity, is one layer that does both.

use anyrender::{recording::{LayerCommand, RenderCommand as C}, Paint};
use kurbo::{Rect, Shape};

/// `page` is what can be seen, in the pixels drawn.
pub fn layers(cmds: &mut Vec<C>, page: Rect) {
    // a layer that cuts nothing off and has no filter (the marks blitz-paint makes of a layer have a clip far out)
    let open = |l: &LayerCommand| l.filter.is_none() && l.backdrop_filter.is_none() && l.clip.elements().len() <= 6
        && l.transform.as_coeffs()[1..3] == [0.0, 0.0] && l.transform.transform_rect_bbox(l.clip.bounding_box()).contains_rect(page);
    let plain = |l: &LayerCommand| l.alpha < 1.0 && l.blend == Default::default() && open(l);
    // the opacity of an element that Chromium composites (see `layer_clip` in blitz-paint) is cut to a whole number of
    // 255 there, not rounded, unless the element is one plain colour
    let cut = |l: &LayerCommand| if l.alpha < 1.0 && open(l) && l.clip.bounding_box().x0 < -1.5e5 { (l.alpha * 255.0).floor() / 255.0 } else { l.alpha };
    // where each layer ends
    let (mut end, mut stack) = (vec![0; cmds.len()], vec![]);
    for (i, c) in cmds.iter().enumerate() {
        match c { C::PushLayer(_) | C::PushClipLayer(_) | C::PushMaskLayer(_) => stack.push(i), C::PopLayer => if let Some(o) = stack.pop() { end[o] = i }, _ => {} }
    }
    let mut gone = vec![false; cmds.len()];
    let flat = |t: kurbo::Affine| t.as_coeffs()[1..3] == [0.0, 0.0];
    for i in (0..cmds.len()).rev() {
        let last = end[i];
        if last == 0 { continue; }
        // what is left in it, if that is one command (inner layers are done already)
        let mut left = (i + 1..last).filter(|k| !gone[*k]);
        let (only, more) = (left.next(), left.next().is_some());
        let Some(only) = only else {
            // a clip with nothing in it (one that was taken off for a placed box and put on again, see blitz-paint)
            if matches!(cmds[i], C::PushClipLayer(_)) { (gone[i], gone[last]) = (true, true); }
            continue;
        };
        match &cmds[i] {
            C::PushClipLayer(c) if !more => {
                let C::Fill(f) = &cmds[only] else { continue };
                let on = c.transform.transform_rect_bbox(c.clip.bounding_box());
                let whole = flat(c.transform) && c.clip.elements().len() <= 6 && (c.clip.area().abs() - c.clip.bounding_box().area()).abs() < 1e-6 * on.area().max(1.0);
                let what = f.transform.transform_rect_bbox(f.shape.bounding_box());
                if whole && flat(f.transform) && on.inflate(1e-3, 1e-3).contains_rect(what) { (gone[i], gone[last]) = (true, true); }
            }
            C::PushLayer(l) if plain(l) && !more => {
                let (alpha, cut) = (l.alpha, cut(l));
                let brush = match &mut cmds[only] { C::Fill(d) => &mut d.brush, C::Stroke(d) => &mut d.brush, C::GlyphRun(d) => &mut d.brush, _ => continue };
                match brush {
                    Paint::Solid(c) => *c = c.multiply_alpha(alpha),
                    Paint::Gradient(g) => *g = std::mem::take(g).multiply_alpha(alpha),
                    Paint::Image(m) => m.sampler.alpha *= cut,
                    _ => continue,
                }
                (gone[i], gone[last]) = (true, true);
            }
            C::PushLayer(l) if l.blend != Default::default() && open(l) => {
                // (an inner layer still there and closed last)
                let close = (i + 1..last).rev().find(|k| !gone[*k]);
                let C::PushLayer(inner) = &cmds[only] else { continue };
                if !plain(inner) || close != Some(end[only]) { continue; }
                let alpha = inner.alpha;
                (gone[only], gone[end[only]]) = (true, true);
                let C::PushLayer(l) = &mut cmds[i] else { unreachable!() };
                l.alpha *= alpha;
            }
            _ => {}
        }
    }
    for (c, gone) in cmds.iter_mut().zip(&gone) {
        if let C::PushLayer(l) = c { if !gone { l.alpha = cut(l); } }
    }
    let mut k = 0;
    cmds.retain(|_| { k += 1; !gone[k - 1] });
}
