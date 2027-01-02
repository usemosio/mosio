//! The check of a scene of a draft: which of its WebGL canvases can be drawn at the draft's size (src/gl/small.rs).
use crate::gl::small::Look;
use crate::page::st;
use crate::scripts::run;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

/// How alike a canvas drawn small and the whole one brought down have to be, in every frame that is compared (SSIM).
const ALIKE: f64 = 0.98;
/// A canvas drawn small whose pixels would be this many of the video's, or more, is left whole: they would be seen.
const SHOWN: f64 = 1.2;
/// How many frames that draw a canvas are wanted, and how many frames are gone through for them.
const WANTED: usize = 2;
const LOOKED_AT: u32 = 64;

/// Compares frames spread over the scene with whole canvases and with small ones, and says which canvases look the same:
/// `canvases`, their numbers; `tried`, for each what came out, a word or the SSIM of its worst frame.
/// Only canvases that were there in the first frame: only those have the same number in every worker.
fn try_out(scope: &mut v8::HandleScope, by: i32, frames: u32, fps: u32) -> Value {
    let began = std::time::Instant::now();
    fn draw(scope: &mut v8::HandleScope, f: u32, fps: u32) {
        let ops = run(scope, &format!("__frame({f},{fps})"), "frame");
        let st = st();
        st.apply(&ops);
        st.step(f as f64 / fps as f64);
        st.animate(f, fps);
        st.show_canvases();
    }
    // (every second of them in the first round, the ones between in the next, ...)
    let ends = frames - 1;
    let mut rounds: Vec<Vec<u32>> = vec![(0..=8).map(|i| ends * i / 8).collect()];
    let mut n = 16;
    while n <= LOOKED_AT { rounds.push((0..n).skip(1).step_by(2).map(|i| (ends as u64 * i as u64 / n as u64) as u32).collect()); n *= 2; }
    let first: Vec<u32> = st().gls.keys().copied().collect();
    // (the frames of the first round are those the check has drawn: `looked`)
    let mut seen = SEEN.take();
    let (mut shown, mut times): (HashMap<u32, f64>, HashMap<u32, usize>) = Default::default();
    let count = |drawn: &[(u32, Look, f64)], shown: &mut HashMap<u32, f64>, times: &mut HashMap<u32, usize>| for (cid, _, size) in drawn { *times.entry(*cid).or_default() += 1; let s = shown.entry(*cid).or_default(); *s = s.max(*size); };
    for drawn in seen.values() { count(drawn, &mut shown, &mut times); }
    for round in rounds {
        for f in round {
            if seen.contains_key(&f) { continue; }
            draw(scope, f, fps);
            let drawn = st().canvases_drawn(by, true);
            count(&drawn, &mut shown, &mut times);
            seen.insert(f, drawn);
        }
        // (a canvas that is not in the page, as libraries make to ask what WebGL can do, is not waited for)
        let st = st();
        let placed = |c: &u32| st.gl_nodes.get(c).and_then(|n| st.doc.get_node(blitz_dom::NodeId::from_u64(*n))).is_some_and(|n| n.parent.is_some());
        if first.iter().filter(|c| placed(c)).all(|c| times.get(c).is_some_and(|n| *n >= WANTED)) { break; }
    }
    let mut said: BTreeMap<u32, Value> = BTreeMap::new();
    let mut trying = vec![];
    for cid in first {
        let st = st();
        let Some(g) = st.gls.get_mut(&cid) else { continue };
        let why = if !times.contains_key(&cid) { "not drawn in the frames looked at" }
            else if g.wants_whole() { "the page needs it whole" }
            else if shown[&cid] * by as f64 > SHOWN { "shown larger than it is" }
            else if !g.shrink(st.driver.as_mut().unwrap(), by) { "a size that does not divide" }
            else { trying.push(cid); continue };
        said.insert(cid, json!(why));
    }
    // draws the frames again, and gives for each of these canvases how alike its worst frame is
    let compare = |scope: &mut v8::HandleScope, which: &[u32]| -> HashMap<u32, f64> {
        let mut worst: HashMap<u32, f64> = which.iter().map(|c| (*c, 1.0)).collect();
        for (f, whole) in &seen {
            let whole: HashMap<u32, &Look> = whole.iter().map(|(cid, look, _)| (*cid, look)).collect();
            // (one that is too unlike already is not looked at again)
            if !which.iter().any(|c| whole.contains_key(c) && worst[c] >= ALIKE) { continue; }
            draw(scope, *f, fps);
            let small: HashMap<u32, Look> = st().canvases_drawn(1, false).into_iter().map(|(cid, look, _)| (cid, look)).collect();
            for cid in which {
                // (drawn in one and not in the other: the frame depends on the ones before)
                let like = match (whole.get(cid), small.get(cid)) { (None, None) => continue, (Some(&a), Some(b)) => a.like(b), _ => 0.0 };
                let w = worst.get_mut(cid).unwrap();
                *w = w.min((like * 1e4).round() / 1e4);
            }
        }
        worst
    };
    let like = compare(scope, &trying);
    for cid in &trying { said.insert(*cid, if st().gls[cid].wants_whole() { json!("the page needs it whole") } else { json!(like[cid]) }); }
    let fit: Vec<String> = said.iter().filter(|(_, v)| v.as_f64().is_some_and(|v| v >= ALIKE)).map(|(c, _)| c.to_string()).collect();
    json!({ "ms": began.elapsed().as_secs_f64() * 1e3, "canvases": fit.join(","), "tried": said.into_iter().map(|(c, v)| (c.to_string(), v)).collect::<serde_json::Map<_, _>>() })
}

thread_local! {
    /// What the check saw of the canvases in each of its frames, drawn whole.
    static SEEN: std::cell::RefCell<BTreeMap<u32, Vec<(u32, Look, f64)>>> = Default::default();
}
/// In the check of a scene, after each of its frames: keeps what the canvases show, to compare.
pub(crate) fn looked(f: u32) {
    let Some(by) = crate::gl::small::by() else { return };
    let drawn = st().canvases_drawn(by, true);
    SEEN.with_borrow_mut(|s| s.insert(f, drawn));
}

/// At the end of the check of a scene: tries the canvases, where the page has some and the video is drawn smaller, and
/// leaves what came of it for the render.
pub(crate) fn tried(scope: &mut v8::HandleScope, frames: u32, fps: u32) {
    if let Some(by) = crate::gl::small::by().filter(|_| crate::gl::small::held()) { crate::gl::small::say(&try_out(scope, by, frames, fps)); }
}
