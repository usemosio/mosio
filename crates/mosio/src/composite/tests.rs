use super::*;

fn solid(w: u32, h: u32, c: [u8; 4]) -> Vec<u8> {
    (0..w * h).flat_map(|_| c).collect()
}

fn layer<'a>(rgba: &'a [u8], w: u32, h: u32, p: Placement) -> Layer<'a> {
    Layer { rgba, width: w, height: h, alpha: Alpha::Straight, placement: p, opacity: 1.0, reveal_from_x: None }
}

#[test]
fn full_frame_identity_is_exact() {
    let mut src: Vec<u8> = (0..16 * 4).map(|i| (i * 7 % 256) as u8).collect();
    for p in src.as_chunks_mut::<4>().0 {
        p[3] = 255;
    }
    let p = place(4, 4, 4, 4, None, "contain", None);
    assert_eq!(p.integer_offset, Some((0, 0)));
    let mut c = Canvas::new(4, 4, [0, 0, 0, 255]);
    c.over(&layer(&src, 4, 4, p));
    assert_eq!(c.to_rgba8(), src);
}

#[test]
fn straight_half_alpha_over_black_and_premultiplied_equivalent() {
    let straight = solid(2, 2, [200, 100, 50, 128]);
    let premul = solid(2, 2, [100, 50, 25, 128]);
    let p = place(2, 2, 2, 2, None, "contain", None);
    let mut a = Canvas::new(2, 2, [0, 0, 0, 255]);
    a.over(&layer(&straight, 2, 2, p));
    let mut b = Canvas::new(2, 2, [0, 0, 0, 255]);
    let mut l = layer(&premul, 2, 2, p);
    l.alpha = Alpha::Premultiplied;
    b.over(&l);
    let (ra, rb) = (a.to_rgba8(), b.to_rgba8());
    assert_eq!(ra[..4], [100, 50, 25, 255]);
    for (x, y) in ra.iter().zip(&rb) {
        assert!((*x as i32 - *y as i32).abs() <= 1);
    }
}

#[test]
fn contain_letterboxes_and_cover_crops() {
    // 4x2 source on a 4x4 canvas: contain -> rows 1..3 covered; cover -> everything covered
    let src = solid(4, 2, [255, 255, 255, 255]);
    let mut c = Canvas::new(4, 4, [0, 0, 0, 255]);
    c.over(&layer(&src, 4, 2, place(4, 4, 4, 2, None, "contain", None)));
    let o = c.to_rgba8();
    assert_eq!(o[0], 0, "top row is letterbox");
    assert_eq!(o[(4 + 1) * 4], 255);
    let mut c = Canvas::new(4, 4, [0, 0, 0, 255]);
    c.over(&layer(&src, 4, 2, place(4, 4, 4, 2, None, "cover", None)));
    assert!(c.to_rgba8().chunks(4).all(|p| p[0] == 255));
}

#[test]
fn rotation_90_maps_corners() {
    // 2x1 source, red left / blue right, rotated 90° clockwise on a 2x2 canvas, fit none
    let src = vec![255, 0, 0, 255, 0, 0, 255, 255];
    let t = Transform { x: 0.0, y: 0.0, scale: 1.0, rotation: 90.0 };
    let mut c = Canvas::new(2, 2, [0, 0, 0, 255]);
    c.over(&layer(&src, 2, 1, place(2, 2, 2, 1, None, "none", Some(&t))));
    let o = c.to_rgba8();
    // clockwise: left (red) goes to the top, right (blue) to the bottom
    assert!(o[0] > 100 || o[4] > 100, "top row red: {:?}", &o[..8]);
    assert!(o[8 + 2] > 100 || o[12 + 2] > 100, "bottom row blue: {:?}", &o[8..]);
}

