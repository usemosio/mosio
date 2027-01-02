use super::{Reorder, RunWork, Sched, blend, capture_frames, mnext_workers, run_slices, scene_worker_mb, scene_workers};
use std::sync::Arc;

#[test]
fn slices_cut_the_body_every_len_frames_and_carry_the_edges() {
    // head 0..15, body 15..435, tail 435..450
    assert_eq!(run_slices(15, 435, 450, 120), vec![(0, 135), (135, 255), (255, 375), (375, 450)]);
    // a body of one slice is the whole run, as before slicing
    assert_eq!(run_slices(0, 100, 100, 120), vec![(0, 100)]);
    assert_eq!(run_slices(0, 240, 240, 120), vec![(0, 120), (120, 240)]);
    let s = run_slices(0, 450, 450, 120);
    assert_eq!(s.first().map(|x| x.0), Some(0));
    assert!(s.windows(2).all(|w| w[0].1 == w[1].0));
    assert_eq!(s.last().map(|x| x.1), Some(450));
}

#[test]
fn a_slice_is_one_gop_whatever_the_worker_count() {
    let out = std::collections::BTreeMap::new();
    for fps in [24, 30, 60] {
        let p = crate::encode::OutputPreset::from_project(&out, "default", fps).unwrap();
        assert_eq!(super::slice_frames(&p, fps), p.gop_frames);
    }
}

fn sched(runs: &[usize], max_pages: usize) -> Sched {
    let mut s = Sched { max_pages, ..Default::default() };
    for (i, &n) in runs.iter().enumerate() {
        s.runs.insert(
            i,
            RunWork {
                slices: vec![(0, 0); n],
                pieces: Vec::new(),
                taken: vec![false; n],
                outs: (0..n).map(|_| None).collect(),
                pages: 0,
                serial: false,
            },
        );
    }
    s
}

#[test]
fn one_page_renders_a_run_in_order_and_a_second_takes_the_middle() {
    let mut s = sched(&[4], 2);
    assert_eq!(s.pick(), Some((0, 0)));
    assert_eq!(s.pick(), Some((0, 2)), "the untaken stretch 1..=3 is split in half");
    assert_eq!(s.pick(), None, "a third page would exceed the cap");
    assert!(s.claim(0, 1) && s.claim(0, 3) && !s.claim(0, 2));
}

#[test]
fn unstarted_runs_come_before_splitting_and_a_left_run_is_picked_again() {
    let mut s = sched(&[3, 3], 1);
    assert_eq!(s.pick(), Some((0, 0)));
    assert_eq!(s.pick(), Some((1, 0)));
    assert_eq!(s.pick(), None);
    // the page of run 0 moves on without slice 1: the run is free for a page again
    s.leave(0);
    assert_eq!(s.pick(), Some((0, 1)));
}

fn solid(w: usize, h: usize, v: u8) -> Vec<u8> {
    vec![v; w * h * 4]
}

#[test]
fn crossfade_is_integer_and_symmetric_in_progress() {
    let (a, b) = (solid(2, 1, 0), solid(2, 1, 255));
    let first = blend("crossfade", &a, &b, 2, 0, 15);
    let last = blend("crossfade", &a, &b, 2, 14, 15);
    assert_eq!(first[0], 16); // 1/16 of the way
    assert_eq!(last[0], 239); // 15/16 of the way
    assert_eq!(blend("crossfade", &a, &b, 2, 7, 15), blend("crossfade", &a, &b, 2, 7, 15));
}

#[test]
fn wipe_and_push_move_left_to_right_over_the_span() {
    let (a, b) = (solid(8, 1, 10), solid(8, 1, 200));
    let w = blend("wipe-left", &a, &b, 8, 3, 7); // progress 4/8 -> right half shows b
    assert_eq!(w.chunks(4).map(|p| p[0]).collect::<Vec<_>>(), vec![10, 10, 10, 10, 200, 200, 200, 200]);
    let p = blend("push-left", &a, &b, 8, 3, 7);
    assert_eq!(p.chunks(4).map(|p| p[0]).collect::<Vec<_>>(), vec![10, 10, 10, 10, 200, 200, 200, 200]);
}

