//! The frame loop: draws the frames of a range, as little of each as has changed, and hands them to the encoder.
use crate::page::st;
use crate::report::NOTES;
use crate::scripts::run;
use crate::machine::cpu_ms;
use crate::workers::{HISTORY, TIMED, pieces, straight};
use crate::{fold, guard, light_x264, still, yuv};
use anyrender::ImageRenderer;
use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Instant;

pub fn uji(k: &str) -> bool { std::env::var_os(k).is_some() }

/// Copies the pixels of a picture `w` wide that are in one of `rects`, each once.
fn copy_parts(from: &[u8], to: &mut [u8], w: usize, rects: &[kurbo::Rect]) {
    let h = to.len() / 4 / w;
    let r: Vec<_> = rects.iter().map(|r| ((r.x0.floor().max(0.0) as usize).min(w), (r.x1.ceil().max(0.0) as usize).min(w), (r.y0.floor().max(0.0) as usize).min(h), (r.y1.ceil().max(0.0) as usize).min(h))).filter(|r| r.0 < r.1 && r.2 < r.3).collect();
    let mut cuts: Vec<usize> = r.iter().flat_map(|r| [r.2, r.3]).collect();
    cuts.sort_unstable(); cuts.dedup();
    for c in cuts.windows(2) {
        let mut spans: Vec<(usize, usize)> = r.iter().filter(|r| r.2 <= c[0] && r.3 >= c[1]).map(|r| (r.0, r.1)).collect();
        spans.sort_unstable();
        let mut joined: Vec<(usize, usize)> = vec![];
        for s in spans { match joined.last_mut() { Some(l) if s.0 <= l.1 => l.1 = l.1.max(s.1), _ => joined.push(s) } }
        for y in c[0]..c[1] { for s in &joined { let a = (y * w + s.0) * 4..(y * w + s.1) * 4; to[a.clone()].copy_from_slice(&from[a]); } }
    }
}