#[test]
fn crop_selects_the_source_rect() {
    // 4x1 source: black,black,white,white; crop left 2 -> only white, fill the 2x1 canvas
    let src = vec![0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255];
    let crop = Crop { left: 2, top: 0, right: 0, bottom: 0 };
    let p = place(2, 1, 4, 1, Some(&crop), "fill", None);
    assert_eq!(p.integer_offset, Some((-2, 0)));
    let mut c = Canvas::new(2, 1, [0, 0, 0, 255]);
    c.over(&layer(&src, 4, 1, p));
    assert_eq!(c.to_rgba8(), vec![255; 8]);
}

#[test]
fn opacity_and_reveal() {
    let src = solid(4, 1, [255, 255, 255, 255]);
    let p = place(4, 1, 4, 1, None, "fill", None);
    let mut c = Canvas::new(4, 1, [0, 0, 0, 255]);
    let mut l = layer(&src, 4, 1, p);
    l.opacity = 0.5;
    l.reveal_from_x = Some(2.0);
    c.over(&l);
    let o = c.to_rgba8();
    assert_eq!(o.chunks(4).map(|p| p[0]).collect::<Vec<_>>(), vec![0, 0, 128, 128]);
}

/// xorshift: deterministic pseudo-random numbers without a dependency
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn f(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * (self.next() % 1_000_000) as f64 / 1_000_000.0
    }
    fn u(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn bits(c: &Canvas) -> Vec<u32> {
    c.px.iter().map(|v| v.to_bits()).collect()
}

#[test]
fn fast_path_equals_the_reference_bit_for_bit() {
    // 10k random layers (fit, crop, scale, rotation incl. 0/90/180, offsets, alpha modes, opacity, wipe,
    // integer placements, prescale) composited by the fast path and by the original kernel: identical f32 bits
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let fits = ["contain", "cover", "fill", "none"];
    let alphas = [Alpha::Straight, Alpha::Premultiplied, Alpha::Ignore];
    for case in 0..10_000 {
        let (cw, ch) = (1 + rng.u(41) as u32, 1 + rng.u(37) as u32);
        let (sw, sh) = (1 + rng.u(29) as u32, 1 + rng.u(23) as u32);
        let src: Vec<u8> = (0..sw * sh * 4).map(|_| rng.u(256) as u8).collect();
        let crop = (rng.u(3) == 0).then(|| Crop {
            left: rng.u(sw as u64) as u32,
            top: rng.u(sh as u64) as u32,
            right: rng.u(sw as u64) as u32,
            bottom: rng.u(sh as u64) as u32,
        });
        let rot = match rng.u(5) {
            0 => 0.0,
            1 => 90.0,
            2 => 180.0,
            3 => -270.0,
            _ => rng.f(-360.0, 360.0),
        };
        let t = Transform {
            x: rng.f(-20.0, 20.0).round() * if rng.u(2) == 0 { 1.0 } else { 0.37 },
            y: rng.f(-20.0, 20.0),
            scale: rng.f(0.2, 3.0),
            rotation: rot,
        };
        let t = if rng.u(4) == 0 { Transform { x: 0.0, y: 0.0, scale: 1.0, rotation: 0.0 } } else { t };
        let mut pl = place(cw, ch, sw, sh, crop.as_ref(), fits[rng.u(4) as usize], Some(&t));
        if rng.u(6) == 0 {
            pl = pl.prescaled(rng.f(0.5, 1.0));
        }
        let mut l = layer(&src, sw, sh, pl);
        l.alpha = alphas[rng.u(3) as usize];
        l.opacity = [1.0, 0.5, 0.0, rng.f(0.0, 1.2) as f32][rng.u(4) as usize];
        l.reveal_from_x = (rng.u(4) == 0).then(|| rng.f(-2.0, cw as f64 + 2.0));
        let bg = [rng.u(256) as u8, rng.u(256) as u8, rng.u(256) as u8, [0, 255, rng.u(256) as u8][rng.u(3) as usize]];
        let (mut a, mut b) = (Canvas::new(cw, ch, bg), Canvas::new(cw, ch, bg));
        // a second layer underneath so blending into non-trivial destinations is covered
        let under = solid(cw, ch, [rng.u(256) as u8, 7, 200, rng.u(256) as u8]);
        let ul = layer(&under, cw, ch, place(cw, ch, cw, ch, None, "none", None));
        a.over_reference(&ul);
        b.over(&ul);
        a.over_reference(&l);
        b.over(&l);
        assert!(bits(&a) == bits(&b), "case {case}: {cw}x{ch} src {sw}x{sh} rot {rot} placement {:?}", l.placement);
        // occlusion: if the layer covers the canvas, what was below does not matter
        if covers_canvas(&l, cw, ch) {
            let mut c = Canvas::new(cw, ch, [1, 2, 3, 4]);
            c.over_reference(&l);
            assert!(bits(&c) == bits(&a), "case {case}: covers_canvas but the result depends on the layers below");
        }
    }
}

#[test]
fn fused_compose_equals_the_reference_layer_by_layer() {
    // random stacks of 1..5 layers on random canvases (taller than one band): the fused band compositor must give
    // the same RGBA8 bytes as reset + over_reference per layer + to_rgba8, for any thread count
    let mut rng = Rng(0xC0FF_EE00_1234_5678);
    let fits = ["contain", "cover", "fill", "none"];
    let alphas = [Alpha::Straight, Alpha::Premultiplied, Alpha::Ignore];
    for case in 0..1500 {
        let (cw, ch) = (1 + rng.u(53) as u32, 1 + rng.u(71) as u32);
        let n = 1 + rng.u(5) as usize;
        let mut srcs = Vec::new();
        for _ in 0..n {
            let (sw, sh) = (1 + rng.u(40) as u32, 1 + rng.u(40) as u32);
            srcs.push((sw, sh, (0..sw * sh * 4).map(|_| rng.u(256) as u8).collect::<Vec<u8>>()));
        }
        let mut layers = Vec::new();
        for (sw, sh, src) in &srcs {
            let t = Transform {
                x: rng.f(-9.0, 9.0),
                y: rng.f(-9.0, 9.0),
                scale: rng.f(0.3, 2.5),
                rotation: [0.0, 90.0, rng.f(-180.0, 180.0)][rng.u(3) as usize],
            };
            let t = if rng.u(3) == 0 { Transform { x: 0.0, y: 0.0, scale: 1.0, rotation: 0.0 } } else { t };
            let mut l = layer(src, *sw, *sh, place(cw, ch, *sw, *sh, None, fits[rng.u(4) as usize], Some(&t)));
            l.alpha = alphas[rng.u(3) as usize];
            l.opacity = [1.0, 0.5, 0.0, rng.f(0.0, 1.2) as f32][rng.u(4) as usize];
            l.reveal_from_x = (rng.u(5) == 0).then(|| rng.f(-2.0, cw as f64 + 2.0));
            layers.push(l);
        }
        let bg = [rng.u(256) as u8, rng.u(256) as u8, rng.u(256) as u8, [0, 255, rng.u(256) as u8][rng.u(3) as usize]];
        let mut c = Canvas::new(cw, ch, bg);
        for l in &layers {
            c.over_reference(l);
        }
        let want = c.to_rgba8();
        set_threads(1 + rng.u(4) as usize);
        assert!(compose(cw, ch, bg, &layers) == want, "case {case}: {cw}x{ch}, {n} layers");
    }
    set_threads(0);
}

/// `cargo test --release -- --ignored compose_bench --nocapture`: a 1080x1920 hybrid stack (opaque footage, a
/// mostly transparent HTML page, a small 3D artefact, a caption overlay), timed per frame
#[test]
#[ignore]
fn compose_bench() {
    let (w, h) = (1080u32, 1920u32);
    let mut rng = Rng(7);
    let mut noise = |n: usize| -> Vec<u8> { (0..n).map(|_| rng.u(256) as u8).collect() };
    let cam = noise(1920 * 1080 * 4);
    let phone = noise(1080 * 1920 * 4);
    let mut html = noise(1080 * 1920 * 4);
    for (i, p) in html.chunks_mut(4).enumerate() {
        let y = i / 1080;
        p[3] = if (200..500).contains(&y) || (1500..1700).contains(&y) {
            255
        } else if y % 97 == 0 {
            128
        } else {
            0
        };
    }
    let mut cap = vec![0u8; 1080 * 1920 * 4];
    for p in cap.chunks_mut(4).skip(1080 * 1700).take(1080 * 120) {
        p.copy_from_slice(&[255, 255, 255, 200]);
    }
    let cube = noise(420 * 420 * 4);
    let full = |px: &'static [u8], a: Alpha| Layer {
        rgba: px,
        width: w,
        height: h,
        alpha: a,
        placement: place(w, h, w, h, None, "none", None),
        opacity: 1.0,
        reveal_from_x: None,
    };
    let leak = |v: Vec<u8>| -> &'static [u8] { Box::leak(v.into_boxed_slice()) };
    let (cam, phone, html, cap, cube) = (leak(cam), leak(phone), leak(html), leak(cap), leak(cube));
    let cam_l = Layer {
        rgba: cam,
        width: 1920,
        height: 1080,
        alpha: Alpha::Ignore,
        placement: place(w, h, 1920, 1080, None, "cover", None),
        opacity: 1.0,
        reveal_from_x: None,
    };
    let t = Transform { x: 0.0, y: 0.0, scale: 1.5, rotation: 0.0 };
    let cube_l = Layer {
        rgba: cube,
        width: 420,
        height: 420,
        alpha: Alpha::Straight,
        placement: place(w, h, 420, 420, None, "none", Some(&t)),
        opacity: 1.0,
        reveal_from_x: None,
    };
    let stacks: Vec<(&str, Vec<Layer>)> = vec![
        ("empty", vec![]),
        ("phone", vec![full(phone, Alpha::Ignore)]),
        ("html", vec![full(html, Alpha::Straight)]),
        ("cap", vec![full(cap, Alpha::Straight)]),
        (
            "cam",
            vec![Layer {
                rgba: cam,
                width: 1920,
                height: 1080,
                alpha: Alpha::Ignore,
                placement: place(w, h, 1920, 1080, None, "cover", None),
                opacity: 1.0,
                reveal_from_x: None,
            }],
        ),
        ("phone+html", vec![full(phone, Alpha::Ignore), full(html, Alpha::Straight)]),
        ("cam+html+cube+cap", vec![cam_l, full(html, Alpha::Straight), cube_l, full(cap, Alpha::Straight)]),
    ];
    for th in [1, 2] {
        set_threads(th);
        for (name, st) in &stacks {
            let _ = compose(w, h, [0, 0, 0, 255], st);
            let t0 = std::time::Instant::now();
            let n = 20;
            for _ in 0..n {
                std::hint::black_box(compose(w, h, [0, 0, 0, 255], std::hint::black_box(st)));
            }
            let hsum: u64 = compose(w, h, [0, 0, 0, 255], st).iter().map(|&b| b as u64).sum();
            eprintln!("BENCH threads={th} {name}: {:.1} ms/frame (sum {hsum})", t0.elapsed().as_secs_f64() * 1000.0 / n as f64);
        }
    }
    set_threads(0);
}

#[test]
fn thread_count_does_not_change_pixels() {
    let mut rng = Rng(42);
    let src: Vec<u8> = (0..64 * 48 * 4).map(|_| rng.u(256) as u8).collect();
    let t = Transform { x: 3.0, y: -2.0, scale: 1.3, rotation: 17.0 };
    let l = layer(&src, 64, 48, place(97, 61, 64, 48, None, "contain", Some(&t)));
    let mut out = Vec::new();
    for n in [1, 2, 4, 8] {
        set_threads(n);
        let mut c = Canvas::new(97, 61, [0, 0, 0, 255]);
        c.over(&l);
        out.push(bits(&c));
    }
    set_threads(0);
    assert!(out.windows(2).all(|w| w[0] == w[1]));
}

#[test]
fn colors() {
    assert_eq!(parse_color("#0b1626"), Some([11, 22, 38, 255]));
    assert_eq!(parse_color("transparent"), Some([0, 0, 0, 0]));
    assert_eq!(parse_color("red"), None);
}