#[test]
fn a_piece_is_captured_as_slices_of_about_a_second_that_divide_it() {
    assert_eq!(capture_frames(60, 30), 30);
    assert_eq!(capture_frames(120, 60), 60);
    assert_eq!(capture_frames(60, 60), 60);
    assert_eq!(capture_frames(50, 30), 25);
    assert_eq!(capture_frames(45, 30), 15);
    assert_eq!(capture_frames(1, 30), 1);
    for (piece, fps) in [(60, 24), (48, 24), (7, 30), (60, 25), (100, 30)] {
        let c = capture_frames(piece, fps);
        assert!(piece.is_multiple_of(c), "{piece} {fps}");
        assert!(c <= fps.max(1) || c == piece, "{piece} {fps} {c}");
    }
}

fn spilled(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir).unwrap().filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|x| x == "png")).count()
}

fn png(f: u32) -> Arc<[u8]> {
    vec![f as u8; 4].into()
}

#[test]
fn reorder_passes_frames_on_in_order_whatever_order_they_arrive_in() {
    let dir = crate::lifecycle::TempDir::new("mosio-reorder-test-").unwrap();
    // 8 bytes in memory: two early frames, the rest spill to files
    let mut r = Reorder::new(10, 20, dir.path().join("piece"), 8);
    let mut out = Vec::new();
    // a second page captures 15..20 before the first page's 10..15
    for f in 15..20 {
        assert!(
            !r.put(f, png(f), |p| {
                out.push(p[0]);
                Ok(())
            })
            .unwrap()
        );
    }
    assert!(out.is_empty());
    assert_eq!(spilled(dir.path()), 3, "frames over the memory cap wait on disk");
    for f in 10..14 {
        assert!(
            !r.put(f, png(f), |p| {
                out.push(p[0]);
                Ok(())
            })
            .unwrap()
        );
    }
    // a retried slice sends frames again: those already passed on are dropped, waiting ones are replaced
    assert!(
        !r.put(12, png(12), |p| {
            out.push(p[0]);
            Ok(())
        })
        .unwrap()
    );
    assert!(
        !r.put(16, png(16), |p| {
            out.push(p[0]);
            Ok(())
        })
        .unwrap()
    );
    assert!(
        r.put(14, png(14), |p| {
            out.push(p[0]);
            Ok(())
        })
        .unwrap(),
        "the last frame completes the piece"
    );
    assert_eq!(out, (10..20).map(|f| f as u8).collect::<Vec<_>>());
    assert_eq!(spilled(dir.path()), 0, "spilled frames are removed once passed on");
}

#[test]
fn a_page_is_not_split_off_for_a_late_short_stretch_it_would_mostly_replay() {
    let slices = run_slices(0, 900, 900, 30);
    let n = slices.len();
    let mut s = Sched { max_pages: 4, ..Default::default() };
    s.runs.insert(
        0,
        RunWork { slices, pieces: Vec::new(), taken: vec![false; n], outs: (0..n).map(|_| None).collect(), pages: 0, serial: false },
    );
    assert_eq!(s.pick(), Some((0, 0)));
    // the middle of a long stretch is worth its replay (450 frames replayed, 450 captured)
    assert_eq!(s.pick(), Some((0, 15)));
    // the last three slices, right after one in progress at frame 780: 840 replayed for 60 captured
    let r = s.runs.get_mut(&0).unwrap();
    r.taken = (0..n).map(|k| k < 27).collect();
    r.pages = 2;
    assert_eq!(s.pick(), None);
    // early in the run the same three slices are worth a page (90 replayed, 60 captured)
    let r = s.runs.get_mut(&0).unwrap();
    r.taken = (0..n).map(|k| k == 0 || k >= 4).collect();
    assert_eq!(s.pick(), Some((0, 2)));
}

