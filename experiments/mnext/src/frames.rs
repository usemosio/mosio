//! The frame loop: draws the frames of a range, as little of each as has changed, and hands them to the encoder.
use crate::page::st;
use crate::report::NOTES;
use crate::scripts::run;
use crate::share::{Out, Pace, Sheets};
use crate::machine::cpu_ms;
use crate::workers::{HISTORY, TIMED, hash, pieces, straight};
use crate::{ahead, fold, guard, light_x264, still, yuv};
use anyrender::ImageRenderer;
use serde_json::{Value, json};
use std::io::Write;
use std::process::Stdio;
use std::time::Instant;

/// Where a frame is drawn: in memory by the processor, or on a texture of the graphics card and read back.
enum Target { Cpu(anyrender_skia::SkiaImageRenderer, Vec<u8>), Gpu { frame: skia_safe::Surface, still: skia_safe::Surface, cache: anyrender_skia::SkiaSceneCache, w: i32, h: i32 } }
impl Target {
    fn new(w: u32, h: u32) -> Self {
        let st = st();
        st.use_skia();
        if let Some(g) = st.gr.as_mut() {
            let info = skia_safe::ImageInfo::new((w as i32, h as i32), skia_safe::ColorType::BGRA8888, skia_safe::AlphaType::Premul, None);
            let mut mk = || skia_safe::gpu::surfaces::render_target(&mut g.ctx, skia_safe::gpu::Budgeted::Yes, &info, None, skia_safe::gpu::SurfaceOrigin::TopLeft, None, false, None);
            if let (Some(frame), Some(still)) = (mk(), mk()) { return Target::Gpu { frame, still, cache: Default::default(), w: w as i32, h: h as i32 }; }
            st.unsup.push("skia on the graphics card: no render target".into());
        }
        Target::Cpu(anyrender_skia::SkiaImageRenderer::new(w, h), vec![0u8; (w * h * 4) as usize])
    }
    /// Draws into the kept layer: from nothing with `fresh`, else on top of what it holds.
    fn still(&mut self, fresh: bool, f: impl FnOnce(&mut anyrender_skia::SkiaScenePainter<'_>)) {
        match self {
            Target::Cpu(r, still) => if fresh { r.render(f, still) } else { r.render_over(f, still) },
            Target::Gpu { still, cache, .. } => {
                st().use_skia();
                let c = still.canvas();
                c.restore_to_count(1); c.reset_matrix();
                if fresh { c.clear(skia_safe::Color::TRANSPARENT); }
                f(&mut anyrender_skia::SkiaScenePainter::new(c, cache));
                cache.next_gen();
            }
        }
    }
    /// Draws a frame into `buf`: on top of the kept layer with `over_still`, else from nothing.
    fn frame(&mut self, over_still: bool, buf: &mut [u8], f: impl FnOnce(&mut anyrender_skia::SkiaScenePainter<'_>)) {
        match self {
            Target::Cpu(r, still) => if over_still { buf.copy_from_slice(still); r.render_over(f, buf) } else { r.render(f, buf) },
            Target::Gpu { frame, still, cache, w, h } => {
                st().use_skia();
                let c = frame.canvas();
                c.restore_to_count(1); c.reset_matrix();
                c.clear(skia_safe::Color::TRANSPARENT);
                if over_still { still.draw(c, (0, 0), skia_safe::SamplingOptions::default(), None); }
                f(&mut anyrender_skia::SkiaScenePainter::new(c, cache));
                cache.next_gen();
                let info = skia_safe::ImageInfo::new((*w, *h), skia_safe::ColorType::BGRA8888, skia_safe::AlphaType::Premul, None);
                frame.read_pixels(&info, buf, (*w * 4) as usize, (0, 0));
            }
        }
    }
}

/// A tiled background or mask is a new pattern, with a new id, every time it is painted, so the same tile looked like
/// another one: the still layer ended at it, and Skia made its pixels again each frame (an SVG of noise is slow).
/// A pattern with the content of one in the last drawing becomes that one. `seen` holds this drawing's patterns only.
fn same_patterns(cmds: &mut [anyrender::recording::RenderCommand], seen: &mut Vec<anyrender::Pattern>) {
    use anyrender::{Paint, recording::RenderCommand as C};
    let last = std::mem::take(seen);
    for cmd in cmds {
        let brush = match cmd { C::Fill(c) => &mut c.brush, C::Stroke(c) => &mut c.brush, C::GlyphRun(c) => &mut c.brush, _ => continue };
        let Paint::Pattern(p) = brush else { continue };
        let like = |o: &&anyrender::Pattern| o.id() == p.id() || (o.tile() == p.tile() && o.scene() == p.scene());
        match seen.iter().find(like) {
            Some(o) => *p = o.clone(),
            None => { if let Some(o) = last.iter().find(like) { *p = o.clone(); } seen.push(p.clone()); }
        }
    }
}

/// How much of a video a worker may leave to another to encode at a time, in bytes.
const LEFT: usize = 128 << 20;

/// How far a range is, for who may want to cut it short: the next frame, what the last one took from its scripts to the
/// encoder, and what of that a worker that only goes through it spends too.
pub(crate) struct Step { pub at: u32, pub frame_ms: f64, pub skip_ms: f64 }

/// What a process does with a range when its page has come to where it begins: it draws it; it is a copy now that draws it,
/// one that draws only its first frame, to be compared, or one that goes on to another range; or it leaves it and goes on
/// to the next (src/ahead.rs).
pub(crate) enum Turn { Draw, Copied, Compare, Late, Pass }

/// Renders the frames lo..hi of every range `ranges` hands out, later ones after earlier ones, and encodes each range
/// with a file into that file, or a run into the pieces it goes through (src/share.rs). `ranges` is told how far this
/// process is and what its frames take. `cut` is asked after
/// every frame whether the range is to end earlier than was said. The page has been through the first `done` frames, and
/// `turn` is asked where a range begins. `Null` when this process shares the video with workers
/// it started and the pieces do not fit together: then all of it is drawn again. Also when this process has become a copy
/// of the one that drew (src/ahead.rs).
pub(crate) fn frames_range(scope: &mut v8::HandleScope, ranges: &mut dyn FnMut(Pace) -> Option<(u32, u32, Out)>, cut: &mut dyn FnMut(Step) -> Option<u32>, mut done: u32, turn: &mut dyn FnMut(u32) -> Turn, w: u32, h: u32, fps: u32, enc_args: &(String, String)) -> Value {
    let scale = st().scale;
    // the size drawn at: even, as the encoder wants
    let (rw, rh) = if scale == 1.0 { (w, h) } else { ((((w as f64 * scale) as u32 + 1) & !1).max(2), (((h as f64 * scale) as u32 + 1) & !1).max(2)) };
    // (what the page is laid out at already is not drawn that much smaller once more)
    let zoom = scale / st().doc.viewport().scale_f64();
    // --as-drawn: the video has that size too
    let (w, h) = if std::env::args().any(|a| a == "--as-drawn") { (rw, rh) } else { (w, h) };
    let mut target = Target::new(rw, rh);
    let mut buf = vec![0u8; (rw * rh * 4) as usize];
    // the frame as the encoder takes it (src/yuv.rs), and where `buf` has changed since it was made (`None`: anywhere)
    let direct = (rw, rh) == (w, h);
    let (mut planes, mut stale): (Vec<u8>, Option<Vec<kurbo::Rect>>) = (vec![], None);
    // MNEXT_EDGES=H:T:dir (set by `mnext project`): frames before H and from T on are not encoded but kept as they
    // were drawn, one file each in dir, for the transition they are blended in.
    let edges: Option<(u32, u32, String)> = std::env::var("MNEXT_EDGES").ok().and_then(|e| { let mut p = e.splitn(3, ':'); Some((p.next()?.parse().ok()?, p.next()?.parse().ok()?, p.next()?.to_string())) });
    let encoder = |out: &str| {
        crate::stop::command(std::env::var("FFMPEG").unwrap_or("ffmpeg".into()))
            .args(yuv::input_args((rw as u64, rh as u64), (w as u64, h as u64), fps))
            .args(if std::env::var("MNEXT_ENC").is_ok_and(|e| e == "nvenc") {
                // constant quality, eight steps above x264's crf for about the same picture
                let cq = (enc_args.1.parse::<f32>().unwrap_or(18.0) + 8.0).min(51.0).to_string();
                vec!["-c:v".to_string(), "h264_nvenc".into(), "-preset".into(), if matches!(enc_args.0.as_str(), "ultrafast" | "superfast" | "veryfast") { "p1" } else { "p4" }.into(), "-rc".into(), "vbr".into(), "-cq".into(), cq, "-b:v".into(), "0".into(), "-g".into(), (2 * fps).to_string()]
            } else {
                vec!["-c:v".to_string(), "libx264".into(), "-preset".into(), enc_args.0.clone(), "-crf".into(), enc_args.1.clone(), "-threads".into(), "2".into(), "-g".into(), (2 * fps).to_string()].into_iter().chain(light_x264(&enc_args.0)).collect::<Vec<_>>()
            })
            .args(["-color_primaries", "bt709", "-color_trc", "bt709", "-colorspace", "bt709", out])
            .stdin(Stdio::piped()).spawn().unwrap()
    };
    // The still layer: what the page draws first and draws the same way frame after frame (a background, say) is
    // kept as pixels, and only the rest is drawn again. `prev` is the last frame's drawing, `ends` where each of its
    // outermost items ends; `still` holds the first `still_len` commands of it as pixels.
    let (mut prev, mut prev_same): (Vec<anyrender::recording::RenderCommand>, usize) = (vec![], 0);
    let (mut patterns, mut held) = (vec![], 0u32);
    let (mut still_len, mut still_frames, mut still_cmds, mut all_cmds, mut still_built) = (0usize, 0u32, 0usize, 0usize, 0u32);
    // Frames of which only the rectangles that can have changed are drawn (src/still.rs). MNEXT_STILL=0 draws every
    // frame whole; MNEXT_STILL=check also draws it whole and counts the frames where the two differ.
    let how = std::env::var("MNEXT_STILL").unwrap_or_default();
    let (mut side, mut check, mut part_frames, mut part_pixels, mut part_bad) = (vec![], vec![], 0u32, 0.0, 0u32);
    let (mut t_script, mut t_paint, mut t_enc, mut drawn) = (0.0, 0.0, 0.0, 0u32);
    let args: Vec<String> = std::env::args().collect();
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let mut guard = arg("--guard").map(|d| guard::Guard::open(std::path::Path::new(&d), arg("--guard-min").and_then(|v| v.parse().ok()).unwrap_or(0.97), arg("--guard-min-part").and_then(|v| v.parse().ok()).unwrap_or(0.8)))
        .and_then(|g| g.map_err(|e| st().unsup.push(format!("guard: {e}"))).ok());
    let mut resolve0 = st().resolve_ms;
    let (mut busy, mut cpu0) = (Instant::now(), cpu_ms());
    // the encoders that may still be writing
    let mut encoders: std::collections::VecDeque<std::process::Child> = Default::default();
    // (and what going past frames took before this process was copied)
    let (mut t_skip, mut t_before) = (0.0, 0.0);
    let frames: u32 = arg("--frames").map(|v| v.parse().unwrap()).unwrap_or(60);
    // (there may be no table yet: a range that is cut short starts one)
    let seams = || pieces().filter(|p| p.look);
    // (four bytes for a pixel, which is the most)
    let leave = (LEFT / (rw as usize * rh as usize * 4)).max(4) as u32;
    let mut next = ranges(Pace { leave, ..Pace::default() });
    // what the frames that were drawn took, lately and all in all, and how many were drawn and gone past
    let (mut lately, mut t_shown, mut shown, mut passed) = (0.0, 0.0, 0u32, 0u32);
    let edge = |f: u32| edges.as_ref().is_some_and(|e| f < e.0 || f >= e.1);
    let mut sheets: Option<Sheets> = None;
    // the frame this worker jumped to last
    let mut from = 0;
    while let Some((lo, mut hi, mut out)) = next.take() {
    let t = Instant::now();
    let history = HISTORY.load(std::sync::atomic::Ordering::Relaxed);
    let jumped = lo != done;
    if jumped { from = lo; }
    // The scripts of the frames between always run, in order: what a page keeps from one frame to the next (GSAP's
    // `svgOrigin`, a tween's first values) is then as with one worker. Style and layout are settled for them only where the
    // look depends on it, or when a script asks. Where the pieces of a WebGL page are compared, what its scripts only
    // draw into the canvas itself is left out: `skim` in src/gl.rs.
    let settle = straight() || history || TIMED.load(std::sync::atomic::Ordering::Relaxed) || blitz_dom::util::has_animations();
    if lo > done {
        st().passing = true;
        for f in done..lo {
            if let (Some(p), Some(d)) = (seams(), st().driver.as_mut()) {
                if d.missed { p.spoil(); }
                if p.bad() { break; }
                d.skim = !settle;
                // (going past a long stretch takes a while, and another worker can have died)
                if f % 16 == 0 { cut(Step { at: f, frame_ms: 0.0, skip_ms: 0.0 }); }
            }
            let ops = run(scope, &format!("__frame({f},{fps})"), "frame");
            let st = st();
            st.apply(&ops);
            if !settle { continue; }
            st.step(f as f64 / fps as f64);
            st.animate(f, fps);
            st.fresh();
            if history { st.check.layers(&mut st.doc); }
        }
        st().passing = false;
        if let Some(d) = st().driver.as_mut() { d.skim = false; }
    }
    t_skip += t.elapsed().as_secs_f64() * 1e3;
    passed += lo.saturating_sub(done);
    let turn = turn(lo);
    if let Turn::Copied | Turn::Compare | Turn::Late = turn { (busy, cpu0, resolve0, t_before) = (Instant::now(), cpu_ms(), st().resolve_ms, t_skip); (st().canvas_ms, st().media_ms, st().check.ms) = (0.0, 0.0, 0.0); }
    if let Turn::Pass | Turn::Late = turn { done = lo; next = ranges(Pace { at: lo, frame_ms: 0.0, skip_ms: t_skip / passed.max(1) as f64, leave }); continue; }
    if let Turn::Compare = turn { (hi, out) = (lo + 1, Out::Nowhere); }
    done = hi;
    if let (Out::Pieces(out), true) = (&out, sheets.is_none()) { sheets = Some(Sheets::new(out, &encoder, &edge)); }
    let mut enc: Option<std::process::Child> = None;
    let mut f = lo;
    while f <= hi {
        let seams = seams();
        // (somebody else can have taken what is left of a run)
        if let (Out::Pieces(_), Some(p)) = (&out, &seams) { if f < hi && !p.runs().claim(lo, f, lately) { hi = f; done = hi; } }
        if f == hi {
            next = ranges(Pace { at: f, frame_ms: t_shown / shown.max(1) as f64, skip_ms: t_skip / passed.max(1) as f64, leave });
            // the frame after the piece, to compare; not where this worker goes on with it
            if seams.is_none() || matches!(out, Out::Nowhere) || f >= frames || next.as_ref().is_some_and(|n| n.0 == hi) { break; }
            done = hi + 1;
        }
        // (without a table: a script wants to see whole what was drawn small, src/gl/small.rs)
        if seams.as_ref().map_or_else(|| st().driver.as_ref().is_some_and(|d| d.missed), |p| p.bad()) {
            // what the workers make is thrown away (see where they are started)
            for mut e in enc.take().into_iter().chain(encoders.drain(..)).chain(sheets.take().into_iter().flat_map(Sheets::stop)) { let _ = e.kill(); let _ = e.wait(); }
            if arg("--range").is_none() && !ahead::copied() { return Value::Null; }
            unsafe { libc::_exit(crate::join::AGAIN) }
        }
        let (t0, resolved, canvas0) = (Instant::now(), st().resolve_ms, st().canvas_ms);
        let ops = run(scope, &format!("__frame({f},{fps})"), "frame");
        let st = st();
        st.apply(&ops);
        st.step(f as f64 / fps as f64);
            st.animate(f, fps);
        st.show_canvases();
        let script_ms = t0.elapsed().as_secs_f64() * 1e3;
        t_script += script_ms;
        if st.dirty || st.redraw || f == lo {
            st.inspect();
            st.redraw = false;
            let t2 = Instant::now();
            if !st.layers {
                if let Some(p) = seams.as_ref() { p.needed(from, st.canvases_lacking(None)); }
                stale = None;
                target.frame(false, &mut buf, |scene| blitz_paint::paint_scene(scene, &mut st.doc, zoom, rw, rh, 0, 0));
            } else {
                use anyrender::recording::RenderCommand as C;
                let mut rec = anyrender::Scene::new();
                blitz_paint::paint_scene(&mut rec, &mut st.doc, zoom, rw, rh, 0, 0);
                let mut cmds = std::mem::take(&mut rec.commands);
                if let Some(p) = seams.as_ref() { p.needed(from, st.canvases_lacking(Some(&cmds))); }
                same_patterns(&mut cmds, &mut patterns);
                fold::layers(&mut cmds, kurbo::Rect::new(0.0, 0.0, rw as f64, rh as f64));
                // the same drawing as the last one: `buf` holds its pixels already
                if drawn > 0 && cmds == prev {
                    held += 1;
                } else {
                // How many commands at the start are the same as in the last frame, cut where nothing but plain clips
                // is open: a clip can be closed after the kept part and opened again for the rest.
                let (mut same, mut open, mut i): (usize, Vec<(usize, bool)>, usize) = (0, vec![], 0);
                while i < cmds.len() && i < prev.len() && cmds[i] == prev[i] {
                    match cmds[i] { C::PushClipLayer(_) => open.push((i, true)), C::PushLayer(_) | C::PushMaskLayer(_) => open.push((i, false)), C::PopLayer => { open.pop(); } _ => {} }
                    i += 1;
                    if open.iter().all(|o| o.1) { same = i; }
                }
                // the clips open at a place in the drawing
                let clips = |cmds: &[C], at: usize| { let mut o = vec![]; for (k, c) in cmds[..at].iter().enumerate() { match c { C::PushClipLayer(_) | C::PushLayer(_) | C::PushMaskLayer(_) => o.push(k), C::PopLayer => { o.pop(); } _ => {} } } o };
                let tol = rec.tolerance;
                // commands a..b drawn as a whole: inside the clips open at a, which are closed again at b
                let part = |cmds: &[C], a: usize, b: usize| {
                    let mut v: Vec<C> = clips(cmds, a).into_iter().map(|k| cmds[k].clone()).collect();
                    v.extend_from_slice(&cmds[a..b]);
                    v.extend(clips(cmds, b).iter().map(|_| C::PopLayer));
                    anyrender::Scene { tolerance: tol, commands: v }
                };
                // kept pixels stay good while this frame starts with what they hold; they grow only to what two frames in a row agree on
                let steady = same.min(prev_same);
                if still_len > same || (still_len == 0 && same > 0) {
                    still_len = same;
                    if still_len > 0 {
                        let head = part(&cmds, 0, still_len);
                        target.still(true, |p| p.replay_bounded(&head));
                        still_built += 1;
                    }
                } else if steady > still_len {
                    let more = part(&cmds, still_len, steady);
                    target.still(false, |p| p.replay_bounded(&more));
                    still_len = steady;
                    still_built += 1;
                }
                all_cmds += cmds.len();
                // only the rectangles that can have changed, on the last frame's pixels (src/still.rs)
                let plan = match &mut target { Target::Cpu(r, _) if drawn > 0 && how != "0" => still::plan(r, &prev, &cmds, rw, rh, still_len), _ => None };
                stale = stale.zip(plan.as_ref()).map(|(mut s, p)| { s.extend_from_slice(&p.rects); s });
                if let (Some(plan), Target::Cpu(r, kept)) = (plan.filter(|p| p.less), &mut target) {
                    still::draw(r, &plan, &cmds, tol, rw, (still_len > 0).then_some(&kept[..]), &mut side, &mut buf);
                    part_frames += 1;
                    part_pixels += plan.rects.iter().map(|r| r.area()).sum::<f64>() / (rw * rh) as f64;
                    if how == "check" {
                        check.resize(buf.len(), 0);
                        let all = anyrender::Scene { tolerance: tol, commands: cmds };
                        anyrender::ImageRenderer::render(r, |p| p.replay_bounded(&all), &mut check[..]);
                        cmds = all.commands;
                        if check != buf {
                            part_bad += 1;
                            let at: Vec<usize> = (0..buf.len() / 4).filter(|i| buf[i * 4..i * 4 + 4] != check[i * 4..i * 4 + 4]).collect();
                            let (xs, ys): (Vec<usize>, Vec<usize>) = at.iter().map(|i| (i % rw as usize, i / rw as usize)).unzip();
                            eprintln!("mnext: still check: frame {f}: {} pixels differ in {:?}..{:?} x {:?}..{:?}; drawn {:?}", at.len(), xs.iter().min(), xs.iter().max(), ys.iter().min(), ys.iter().max(), plan.rects);
                            buf.copy_from_slice(&check);
                        }
                    }
                } else if still_len > 0 {
                    let tail = part(&cmds, still_len, cmds.len());
                    target.frame(true, &mut buf, |p| p.replay_bounded(&tail));
                    still_frames += 1; still_cmds += still_len;
                } else {
                    let all = anyrender::Scene { tolerance: rec.tolerance, commands: cmds };
                    target.frame(false, &mut buf, |p| p.replay_bounded(&all));
                    cmds = all.commands;
                }
                prev = cmds; prev_same = same;
                }
            }
            t_paint += t2.elapsed().as_secs_f64() * 1e3;
            drawn += 1;
        }
        if let Some(p) = seams.as_ref().filter(|p| f == hi || f == lo && jumped || p.probed(f)) { p.seam(f, f == lo && jumped, hash(&buf), &st.canvas_looks(), st.canvases_lacking(None), from); }
        if st.driver.as_ref().is_some_and(|d| d.missed) { match seams.as_ref() { Some(p) => p.spoil(), None => continue } }
        if f == hi { break; }
        if let Some(g) = guard.as_mut() { if let Err(e) = g.frame(f, &buf, w, h) { st.unsup.push(e); } }
        let t3 = Instant::now();
        if let Some((_, _, dir)) = edges.as_ref().filter(|_| edge(f)) { std::fs::write(format!("{dir}/{f}.bgra"), &buf).unwrap(); }
        else if !matches!(out, Out::Nowhere) {
            if direct {
                match &stale { Some(rects) => yuv::update(&buf, rw as usize, rh as usize, rects, &mut planes), None => yuv::from_bgra(&buf, rw as usize, rh as usize, &mut planes) }
                if how == "check" {
                    yuv::from_bgra(&buf, rw as usize, rh as usize, &mut check);
                    if check != planes { part_bad += 1; eprintln!("mnext: still check: frame {f}: the converted frame differs; changed {stale:?}"); planes.copy_from_slice(&check); }
                }
                stale = Some(vec![]);
            }
            if let Out::File(out) = &out { enc.get_or_insert_with(|| encoder(out)).stdin.as_mut().unwrap().write_all(if direct { &planes } else { &buf }).unwrap(); }
        }
        if let (Out::Pieces(_), Some(s), Some(p)) = (&out, sheets.as_mut(), &seams) {
            s.put(p, f, if direct { &planes } else { &buf });
            encoders.extend(s.fetch(p));
            while encoders.len() > 1 { encoders.pop_front().unwrap().wait().unwrap(); }
        }
        t_enc += t3.elapsed().as_secs_f64() * 1e3;
        let took = t0.elapsed().as_secs_f64() * 1e3;
        (lately, t_shown, shown) = (if shown == 0 { took } else { lately * 0.8 + took * 0.2 }, t_shown + took, shown + 1);
        f += 1;
        // going through a WebGL frame leaves out the drawing, but not what is drawn into framebuffers of the script's own
        let passes = st.driver.as_mut().is_none_or(|d| std::mem::take(&mut d.passes)) || st.gpu.is_some();
        let skip_ms = if settle { script_ms + st.resolve_ms - resolved } else if passes { script_ms } else { (script_ms - (st.canvas_ms - canvas0)).max(0.0) };
        if f < hi { 
            let end = cut(Step { at: f, frame_ms: t0.elapsed().as_secs_f64() * 1e3, skip_ms });
            // (the encoders are the other one's: this closes only what this process has of their pipes)
            if ahead::new() { return Value::Null; }
            if let Some(end) = end { hi = end.clamp(f, hi); done = hi; }
        }
    }
    // this range's encoder finishes while the next range is drawn
    let t3 = Instant::now();
    if let Some(mut e) = enc { drop(e.stdin.take()); encoders.push_back(e); }
    while encoders.len() > 1 { encoders.pop_front().unwrap().wait().unwrap(); }
    t_enc += t3.elapsed().as_secs_f64() * 1e3;
    }
    let t3 = Instant::now();
    // the frames others still draw for a piece of this worker
    while let (Some(s), Some(p)) = (sheets.as_mut().filter(|s| s.wait()), pieces()) {
        encoders.extend(s.fetch(&p));
        if p.bad() {
            for mut e in encoders.drain(..).chain(sheets.take().into_iter().flat_map(Sheets::stop)) { let _ = e.kill(); let _ = e.wait(); }
            if arg("--range").is_none() && !ahead::copied() { return Value::Null; }
            unsafe { libc::_exit(7) }
        }
        cut(Step { at: frames, frame_ms: 0.0, skip_ms: 0.0 });
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    for mut e in encoders { e.wait().unwrap(); }
    t_enc += t3.elapsed().as_secs_f64() * 1e3;
    let _ = st().blocking();
    json!({ "preroll_ms": t_skip - t_before, "busy_ms": busy.elapsed().as_secs_f64() * 1e3, "cpu_ms": cpu_ms() - cpu0, "guard": guard.map(|g| g.seen).unwrap_or_default(), "notes": *NOTES.lock().unwrap(), "webgpu_ms": st().gpu.as_ref().map(|g| g.ms).unwrap_or(0.0), "unsupported": st().unsup, "check_ms": st().check.ms, "drawn": drawn, "script_ms": t_script, "resolve_ms": st().resolve_ms - resolve0, "paint_ms": t_paint, "encode_ms": t_enc, "canvas_ms": st().canvas_ms, "media_ms": st().media_ms,
        "held_frames": held, "left_frames": sheets.map_or(0, |s| s.away), "part_frames": part_frames, "part_share": if part_frames > 0 { part_pixels / part_frames as f64 } else { 0.0 }, "part_bad": part_bad, "still_frames": still_frames, "still_built": still_built, "still_share": if all_cmds > 0 { still_cmds as f64 / all_cmds as f64 } else { 0.0 } })
}