/// What takes the frames of a piece: a process of FFmpeg, or the encoder of this one (src/h264.rs).
enum Enc { Child(std::process::Child), Own { e: Box<crate::h264::Encoder>, bits: Vec<u8>, to: String, fps: u32 } }
impl Enc {
    fn put(&mut self, frame: &[u8], other: Option<&[kurbo::Rect]>) { match self { Enc::Child(c) => c.stdin.as_mut().unwrap().write_all(frame).unwrap(), Enc::Own { e, bits, .. } => e.frame(frame, other, bits) } }
    /// No more frames come. What is given back may still be writing.
    fn end(self) -> Option<std::process::Child> { match self { Enc::Child(mut c) => { drop(c.stdin.take()); Some(c) }, Enc::Own { e, bits, to, fps } => {
        // a piece, which is joined to others later (src/join.rs), or all there is
        if to.contains(".seg") { std::fs::write(to, bits).unwrap(); } else { crate::h264::film(&[bits], e.w, e.h, fps, &to).unwrap(); }
        None
    } } }
    fn stop(self) { if let Enc::Child(mut c) = self { let _ = c.kill(); let _ = c.wait(); } }
}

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
    fn frame(&mut self, over_still: bool, over: Option<(&[kurbo::Rect], usize)>, buf: &mut [u8], f: impl FnOnce(&mut anyrender_skia::SkiaScenePainter<'_>)) {
        match self {
            Target::Cpu(r, still) => if over_still { match over { Some((o, w)) => copy_parts(still, buf, w, o), None => buf.copy_from_slice(still) } r.render_over(f, buf) } else { r.render(f, buf) },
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

/// How far a range is, for who may want to cut it short: the next frame, what the last one took from its scripts to the
/// encoder, and what of that a worker that only goes through it spends too.
pub(crate) struct Step { pub at: u32, pub frame_ms: f64, pub skip_ms: f64 }

/// Renders the frames lo..hi of every range `ranges` hands out, later ones after earlier ones, and encodes each range
/// with a file into that file. Seeks straight to `lo`: a page's state is a function of its frame. `cut` is asked after
/// every frame whether the range is to end earlier than was said. `Null` when this process shares the video with workers
/// it started and the pieces do not fit together: then all of it is drawn again.
pub(crate) fn frames_range(scope: &mut v8::HandleScope, ranges: &mut dyn FnMut() -> Option<(u32, u32, Option<String>)>, cut: &mut dyn FnMut(Step) -> Option<u32>, w: u32, h: u32, fps: u32, enc_args: &(String, String)) -> Value {
    let scale = st().scale;
    // the size drawn at: even, as the encoder wants
    let (rw, rh) = if scale == 1.0 { (w, h) } else { ((((w as f64 * scale) as u32 + 1) & !1).max(2), (((h as f64 * scale) as u32 + 1) & !1).max(2)) };
    let mut target = Target::new(rw, rh);
    let mut buf = vec![0u8; (rw * rh * 4) as usize];
    // the frame as the encoder takes it (src/yuv.rs), and where `buf` has changed since it was made (`None`: anywhere)
    let direct = (rw, rh) == (w, h);
    let (mut planes, mut stale): (Vec<u8>, Option<Vec<kurbo::Rect>>) = (vec![], None);
    // MNEXT_EDGES=H:T:dir (set by `mnext project`): frames before H and from T on are not encoded but kept as they
    // were drawn, one file each in dir, for the transition they are blended in.
    let edges: Option<(u32, u32, String)> = std::env::var("MNEXT_EDGES").ok().and_then(|e| { let mut p = e.splitn(3, ':'); Some((p.next()?.parse().ok()?, p.next()?.parse().ok()?, p.next()?.to_string())) });
    let own_encoder = direct && crate::h264::wanted();
    let encoder = |out: &str| {
        if own_encoder {
            let e = crate::h264::Encoder::new(w as usize, h as usize, enc_args.1.parse().unwrap_or(28), 0);
            let mut bits = Vec::with_capacity(4 << 20);
            e.head(fps, &mut bits);
            return Enc::Own { e: Box::new(e), bits, to: out.to_string(), fps };
        }
        Enc::Child(Command::new(std::env::var("FFMPEG").unwrap_or("ffmpeg".into()))
            .args(yuv::input_args((rw as u64, rh as u64), (w as u64, h as u64), fps))
            .args(if std::env::var("MNEXT_ENC").is_ok_and(|e| e == "nvenc") {
                // constant quality, eight steps above x264's crf for about the same picture
                let cq = (enc_args.1.parse::<f32>().unwrap_or(18.0) + 8.0).min(51.0).to_string();
                vec!["-c:v".to_string(), "h264_nvenc".into(), "-preset".into(), if matches!(enc_args.0.as_str(), "ultrafast" | "superfast" | "veryfast") { "p1" } else { "p4" }.into(), "-rc".into(), "vbr".into(), "-cq".into(), cq, "-b:v".into(), "0".into(), "-g".into(), (2 * fps).to_string()]
            } else {
                vec!["-c:v".to_string(), "libx264".into(), "-preset".into(), enc_args.0.clone(), "-crf".into(), enc_args.1.clone(), "-threads".into(), "2".into(), "-g".into(), (2 * fps).to_string()].into_iter().chain(light_x264(&enc_args.0)).collect::<Vec<_>>()
            })
            .args(["-color_primaries", "bt709", "-color_trc", "bt709", "-colorspace", "bt709", out])
            .stdin(Stdio::piped()).spawn().unwrap())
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
    // where `buf` can differ from the kept layer (`None`: anywhere)
    let mut over: Option<Vec<kurbo::Rect>> = None;
    let (mut side, mut check, mut part_frames, mut part_pixels, mut part_bad) = (vec![], vec![], 0u32, 0.0, 0u32);
    let (mut check2, mut part_bad2): (Vec<u8>, u32) = (vec![], 0);
    let (mut t_script, mut t_paint, mut t_enc, mut drawn) = (0.0, 0.0, 0.0, 0u32);
    let args: Vec<String> = std::env::args().collect();
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let mut guard = arg("--guard").map(|d| guard::Guard::open(std::path::Path::new(&d), arg("--guard-min").and_then(|v| v.parse().ok()).unwrap_or(0.97), arg("--guard-min-part").and_then(|v| v.parse().ok()).unwrap_or(0.8)))
        .and_then(|g| g.map_err(|e| st().unsup.push(format!("guard: {e}"))).ok());
    let resolve0 = st().resolve_ms;
    let (busy, cpu0) = (Instant::now(), cpu_ms());
    // how many frames the page has been through, and the encoders that may still be writing
    let (mut done, mut encoders): (u32, std::collections::VecDeque<std::process::Child>) = (0, Default::default());
    let mut t_skip = 0.0;
    let frames: u32 = arg("--frames").map(|v| v.parse().unwrap()).unwrap_or(60);
    // (there may be no table yet: a range that is cut short starts one)
    let seams = || pieces().filter(|p| p.look);
    // draws frame `f` into `buf`; `first`: it comes after a jump. Says what its scripts took.
    let mut draw = |scope: &mut v8::HandleScope, f: u32, first: bool, buf: &mut Vec<u8>, stale: &mut Option<Vec<kurbo::Rect>>| -> f64 {
        let t0 = Instant::now();
        let ops = run(scope, &format!("__frame({f},{fps})"), "frame");
        let st = st();
        st.apply(&ops);
        st.step(f as f64 / fps as f64);
            st.animate(f, fps);
        st.show_canvases();
        let script_ms = t0.elapsed().as_secs_f64() * 1e3;
        t_script += script_ms;
        if st.dirty || st.redraw || first {
            st.inspect();
            st.redraw = false;
            let t2 = Instant::now();
            if !st.layers {
                *stale = None;
                over = None;
                target.frame(false, None, buf, |scene| blitz_paint::paint_scene(scene, &mut st.doc, scale, rw, rh, 0, 0));
            } else {
                use anyrender::recording::RenderCommand as C;
                let mut rec = anyrender::Scene::new();
                blitz_paint::paint_scene(&mut rec, &mut st.doc, scale, rw, rh, 0, 0);
                let mut cmds = std::mem::take(&mut rec.commands);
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
                    over = None;
                } else if steady > still_len {
                    let more = part(&cmds, still_len, steady);
                    target.still(false, |p| p.replay_bounded(&more));
                    still_len = steady;
                    still_built += 1;
                    over = None;
                }
                all_cmds += cmds.len();
                // only the rectangles that can have changed, on the last frame's pixels (src/still.rs)
                let plan = match &mut target { Target::Cpu(r, _) if drawn > 0 && how != "0" => still::plan(r, &prev, &cmds, rw, rh, still_len), _ => None };
                if std::env::var("UJI_PLAN").is_ok() {
                    let name = |c: &C| match c { C::Fill(f) => format!("fill {:?} {}", kurbo::Shape::bounding_box(&f.shape), match f.brush { anyrender::Paint::Solid(_) => "solid", anyrender::Paint::Gradient(_) => "gradient", anyrender::Paint::Image(_) => "image", _ => "other" }), C::PushLayer(l) => format!("layer blend {:?} a {} filter {} back {}", l.blend, l.alpha, l.filter.is_some(), l.backdrop_filter.is_some()), C::PushClipLayer(_) => "clip".into(), C::PopLayer => "pop".into(), C::Stroke(_) => "stroke".into(), C::GlyphRun(_) => "glyphs".into(), C::BoxShadow(_) => "shadow".into(), _ => "?".into() };
                    eprintln!("uji-plan {f} same {same} of {} still {still_len} less {:?} rects {:?}", cmds.len(), plan.as_ref().map(|p| p.less), plan.as_ref().map(|p| p.rects.clone()));
                    if f % 10 == 5 { let mut d = 0; for (i, c) in cmds.iter().enumerate() { if matches!(c, C::PopLayer) { d -= 1; } if d < 3 && i >= still_len { eprintln!("   {}{i} {}{}", "  ".repeat(d), name(c), if prev.get(i) == Some(c) { "" } else { " *" }); } if matches!(c, C::PushLayer(_) | C::PushClipLayer(_)) { d += 1; } } }
                }
                *stale = stale.take().zip(plan.as_ref()).map(|(mut s, p)| { s.extend_from_slice(&p.rects); s });
                let drawn_in = plan.as_ref().and_then(|p| p.bounds.iter().map(|b| b.map(|b| b.inflate(2.0, 2.0))).collect::<Option<Vec<_>>>());
                if let (Some(plan), Target::Cpu(r, kept)) = (plan.filter(|p| p.less), &mut target) {
                    still::draw(r, &plan, &cmds, tol, rw, (still_len > 0).then_some(&kept[..]), &mut side, buf);
                    part_frames += 1;
                    if let Some(o) = over.as_mut() { o.extend_from_slice(&plan.rects); }
                    part_pixels += plan.rects.iter().map(|r| r.area()).sum::<f64>() / (rw * rh) as f64;
                    if how == "check" {
                        check.resize(buf.len(), 0);
                        let all = anyrender::Scene { tolerance: tol, commands: cmds };
                        anyrender::ImageRenderer::render(r, |p| p.replay_bounded(&all), &mut check[..]);
                        cmds = all.commands;
                        if check[..] != buf[..] {
                            part_bad += 1;
                            let at: Vec<usize> = (0..buf.len() / 4).filter(|i| buf[i * 4..i * 4 + 4] != check[i * 4..i * 4 + 4]).collect();
                            let (xs, ys): (Vec<usize>, Vec<usize>) = at.iter().map(|i| (i % rw as usize, i / rw as usize)).unzip();
                            eprintln!("mnext: still check: frame {f}: {} pixels differ in {:?}..{:?} x {:?}..{:?}; drawn {:?}", at.len(), xs.iter().min(), xs.iter().max(), ys.iter().min(), ys.iter().max(), plan.rects);
                            buf.copy_from_slice(&check);
                        }
                    }
                } else if still_len > 0 {
                    let tail = part(&cmds, still_len, cmds.len());
                    target.frame(true, over.as_deref().filter(|_| uji("UJI_OVER")).map(|o| (o, rw as usize)), buf, |p| p.replay_bounded(&tail));
                    over = drawn_in;
                    still_frames += 1; still_cmds += still_len;
                } else {
                    let all = anyrender::Scene { tolerance: rec.tolerance, commands: cmds };
                    target.frame(false, None, buf, |p| p.replay_bounded(&all));
                    over = None;
                    cmds = all.commands;
                }
                prev = cmds; prev_same = same;
                }
            }
            t_paint += t2.elapsed().as_secs_f64() * 1e3;
            drawn += 1;
        }
        if uji("UJI_HASH") { let mut h = 0u64; for c in buf.chunks_exact(8) { h = (h.rotate_left(5) ^ u64::from_le_bytes(c.try_into().unwrap())).wrapping_mul(0x517cc1b727220a95); } eprintln!("uji-h {} {f} {first} {h:016x}", std::process::id()); }
        script_ms
    };
    #[allow(unused_mut)]
    let mut next = if cfg!(unix) && crate::workers::shared() { None } else { ranges() };
    #[cfg(unix)]
    if let Some(sh) = crate::workers::share() {
        struct Own { w: u32, hi: u32, out: String, enc: Option<Enc>, seen: Option<u32> }
        // a page without WebGL goes through all of its scripts in order, so it cannot go back
        let (on, seams) = (st().driver.is_none(), pieces().filter(|p| p.look));
        let (mut own, mut last): (Option<Own>, Option<u32>) = (None, None);
        // where to go on: the frame after the last one, at the start where this worker is told to
        let (mut at, seg) = crate::workers::PLACE.get().map(|p| (p.0, p.1.clone())).unwrap();
        let (mut looked, mut place): (bool, Option<usize>) = (true, None);
        let edge = |f: u32| edges.as_ref().is_some_and(|e| f < e.0 || f >= e.1);
        loop {
            if sh.stopped() || seams.as_ref().is_some_and(|p| p.bad()) {
                if let Some(e) = own.take().and_then(|o| o.enc) { e.stop(); }
                for mut e in encoders.drain(..) { let _ = e.kill(); let _ = e.wait(); }
                unsafe { libc::_exit(7) }
            }
            let t3 = Instant::now();
            if let Some(o) = own.as_mut() {
                while o.w < o.hi && sh.fetch(o.w, |p| o.enc.get_or_insert_with(|| encoder(&o.out)).put(p, None)) { o.w += 1; }
                if o.w == o.hi {
                    encoders.extend(own.take().unwrap().enc.and_then(Enc::end));
                    while encoders.len() > 1 { encoders.pop_front().unwrap().wait().unwrap(); }
                }
            }
            t_enc += t3.elapsed().as_secs_f64() * 1e3;
            // the frame it comes to, if that is in a piece somebody has begun; else a new piece; else somebody else's frames
            let (mut f, mut retire) = (None, false);
            if own.is_none() {
                let i = sh.take(at, on, last.is_some());
                retire = i.is_err();
                if let Ok(Some(i)) = i {
                    let (lo, hi) = sh.range(i);
                    own = Some(Own { w: lo, hi, out: format!("{seg}{i}.mp4"), enc: None, seen: None });
                    crate::workers::stamp(&format!("piece {lo}"));
                    at = if on { at } else { lo };
                    if sh.claim(lo) { f = Some(lo); }
                }
            }
            if f.is_none() && own.as_ref().is_some_and(|o| o.w == at) && sh.claim(at) { f = Some(at); }
            // whoever is before frames nobody has begun goes on with them: no one else comes to them
            let going = last.is_some_and(|l| l + 1 == at) && at < sh.frames && at % sh.len != 0;
            if f.is_none() {
                // (what is not this worker's next frame to encode needs a place to wait at)
                if place.is_none() { place = sh.place(at); }
                if place.is_some() {
                    if going && sh.claim(at) { f = Some(at); }
                    else {
                        f = sh.help(if on || last.is_some() { at } else { 0 }, crate::workers::SPLIT).filter(|f| sh.claim(*f));
                        if let Some(f) = f { crate::workers::stamp(&format!("piece ~{f}")); }
                    }
                }
            }
            // where the next frame is another one's that jumped to it, both have to see the same
            if let (Some(p), Some(l)) = (&seams, last) {
                if f != Some(l + 1) && l + 1 < sh.frames && !looked {
                    draw(scope, l + 1, false, &mut buf, &mut stale);
                    p.seam(l + 1, false, &buf);
                    looked = true;
                }
            }
            let Some(f) = f else {
                if going && sh.is_free(at) { std::thread::sleep(std::time::Duration::from_micros(300)); continue; }
                if own.is_none() && !sh.left() { break; }
                // what is left is behind: a copy that has not drawn yet is made for it (src/main.rs)
                if own.is_none() && !on && last.is_some() && (retire || sh.help(0, crate::workers::FRESH).is_some()) { crate::workers::RETIRED.store(true, std::sync::atomic::Ordering::SeqCst); break; }
                std::thread::sleep(std::time::Duration::from_micros(300));
                continue;
            };
            if std::env::var("UJI_DIE").is_ok_and(|v| v == f.to_string()) { unsafe { libc::abort() } }
            let jumped = last.is_none_or(|l| l + 1 != f);
            if on && jumped { for g in at..f { let ops = run(scope, &format!("__frame({g},{fps})"), "frame"); st().apply(&ops); } }
            // something that starts at this very frame is only seen by a page that was just before it
            if !on && jumped && f > 0 && !uji("UJI_COLD") { let ops = run(scope, &format!("__frame({},{fps})", f - 1), "frame"); st().apply(&ops); }
            draw(scope, f, jumped, &mut buf, &mut stale);
            looked = false;
            if let (true, Some(p)) = (jumped, &seams) { if f > 0 { p.seam(f, true, &buf); } }
            (last, at) = (Some(f), f + 1);
            let t3 = Instant::now();
            if edge(f) { std::fs::write(format!("{}/{f}.bgra", edges.as_ref().unwrap().2), &buf).unwrap(); sh.done(f); }
            else {
                match &stale { Some(rects) => yuv::update(&buf, rw as usize, rh as usize, rects, &mut planes), None => yuv::from_bgra(&buf, rw as usize, rh as usize, &mut planes) }
                let changed = stale.replace(vec![]);
                match own.as_mut().filter(|o| o.w == f) {
                    Some(o) => { let near = changed.as_deref().filter(|_| o.seen.is_some_and(|s| s + 1 == f)); o.enc.get_or_insert_with(|| encoder(&o.out)).put(&planes, near); o.seen = Some(f); sh.done(f); o.w += 1; }
                    None => sh.leave(f, place.take().unwrap(), &planes),
                }
            }
            t_enc += t3.elapsed().as_secs_f64() * 1e3;
        }
        next = None;
    }
    while let Some((lo, mut hi, out)) = next.take() {
    crate::workers::stamp(&format!("piece {lo}"));
    let t = Instant::now();
    let history = HISTORY.load(std::sync::atomic::Ordering::Relaxed);
    let jumped = lo != done;
    // The scripts of the frames between always run, in order: what a page keeps from one frame to the next (GSAP's
    // `svgOrigin`, a tween's first values) is then as with one worker. Style and layout are settled for them only where the
    // look depends on it, or when a script asks. WebGL and WebGPU pages still jump: their scripts are their drawing.
    let settle = straight() || history || TIMED.load(std::sync::atomic::Ordering::Relaxed) || blitz_dom::util::has_animations();
    if lo > done && (settle || (st().driver.is_none() && st().gpu.is_none())) {
        for f in done..lo {
            let ops = run(scope, &format!("__frame({f},{fps})"), "frame");
            let st = st();
            st.apply(&ops);
            if !settle { continue; }
            st.step(f as f64 / fps as f64);
            st.animate(f, fps);
            st.fresh();
            if history { st.check.layers(&mut st.doc); }
        }
    }
    t_skip += t.elapsed().as_secs_f64() * 1e3;
    done = hi;
    let mut enc: Option<Enc> = None;
    let mut f = lo;
    while f <= hi {
        let seams = seams();
        if f == hi {
            next = ranges();
            // the frame after the piece, to compare; not where this worker goes on with it
            if seams.is_none() || f >= frames || next.as_ref().is_some_and(|n| n.0 == hi) { break; }
            done = hi + 1;
        }
        if seams.as_ref().is_some_and(|p| p.bad()) {
            // what the workers make is thrown away (see where they are started)
            if let Some(e) = enc.take() { e.stop(); }
            for mut e in encoders.drain(..) { let _ = e.kill(); let _ = e.wait(); }
            if arg("--range").is_none() { return Value::Null; }
            unsafe { libc::_exit(7) }
        }
        let (t0, resolved) = (Instant::now(), st().resolve_ms);
        let script_ms = draw(scope, f, f == lo, &mut buf, &mut stale);
        let st = st();
        if let Some(p) = seams.as_ref().filter(|_| f == hi || f == lo && jumped) { p.seam(f, f == lo && jumped, &buf); }
        if f == hi { break; }
        if let Some(g) = guard.as_mut() { if let Err(e) = g.frame(f, &buf, w, h) { st.unsup.push(e); } }
        let t3 = Instant::now();
        if let Some((_, _, dir)) = edges.as_ref().filter(|e| f < e.0 || f >= e.1) { std::fs::write(format!("{dir}/{f}.bgra"), &buf).unwrap(); }
        else if let Some(out) = out.as_deref() {
            if direct {
                match &stale { Some(rects) => yuv::update(&buf, rw as usize, rh as usize, rects, &mut planes), None => yuv::from_bgra(&buf, rw as usize, rh as usize, &mut planes) }
                if how == "check" {
                    yuv::from_bgra(&buf, rw as usize, rh as usize, &mut check2);
                    if check2 != planes { part_bad2 += 1; eprintln!("mnext: still check: frame {f}: the converted frame differs; changed {stale:?}"); planes.copy_from_slice(&check2); }
                }
                stale = Some(vec![]);
            }
            enc.get_or_insert_with(|| encoder(out)).put(if direct { &planes } else { &buf }, None);
        }
        t_enc += t3.elapsed().as_secs_f64() * 1e3;
        f += 1;
        // a page with WebGL or WebGPU jumps over the frames before a range (see above)
        let skip_ms = if settle { script_ms + st.resolve_ms - resolved } else if st.driver.is_none() && st.gpu.is_none() { script_ms } else { 0.0 };
        if f < hi { if let Some(end) = cut(Step { at: f, frame_ms: t0.elapsed().as_secs_f64() * 1e3, skip_ms }) { hi = end.clamp(f, hi); done = hi; } }
    }
    // this range's encoder finishes while the next range is drawn
    let t3 = Instant::now();
    encoders.extend(enc.and_then(Enc::end));
    while encoders.len() > 1 { encoders.pop_front().unwrap().wait().unwrap(); }
    t_enc += t3.elapsed().as_secs_f64() * 1e3;
    }
    crate::workers::stamp("drawn all");
    let t3 = Instant::now();
    for mut e in encoders { e.wait().unwrap(); }
    crate::workers::stamp("encoded all");
    t_enc += t3.elapsed().as_secs_f64() * 1e3;
    let _ = st().blocking();
    if std::env::var("UJI_DBG").is_ok() { let mut v: Vec<_> = st().check.why.iter().collect(); v.sort_by_key(|x| std::cmp::Reverse(*x.1)); eprintln!("uji-why {:?}", &v[..v.len().min(30)]); }
    json!({ "preroll_ms": t_skip, "busy_ms": busy.elapsed().as_secs_f64() * 1e3, "cpu_ms": cpu_ms() - cpu0, "guard": guard.map(|g| g.seen).unwrap_or_default(), "notes": *NOTES.lock().unwrap(), "webgpu_ms": st().gpu.as_ref().map(|g| g.ms).unwrap_or(0.0), "unsupported": st().unsup, "check_ms": st().check.ms, "drawn": drawn, "script_ms": t_script, "resolve_ms": st().resolve_ms - resolve0, "paint_ms": t_paint, "encode_ms": t_enc, "canvas_ms": st().canvas_ms, "media_ms": st().media_ms,
        "held_frames": held, "part_frames": part_frames, "part_share": if part_frames > 0 { part_pixels / part_frames as f64 } else { 0.0 }, "part_bad": part_bad + part_bad2, "still_frames": still_frames, "still_built": still_built, "still_share": if all_cmds > 0 { still_cmds as f64 / all_cmds as f64 } else { 0.0 } })
}