#[test]
fn a_long_body_is_cut_into_whole_gops_and_a_short_one_stays_whole() {
    use super::{chunk_cuts, run_slices_in};
    // off: never cut
    assert_eq!(chunk_cuts(12, 900, 60, 0), vec![(12, 900)]);
    // not clearly longer than a chunk: whole
    assert_eq!(chunk_cuts(0, 300, 60, 225), vec![(0, 300)]);
    // 900 frames in chunks of about 225: four chunks of whole GOPs that tile the body
    let c = chunk_cuts(12, 912, 60, 225);
    assert_eq!(c.len(), 4);
    assert!(c.windows(2).all(|w| w[0].1 == w[1].0));
    assert_eq!((c[0].0, c.last().unwrap().1), (12, 912));
    assert!(c.iter().take(c.len() - 1).all(|(a, b)| (b - a) % 60 == 0));
    // balanced: 1800 frames at the auto target is 8 chunks of 4 and 3 GOPs, never a runt
    let b = super::balanced_chunk(1800);
    let c = chunk_cuts(0, 1800, 60, b);
    assert_eq!(c.len(), 8);
    assert_eq!(c.iter().map(|(a, b)| b - a).collect::<Vec<_>>(), vec![240, 240, 240, 240, 240, 240, 180, 180]);
    assert_eq!(super::balanced_chunk(450), 225);
    assert_eq!(super::balanced_chunk(30000), 1500);
    // the first chunk carries the head edge, the last the tail; the middle ones only their frames
    assert_eq!(run_slices_in(12, 252, 930, 30, true, false).first(), Some(&(0, 42)));
    assert_eq!(run_slices_in(12, 252, 930, 30, true, false).last(), Some(&(222, 252)));
    assert_eq!(run_slices_in(252, 342, 930, 30, false, false), vec![(252, 282), (282, 312), (312, 342)]);
    assert_eq!(run_slices_in(792, 912, 930, 30, false, true).last(), Some(&(882, 930)));
}

#[test]
fn scene_workers_follow_cpus_and_memory() {
    let per = scene_worker_mb(1080, 1920);
    assert!((1000..1400).contains(&per), "about 1.2 GB at 1080x1920, got {per}");
    // 6 vCPU, 14 GB free: one worker per CPU but one, as many slices as there are units
    assert_eq!(scene_workers(None, 12, 6, Some(14_000), per).0, 5);
    assert_eq!(scene_workers(None, 3, 6, Some(14_000), per).0, 3, "never more workers than units");
    assert_eq!(scene_workers(None, 12, 8, Some(30_000), per).0, 7);
    assert_eq!(scene_workers(None, 12, 64, None, per).0, 8, "capped at 8 browsers");
    // a many-scene project (11 units) on 6 vCPU uses 5 workers, not (cpus+1)/3 = 2
    assert_eq!(scene_workers(None, 11, 6, Some(14_000), per).0, 5);
    // small machines keep one worker, and memory caps the CPU rule
    assert_eq!(scene_workers(None, 12, 2, Some(14_000), per).0, 1);
    assert_eq!(scene_workers(None, 12, 6, Some(3_000), per).0, 1);
    let (n, why) = scene_workers(None, 12, 6, Some(4_500), per);
    assert_eq!(n, 2, "{why}");
    // 4K frames are four times the pixels: fewer fit
    assert!(scene_worker_mb(2160, 3840) > 2 * per);
    // an explicit request wins over CPUs and memory, not over the units
    assert_eq!(scene_workers(Some(6), 12, 2, Some(1_000), per).0, 6);
    assert_eq!(scene_workers(Some(6), 2, 6, Some(14_000), per).0, 2);
}

#[test]
fn mnext_gets_a_worker_for_each_cpu_that_has_the_memory() {
    let full = (1920, 1080);
    assert_eq!(mnext_workers(120, 4, Some(13_000), full), 4);
    // a machine with 8 CPUs and 8 GB, where as many browsers would not fit
    assert_eq!(mnext_workers(120, 8, Some(7_600), full), 8);
    assert_eq!(scene_workers(None, 120, 8, Some(7_600), scene_worker_mb(1920, 1080)).0, 5);
    assert_eq!(mnext_workers(120, 64, None, full), 8);
    assert_eq!(mnext_workers(120, 8, Some(3_000), full), 2);
    assert_eq!(mnext_workers(120, 8, Some(500), full), 1);
    assert_eq!(mnext_workers(3, 8, Some(30_000), full), 3, "never more workers than units");
    assert_eq!(mnext_workers(0, 8, None, full), 1);
    assert!(mnext_workers(120, 8, Some(9_000), (3840, 2160)) < 8);
}

#[test]
fn master_captures_jpeg_95_for_every_scene() {
    let master = crate::cli::MASTER_CAPTURE;
    assert_eq!(master, "jpeg:95");
    // no scene content changes it: flat or photographic, the capture is the requested one
    assert_eq!(super::capture_of(master, false).0, "jpeg:95");
    // only an explicit png (lossless) is png, and a transparent background cannot be JPEG
    assert_eq!(super::capture_of("png", false).0, "png");
    assert_eq!(super::capture_of(master, true).0, "png");
}

