use super::*;

#[test]
fn raf_and_timers_in_scene_code_warn_about_replay_not_vendored_code() {
    let p = project();
    let run = |files: Vec<(String, String)>| {
        lint_scene(&p, &p.scenes[0], &files).into_iter().filter(|f| f.code == "W_REPLAY_FALLBACK").collect::<Vec<_>>()
    };
    let f =
        run(vec![("s.html".into(), "<html><body><script>\nrequestAnimationFrame(loop); setTimeout(a, 1);</script></body></html>".into())]);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].line, 2);
    assert!(f[0].fix.contains("__mosio.onSeek"));
    assert!(
        run(vec![("s.html".into(), "<html><body><script>document.title='x'; // setTimeout(a)</script></body></html>".into())]).is_empty()
    );
    assert!(run(vec![("s.html".into(), "<html></html>".into()), ("vendor/gsap.min.js".into(), "setTimeout(a,1)".into())]).is_empty());
}

#[test]
fn a_huge_box_without_will_change_warns() {
    let page = |css: &str| format!("<html><head><style>{css}</style></head><body></body></html>");
    let p = project();
    let run =
        |h: String| lint_scene(&p, &p.scenes[0], &[("s.html".into(), h)]).into_iter().filter(|f| f.code == "W_BIG_ANIMATED_LAYER").count();
    assert_eq!(run(page(".world{width:7100px;height:7600px}")), 1);
    assert_eq!(run(page("#camera{will-change:transform}.world{width:7100px}")), 0);
    assert_eq!(run(page(".a{width:1080px;height:1920px}")), 0);
}

#[test]
fn scenes_without_gsap_are_silent_and_results_are_stable() {
    assert!(codes("<html><body><div>static</div><script>document.body.dataset.x = 1;</script></body></html>").is_empty());
    let html =
        page(".sub{opacity:0}", BODY, &tl("tl.from(\".sub\", { opacity: 0, duration: 0.6, ease: \"none\", x: () => 1, repeat: -1 }, 0);"));
    assert_eq!(codes(&html), codes(&html));
}

fn seams(kinds: &[Option<&str>]) -> Project {
    let scenes: Vec<String> = (0..=kinds.len()).map(|i| format!(r#"{{"id":"s{i}","src":"s{i}.html","frames":90}}"#)).collect();
    let trs: Vec<String> = kinds
        .iter()
        .enumerate()
        .filter_map(|(i, k)| k.map(|k| format!(r#"{{"from":"s{i}","to":"s{}","kind":"{k}","frames":12}}"#, i + 1)))
        .collect();
    serde_json::from_str(&format!(
        r#"{{"mosio":0,"name":"t","width":1920,"height":1080,"fps":30,"scenes":[{}],"transitions":[{}]}}"#,
        scenes.join(","),
        trs.join(",")
    ))
    .unwrap()
}

fn same(kinds: &[Option<&str>]) -> Vec<Issue> {
    same_transition(&seams(kinds), &BTreeMap::new())
}

#[test]
fn same_transition_fires_on_one_family() {
    let f = same(&[Some("push-left"), Some("push-left"), Some("push-left"), Some("wipe-left")]);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].code, "W_MOTION_SAME_TRANSITION");
    assert!(f[0].message.contains("3 of 4") && f[0].message.contains("'slide'"), "{}", f[0].message);
    assert!(f[0].fix.contains("hard cut") && f[0].fix.contains("iris"));
    assert_eq!(same(&[Some("mosio.push-left"), Some("push-left"), Some("push-left")]).len(), 1);
    // 3 of 4 changes with one hard cut is still above 70 %
    assert_eq!(same(&[Some("wipe-left"), None, Some("wipe-left"), Some("wipe-left")]).len(), 1);
}

#[test]
fn same_transition_stays_quiet_for_variety_cuts_and_short_films() {
    assert!(same(&[Some("push-left"), Some("wipe-left"), Some("crossfade"), Some("push-left")]).is_empty());
    // hard cuts are the default, never a family
    assert!(same(&[None, None, None, None]).is_empty());
    // a plain dissolve is the neutral seam
    assert!(same(&[Some("crossfade"), Some("mosio.crossfade"), Some("crossfade")]).is_empty());
    assert!(same(&[Some("push-left"), None, None, None]).is_empty());
    // two of three is under the minimum count; a lone transition is fine
    assert!(same(&[Some("push-left"), Some("push-left"), None]).is_empty());
    assert!(same(&[Some("push-left"), Some("push-left")]).is_empty());
    // 3 of 5 is 60 %, under the share
    assert!(same(&[Some("push-left"), Some("push-left"), Some("push-left"), Some("wipe-left"), None]).is_empty());
}

#[test]
fn same_transition_reads_in_scene_exits_and_primitives() {
    let p = seams(&[None, None, None]);
    let slide = page("", BODY, &tl(r##"tl.to("body", { xPercent: -100, duration: 0.4, ease: "power2.in" }, 2.4);"##));
    let enter = page("", BODY, &tl(r##"tl.fromTo(".scene", { xPercent: 100 }, { xPercent: 0, duration: 0.4, ease: "power3.out" }, 0);"##));
    let sc = scan(&[("s.html".into(), slide)]);
    let h = scene_hints(&p.scenes[0], 30.0, &sc);
    assert_eq!(h.exit.as_deref(), Some("slide"));
    let sc = scan(&[("s.html".into(), enter)]);
    assert_eq!(scene_hints(&p.scenes[1], 30.0, &sc).enter.as_deref(), Some("slide"));
    // a small element moving at the end is not a scene change
    let small = page("", BODY, &tl(r##"tl.to(".card", { x: -100, opacity: 0, duration: 0.4, ease: "power2.in" }, 2.4);"##));
    assert_eq!(scene_hints(&p.scenes[0], 30.0, &scan(&[("s.html".into(), small)])), SceneHints::default());
    // a whole project of slides, written as scene code only
    let hints: BTreeMap<String, SceneHints> =
        (0..3).map(|i| (format!("s{i}"), SceneHints { exit: Some("slide".into()), enter: None })).collect();
    assert_eq!(same_transition(&p, &hints).len(), 1);
    // primitives: iris out, blur-swap in, zoom between
    let prims = page("", BODY, &tl("MosioPrims.iris(tl, null, { mode: 'out', at: 4 });\nMosioPrims.blurSwap(tl, null, { mode: \"in\" });"));
    let h = scene_hints(&p.scenes[0], 30.0, &scan(&[("s.html".into(), prims)]));
    assert_eq!((h.exit.as_deref(), h.enter.as_deref()), (Some("iris"), Some("blur-swap")));
    // mixed kinds do not fire
    let mixed: BTreeMap<String, SceneHints> = [("s0", "iris"), ("s1", "slide"), ("s2", "blur-swap")]
        .into_iter()
        .map(|(i, k)| (i.to_string(), SceneHints { exit: Some(k.into()), enter: None }))
        .collect();
    assert!(same_transition(&p, &mixed).is_empty());
}

#[test]
fn same_transition_is_bounded_on_hostile_input() {
    // many scenes and a huge selector list stay linear and finish
    let p = seams(&vec![Some("push-left"); 5000]);
    let t = std::time::Instant::now();
    assert_eq!(same_transition(&p, &BTreeMap::new()).len(), 1);
    let prims = "MosioPrims.iris(".repeat(100_000);
    let sc = scan(&[("s.html".into(), page("", BODY, &tl(&prims)))]);
    let _ = scene_hints(&p.scenes[0], 30.0, &sc);
    // linear work finishes in well under a second; the bound only catches a quadratic blow-up (minutes), with room
    // for an unoptimised build on a slow shared runner
    assert!(t.elapsed().as_secs() < if cfg!(debug_assertions) { 20 } else { 5 });
}

#[test]
fn nondeterministic_apis() {
    let plain = |js: &str| format!("<!doctype html><html><body><div></div><script>\n{js}\n</script></body></html>");
    for js in [
        "const w = new Worker('/w.js');",
        "CSS.paintWorklet.addModule('/p.js');",
        "const t0 = document.timeline.currentTime;",
        "const n = performance.getEntriesByType('mark').length;",
        "addEventListener('click', (e) => draw(e.timeStamp));",
        "const w = document.querySelector('iframe').contentWindow.Math.random();",
        "crypto.subtle.generateKey({ name: 'AES-GCM', length: 128 }, true, ['encrypt']);",
    ] {
        assert_eq!(codes(&plain(js)), ["W_NONDETERMINISTIC_API"], "{js}");
    }
    // shimmed by the page runtime, or only in a comment or a string: nothing to report
    for js in [
        "const a = new Uint32Array(4); crypto.getRandomValues(a); const id = crypto.randomUUID();",
        "const r = Math.random(), d = Date.now(), p = performance.now(), o = performance.timeOrigin;",
        "// new Worker('/w.js')\nconst label = \"document.timeline.currentTime\";",
        "const row = data.timeStamp; const t = sample.timeStamp;",
    ] {
        assert!(codes(&plain(js)).is_empty(), "{js}");
    }
    // vendored bundles are not the scene's code
    let p = project();
    let files = |name: &str| vec![("s.html".to_string(), plain("")), (name.to_string(), "const w = new Worker('x.js');".to_string())];
    for name in ["shared/three.module.min.js", "shared/vendor/loader.js", "lib/node_modules/x/index.mjs"] {
        assert!(lint_scene(&p, &p.scenes[0], &files(name)).is_empty(), "{name}");
    }
    let f = lint_scene(&p, &p.scenes[0], &files("shared/app.js"));
    assert_eq!(f.iter().map(|f| (f.code, f.file.as_str())).collect::<Vec<_>>(), [("W_NONDETERMINISTIC_API", "shared/app.js")]);
    // one finding per API per file, at its first line; reported next to the GSAP findings
    let p = project();
    let html = page("", BODY, &tl("const a = new Worker('a.js');\nconst b = new Worker('b.js');"));
    let f = lint_scene(&p, &p.scenes[0], &[("s.html".into(), html)]);
    let w: Vec<_> = f.iter().filter(|f| f.code == "W_NONDETERMINISTIC_API").collect();
    assert_eq!(w.len(), 1, "{f:?}");
    assert_eq!(w[0].line, 3);
}

#[test]
fn every_code_is_documented() {
    let doc = include_str!("../../../../../docs/TROUBLESHOOTING.md");
    for c in CODES {
        assert!(doc.contains(&format!("`{c}`")), "{c} missing in docs/TROUBLESHOOTING.md");
    }
}

#[test]
fn repository_fixtures_lint_deterministically() {
    // every fixture project lints, twice with the same result; findings are listed with --nocapture
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let mut seen = BTreeMap::new();
    for dir in crate::project::find_projects(&root).unwrap() {
        let Ok(p) = Project::load(&dir) else { continue };
        let Ok(deps) = crate::compile::all_deps(&p, &dir) else { continue };
        let a = scene_issues(&p, &dir, &deps);
        assert_eq!(a, scene_issues(&p, &dir, &deps), "lint must be deterministic");
        assert!(a.iter().all(|i| i.code != "W_MOTION_SAME_TRANSITION"), "{}: {a:?}", dir.display());
        for i in a {
            seen.insert(format!("{}: {}", dir.strip_prefix(&root).unwrap().display(), i.message), i.code);
        }
    }
    eprintln!("{seen:#?}");
    assert!(seen.values().all(|c| CODES.contains(c)));
}

#[test]
fn a_flat_slide_or_wipe_on_a_3d_scene_warns_once_per_seam() {
    let p = seams(&[Some("push-left"), Some("crossfade"), Some("mosio.wipe-left")]);
    let world: BTreeSet<String> = ["s1".to_string()].into();
    let f = flat_seam_on_3d(&p, &world);
    assert_eq!(f.iter().map(|i| i.code).collect::<Vec<_>>(), ["W_3D_2D_TRANSITION"]);
    assert!(f[0].message.contains("push-left from 's0' to 's1'") && f[0].message.contains("'s1' draws with WebGL"), "{}", f[0].message);
    assert!(f[0].fix.contains("`transitions: []`") && f[0].fix.contains("hard cut"));
    // the wipe joins two flat scenes, a crossfade is not a 2D move, and a project without 3D is quiet
    assert!(flat_seam_on_3d(&p, &BTreeSet::new()).is_empty());
    assert!(draws_3d("import * as THREE from \"/_lib/three@0.187.0/build/three.module.js\"") && draws_3d("c.getContext('webgl2')"));
    assert!(draws_3d("c.getContext( \"webgl\" )") && !draws_3d("c.getContext('2d')"));
    // only the first entry of a seam renders: a crossfade listed before a push is quiet, two pushes warn once
    let mut twice = seams(&[Some("crossfade")]);
    let mut push = twice.transitions[0].clone();
    push.kind = "push-left".into();
    twice.transitions.push(push.clone());
    assert!(flat_seam_on_3d(&twice, &world).is_empty());
    twice.transitions = vec![push.clone(), push];
    assert_eq!(flat_seam_on_3d(&twice, &world).len(), 1);
    assert!(!draws_3d("gsap.to('.a', { x: 100 })"));
}