/// The cache key of every scene of the project in `d` (what `plan` keys each scene run on).
fn scene_keys(d: &std::path::Path) -> Vec<String> {
    let env = crate::render::Env {
        chrome: Default::default(),
        chrome_version: "c".into(),
        lib_dir: Default::default(),
        fingerprint: "f".into(),
        ffmpeg_build_id: "x".into(),
        extra_flags: vec![],
        renders: Default::default(),
        render_keys: Default::default(),
        lock: Default::default(),
        gpu_pick: None,
        raster: Default::default(),
    };
    let p = crate::project::Project::load(d).unwrap();
    let preset = crate::encode::OutputPreset::from_project(&p.output, "default", p.fps_int()).unwrap();
    (0..p.scenes.len())
        .map(|i| {
            let deps = crate::compile::scene_deps(&p, d, &p.scenes[i]).unwrap();
            super::h(&super::scene_key_inputs(&p, d, i, &deps, &env, &preset, "png").unwrap())
        })
        .collect()
}

/// A file a scene loads only indirectly (a stylesheet its stylesheet imports, an image and a font that stylesheet names)
/// is part of that scene's key: changing it re-renders the scene, and only it. An opaque scene (a computed fetch, no read
/// gate) is keyed on every project file, declared or not, so a file it fetches at run time cannot leave a stale segment.
#[test]
fn a_changed_file_a_scene_loads_re_renders_that_scene_only() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    for sub in ["scenes", "shared", "assets", "data"] {
        std::fs::create_dir_all(d.join(sub)).unwrap();
    }
    let w = |f: &str, s: &[u8]| std::fs::write(d.join(f), s).unwrap();
    w(
        "mosio.json",
        br#"{"mosio":0,"name":"t","width":64,"height":64,"fps":30,
            "shared":["shared/base.css","shared/deep.css"],"assets":["assets/bg.png","assets/brand.woff2"],
            "scenes":[{"id":"a","src":"scenes/a.html","frames":30},{"id":"b","src":"scenes/b.html","frames":30},
                      {"id":"c","src":"scenes/c.html","frames":30}],
            "transitions":[{"from":"a","to":"b","kind":"crossfade","frames":6}]}"#,
    );
    w("scenes/a.html", br#"<link rel="stylesheet" href="/shared/base.css"><h1>A</h1>"#);
    w("scenes/b.html", b"<h1>B</h1>");
    // opaque: the URL is computed, so the scan cannot list what it reads
    w("scenes/c.html", br#"<script>const url = '/data/' + 'x' + '.json'; fetch(url);</script>"#);
    w("shared/base.css", br#"@import url("deep.css"); h1 { color: red }"#);
    w(
        "shared/deep.css",
        br#"@font-face { font-family: B; src: url("../assets/brand.woff2") } body { background: url("../assets/bg.png") }"#,
    );
    w("assets/bg.png", b"png-1");
    w("assets/brand.woff2", b"font-1");
    w("data/x.json", b"{\"v\":1}");
    let k0 = scene_keys(d);

    w(
        "shared/deep.css",
        br#"@font-face { font-family: B; src: url("../assets/brand.woff2") } body { background: url("../assets/bg.png"); color: blue }"#,
    );
    let k1 = scene_keys(d);
    assert_ne!(k1[0], k0[0], "a stylesheet the scene's stylesheet imports changed: the scene re-renders");
    assert_eq!(k1[1], k0[1], "the scene that does not load it keeps its key");

    w("assets/bg.png", b"png-2");
    let k2 = scene_keys(d);
    assert_ne!(k2[0], k1[0], "an image named by an imported stylesheet changed");
    assert_eq!(k2[1], k1[1]);

    w("assets/brand.woff2", b"font-2");
    let k3 = scene_keys(d);
    assert_ne!(k3[0], k2[0], "a font named by an imported stylesheet changed");
    assert_eq!(k3[1], k2[1]);

    w("data/x.json", b"{\"v\":2}");
    let k4 = scene_keys(d);
    assert_ne!(k4[2], k3[2], "an undeclared file an opaque scene may fetch changed: that scene re-renders");
    assert_eq!((&k4[0], &k4[1]), (&k3[0], &k3[1]), "scenes with a read gate do not depend on it");
}
