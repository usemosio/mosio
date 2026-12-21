mod project_level;

/// Multi-byte text and truncation at every character must never panic the static lint (byte slicing).
#[test]
fn hostile_markup_never_panics() {
    let js = "const tl = gsap.timeline(); /* \u{e9} */ tl.to('.a', {x: 100, duration: 1, ease: \"power2.out\"}); \
        const r = /[/(]x*/g; const t = `a${1}\u{65e5}`; __mosio.timeline(tl); setTimeout(() => tl.set('.b', {opacity: 0}), 5);";
    let base =
        page(".a{color:red;opacity:0} @media (x){.b{top:0}}", "<h1 class=\"a\" style=\"opacity:0\">T</h1><!-- c --><div id=b>x</div>", js);
    let p = project();
    let chars: Vec<usize> = base.char_indices().map(|(i, _)| i).collect();
    let run = |h: &str| {
        let r = std::panic::catch_unwind(|| lint_scene(&p, &p.scenes[0], &[("s.html".into(), h.into())]));
        assert!(r.is_ok(), "lint panicked on {h:?}");
    };
    for &i in chars.iter().step_by(3) {
        run(&base[..i]);
        for ins in ["\u{e9}", "\u{65e5}\u{672c}", "\u{1f600}"] {
            run(&format!("{}{ins}{}", &base[..i], &base[i..]));
        }
    }
}

use super::*;

fn project() -> Project {
    serde_json::from_str(
        r##"{"mosio":0,"name":"t","width":1920,"height":1080,"fps":30,"scenes":[{"id":"s","src":"s.html","frames":150}]}"##,
    )
    .unwrap()
}

fn page(css: &str, body: &str, js: &str) -> String {
    format!(
        "<!doctype html><html><head><script src=\"/_lib/gsap@3.15.1/gsap.min.js\"></script><style>{css}</style></head><body>{body}<script>\n{js}\n</script></body></html>"
    )
}

fn codes(html: &str) -> Vec<&'static str> {
    let p = project();
    lint_scene(&p, &p.scenes[0], &[("s.html".into(), html.into())]).into_iter().map(|f| f.code).collect()
}

fn only(html: &str, code: &str) {
    let c = codes(html);
    assert!(c.contains(&code), "expected {code}, got {c:?}");
}

fn none(html: &str, code: &str) {
    let c = codes(html);
    assert!(!c.contains(&code), "unexpected {code} in {c:?}");
}

const BODY: &str = r##"<h1 id="title" data-mosio-id="s/title">Hi</h1><p class="sub" data-mosio-id="s/sub">x</p><img class="shot" src="/assets/a.png"><div class="card">a</div><div class="card">b</div><div class="card">c</div>"##;

fn tl(lines: &str) -> String {
    format!("const tl = gsap.timeline({{ paused: true }});\n{lines}\n__mosio.timeline(tl);")
}

#[test]
fn repeat_infinite() {
    let bad = page("", BODY, &tl(r##"tl.to(".shot", { y: -20, duration: 1, yoyo: true, repeat: -1, ease: "sine.inOut" }, 0);"##));
    only(&bad, "W_GSAP_REPEAT_INFINITE");
    let p = project();
    let f = lint_scene(&p, &p.scenes[0], &[("s.html".into(), bad)]);
    let r = f.iter().find(|f| f.code == "W_GSAP_REPEAT_INFINITE").unwrap();
    assert_eq!(r.fix, "set repeat: 4 (5 cycles of 1s fit the 5s left in the scene)");
    assert_eq!(r.line, 3);
    none(
        &page("", BODY, &tl(r##"tl.to(".shot", { y: -20, duration: 1, yoyo: true, repeat: 3, ease: "sine.inOut" }, 0);"##)),
        "W_GSAP_REPEAT_INFINITE",
    );
    only(&page("", BODY, "const tl = gsap.timeline({ repeat: -1 });\n__mosio.timeline(tl);"), "W_GSAP_REPEAT_INFINITE");
}

#[test]
fn random_values() {
    only(
        &page("", BODY, &tl(r##"tl.from(".card", { x: gsap.utils.random(-50, 50), duration: 0.5, stagger: 0.1 }, 0);"##)),
        "W_GSAP_RANDOM",
    );
    only(&page("", BODY, &tl(r##"tl.from(".card", { x: "random(-50, 50)", duration: 0.5, stagger: 0.1 }, 0);"##)), "W_GSAP_RANDOM");
    none(
        &page("", BODY, &tl(r##"tl.from(".card", { x: -50, duration: 0.5, stagger: 0.1 }, 0); // gsap.utils.random(1,2) in a comment"##)),
        "W_GSAP_RANDOM",
    );
}

#[test]
fn from_on_hidden() {
    let css = ".sub { opacity: 0; }";
    only(
        &page(css, BODY, &tl(r##"tl.from(".sub", { opacity: 0, y: 20, duration: 0.6, ease: "power3.out" }, 0.2);"##)),
        "W_GSAP_FROM_HIDDEN",
    );
    only(
        &page("", BODY, &tl("tl.set(\".sub\", { opacity: 0 }, 0);\ntl.from(\".sub\", { opacity: 0, duration: 0.6 }, 0.2);")),
        "W_GSAP_FROM_HIDDEN",
    );
    // inline style, matched through data-mosio-id
    let body = BODY.replace(r##"data-mosio-id="s/sub""##, r##"data-mosio-id="s/sub" style="opacity:0""##);
    only(&page("", &body, &tl(r##"tl.from('[data-mosio-id="s/sub"]', { opacity: 0, duration: 0.6 }, 0.2);"##)), "W_GSAP_FROM_HIDDEN");
    none(
        &page(
            css,
            BODY,
            &tl(r##"tl.fromTo(".sub", { opacity: 0, y: 20 }, { opacity: 1, y: 0, duration: 0.6, ease: "power3.out" }, 0.2);"##),
        ),
        "W_GSAP_FROM_HIDDEN",
    );
    none(
        &page("", BODY, &tl(r##"tl.from(".sub", { opacity: 0, y: 20, duration: 0.6, ease: "power3.out" }, 0.2);"##)),
        "W_GSAP_FROM_HIDDEN",
    );
}

#[test]
fn overlapping_tweens() {
    let bad = tl("tl.to(\".shot\", { x: 100, duration: 1 }, 0);\ntl.to(\".shot\", { x: 200, duration: 1 }, 0.5);");
    only(&page("", BODY, &bad), "W_GSAP_OVERLAP");
    let p = project();
    let f = lint_scene(&p, &p.scenes[0], &[("s.html".into(), page("", BODY, &bad))]);
    assert_eq!(
        f.iter().find(|f| f.code == "W_GSAP_OVERLAP").unwrap().fix,
        "start it at 1s (when the earlier tween ends), or animate a different property"
    );
    // relative positions: "<" starts with the previous tween
    only(
        &page("", BODY, &tl("tl.to(\".shot\", { x: 100, duration: 1 });\ntl.to(\".shot\", { x: 200, duration: 1 }, \"<0.2\");")),
        "W_GSAP_OVERLAP",
    );
    none(
        &page("", BODY, &tl("tl.to(\".shot\", { x: 100, duration: 1 }, 0);\ntl.to(\".shot\", { x: 200, duration: 1 });")),
        "W_GSAP_OVERLAP",
    );
    none(
        &page("", BODY, &tl("tl.to(\".shot\", { x: 100, duration: 1 }, 0);\ntl.to(\".shot\", { opacity: 0.5, duration: 1 }, 0.5);")),
        "W_GSAP_OVERLAP",
    );
}

#[test]
fn late_timeline() {
    let js = "const tl = gsap.timeline({ paused: true });\n__mosio.timeline(tl);\nfetch(\"/data/d.json\").then((r) => r.json()).then((d) => {\n  tl.to(\".shot\", { x: d.x, duration: 1, ease: \"power2.inOut\" }, 0);\n});";
    only(&page("", BODY, js), "W_GSAP_LATE_TIMELINE");
    let js2 = "(async () => {\n  const d = await (await fetch(\"/data/d.json\")).json();\n  const tl = gsap.timeline({ paused: true });\n  tl.to(\".shot\", { x: 10, duration: 1, ease: \"power2.inOut\" }, 0);\n  __mosio.timeline(tl);\n})();";
    only(&page("", BODY, js2), "W_GSAP_LATE_TIMELINE");
    let ok = "const h = __mosio.delayFrame(\"build\");\nconst tl = gsap.timeline({ paused: true });\nfetch(\"/data/d.json\").then((r) => r.json()).then((d) => {\n  tl.to(\".shot\", { x: d.x, duration: 1, ease: \"power2.inOut\" }, 0);\n  __mosio.timeline(tl);\n  h.done();\n});";
    none(&page("", BODY, ok), "W_GSAP_LATE_TIMELINE");
    none(&page("", BODY, &tl(r##"tl.to(".shot", { x: 10, duration: 1, ease: "power2.inOut" }, 0);"##)), "W_GSAP_LATE_TIMELINE");
}

#[test]
fn function_values() {
    only(&page("", BODY, &tl(r##"tl.from(".card", { x: (i) => i * 40, duration: 0.5, stagger: 0.1 }, 0);"##)), "W_GSAP_FUNCTION_VALUE");
    only(
        &page("", BODY, &tl(r##"tl.to(".card", { y: function (i, el) { return el.offsetTop; }, duration: 0.5, stagger: 0.1 }, 0);"##)),
        "W_GSAP_FUNCTION_VALUE",
    );
    none(
        &page("", BODY, &tl(r##"tl.to(".card", { y: 10, duration: 0.5, stagger: 0.1, onComplete: () => {} }, 0);"##)),
        "W_GSAP_FUNCTION_VALUE",
    );
}

#[test]
fn no_stagger() {
    only(
        &page("", BODY, &tl(r##"tl.from(".card", { opacity: 0, y: 30, duration: 0.6, ease: "power3.out" }, 0.4);"##)),
        "W_MOTION_NO_STAGGER",
    );
    let three = "tl.from(\"#title\", { opacity: 0, y: 30, duration: 0.6, ease: \"power3.out\" }, 0.4);\ntl.from(\".sub\", { opacity: 0, duration: 0.6, ease: \"power3.out\" }, 0.4);\ntl.from(\".shot\", { opacity: 0, scale: 0.9, duration: 0.6, ease: \"power3.out\" }, 0.4);";
    only(&page("", BODY, &tl(three)), "W_MOTION_NO_STAGGER");
    none(
        &page("", BODY, &tl(r##"tl.from(".card", { opacity: 0, y: 30, duration: 0.6, stagger: 0.08, ease: "power3.out" }, 0.4);"##)),
        "W_MOTION_NO_STAGGER",
    );
    none(&page("", BODY, &tl(&three.replacen("}, 0.4);", "}, 0.5);", 2))), "W_MOTION_NO_STAGGER");
}

#[test]
fn linear_ui() {
    only(&page("", BODY, &tl(r##"tl.from("#title", { y: 40, opacity: 0, duration: 0.6, ease: "none" }, 0);"##)), "W_MOTION_LINEAR_UI");
    only(
        &page(
            "",
            BODY,
            "const tl = gsap.timeline({ defaults: { ease: \"linear\" } });\ntl.from(\".shot\", { x: 100, duration: 1 }, 0);\n__mosio.timeline(tl);",
        ),
        "W_MOTION_LINEAR_UI",
    );
    // fades and spins are fine linear
    none(&page("", BODY, &tl(r##"tl.to("body", { opacity: 0, duration: 0.6, ease: "none" }, 4);"##)), "W_MOTION_LINEAR_UI");
    none(&page("", BODY, &tl(r##"tl.to(".shot", { rotation: 360, duration: 2, ease: "none", repeat: 1 }, 0);"##)), "W_MOTION_LINEAR_UI");
    none(
        &page("", BODY, &tl(r##"tl.fromTo(".shot", { rotationY: 0 }, { rotationX: 25, rotationY: 270, duration: 3, ease: "none" }, 0);"##)),
        "W_MOTION_LINEAR_UI",
    );
    none(
        &page("", BODY, &tl(r##"tl.from("#title", { y: 40, opacity: 0, duration: 0.6, ease: "power3.out" }, 0);"##)),
        "W_MOTION_LINEAR_UI",
    );
    // a camera push on something already on screen is linear on purpose
    let push = r##"tl.fromTo(".shot", { scale: 1, x: 0 }, { scale: 1.06, x: -14, duration: 4, ease: "none" }, 0);"##;
    none(&page("", BODY, &tl(push)), "W_MOTION_LINEAR_UI");
    // ... but not when it enters from hidden, travels far, scales a lot, or is short
    for bad in [
        push.replace("{ scale: 1, x: 0 }", "{ scale: 1, x: 0, opacity: 0 }"),
        push.replace("x: -14", "x: -400"),
        push.replace("scale: 1.06", "scale: 1.6"),
        push.replace("duration: 4", "duration: 0.8"),
    ] {
        only(&page("", BODY, &tl(&bad)), "W_MOTION_LINEAR_UI");
    }
}

#[test]
fn nested_svg_transform() {
    let body = r##"<svg viewBox="0 0 100 100"><svg id="bottle" x="10" y="10" width="50" height="80"><rect width="5" height="5"/></svg><g id="cap"><rect width="5" height="5"/></g></svg>"##;
    only(&page("", body, &tl(r##"tl.to("#bottle", { rotation: -40, duration: 0.6, ease: "power2.inOut" }, 0);"##)), "W_GSAP_NESTED_SVG");
    // a group inside the svg, and a fade of the nested svg, are fine
    none(&page("", body, &tl(r##"tl.to("#cap", { rotation: -40, duration: 0.6, ease: "power2.inOut" }, 0);"##)), "W_GSAP_NESTED_SVG");
    none(&page("", body, &tl(r##"tl.to("#bottle", { opacity: 0, duration: 0.6, ease: "power2.in" }, 0);"##)), "W_GSAP_NESTED_SVG");
}

#[test]
fn title_drift() {
    let bad = "tl.from(\"#title\", { opacity: 0, y: 40, duration: 0.6, ease: \"power3.out\" }, 0.2);\ntl.to(\"#title\", { y: -20, duration: 3, ease: \"sine.inOut\" }, 0.8);";
    only(&page("", BODY, &tl(bad)), "W_MOTION_TITLE_DRIFT");
    let ok = "tl.from(\"#title\", { opacity: 0, y: 40, duration: 0.6, ease: \"power3.out\" }, 0.2);\ntl.to(\".shot\", { y: -20, duration: 3, ease: \"sine.inOut\" }, 0.8);";
    none(&page("", BODY, &tl(ok)), "W_MOTION_TITLE_DRIFT");
    let exit = "tl.from(\"#title\", { opacity: 0, y: 40, duration: 0.6, ease: \"power3.out\" }, 0.2);\ntl.to(\"#title\", { opacity: 0, y: -20, duration: 0.3, ease: \"power2.in\" }, 4);";
    none(&page("", BODY, &tl(exit)), "W_MOTION_TITLE_DRIFT");
}

#[test]
fn long_exit() {
    let bad = "tl.from(\".sub\", { opacity: 0, y: 20, duration: 0.5, ease: \"power3.out\" }, 0.2);\ntl.to(\".sub\", { opacity: 0, duration: 0.9, ease: \"power2.in\" }, 4);";
    only(&page("", BODY, &tl(bad)), "W_MOTION_LONG_EXIT");
    let p = project();
    let f = lint_scene(&p, &p.scenes[0], &[("s.html".into(), page("", BODY, &tl(bad)))]);
    assert_eq!(f.iter().find(|f| f.code == "W_MOTION_LONG_EXIT").unwrap().fix, "use duration: 0.3 (about 0.6 x the entrance)");
    none(&page("", BODY, &tl(&bad.replace("duration: 0.9", "duration: 0.3"))), "W_MOTION_LONG_EXIT");
}

#[test]
fn loop_title() {
    only(
        &page("", BODY, &tl(r##"tl.to("#title", { scale: 1.05, duration: 0.8, yoyo: true, repeat: 5, ease: "sine.inOut" }, 1);"##)),
        "W_MOTION_LOOP_TITLE",
    );
    none(
        &page("", BODY, &tl(r##"tl.to(".shot", { scale: 1.05, duration: 0.8, yoyo: true, repeat: 5, ease: "sine.inOut" }, 1);"##)),
        "W_MOTION_LOOP_TITLE",
    );
}

#[test]
fn same_motion() {
    let same = "tl.from(\"#title\", { opacity: 0, y: 30, duration: 0.6, ease: \"power3.out\" }, 0.2);\ntl.from(\".sub\", { opacity: 0, y: 30, duration: 0.6, ease: \"power3.out\" }, 0.5);\ntl.from(\".shot\", { opacity: 0, y: 30, duration: 0.6, ease: \"power3.out\" }, 0.8);";
    only(&page("", BODY, &tl(same)), "W_MOTION_SAME_MOTION");
    none(
        &page("", BODY, &tl(&same.replace("\".shot\", { opacity: 0, y: 30,", "\".shot\", { opacity: 0, scale: 0.9,"))),
        "W_MOTION_SAME_MOTION",
    );
    // the same motion on elements of one role (a staggered word list) is fine
    let words = r##"<span class="w">a</span><span class="w">b</span><span class="w">c</span>"##;
    let w = "tl.from(\".w\", { opacity: 0, y: 30, duration: 0.6, stagger: 0.08, ease: \"power3.out\" }, 0.2);";
    none(&page("", words, &tl(w)), "W_MOTION_SAME_MOTION");
}

#[test]
fn thresholds_from_the_rule_list() {
    // linear moves of 0.3 s or less are too short to read as mechanical
    none(&page("", BODY, &tl(r##"tl.to(".shot", { x: 10, duration: 0.25, ease: "none" }, 0);"##)), "W_MOTION_LINEAR_UI");
    // an exit almost as long as the entrance is reported (ratio above 0.7); 0.6 x is fine
    let ent = "tl.from(\".sub\", { opacity: 0, y: 20, duration: 0.5, ease: \"power3.out\" }, 0.2);\n";
    only(
        &page("", BODY, &tl(&format!("{ent}tl.to(\".sub\", {{ opacity: 0, duration: 0.45, ease: \"power2.in\" }}, 4);"))),
        "W_MOTION_LONG_EXIT",
    );
    none(
        &page("", BODY, &tl(&format!("{ent}tl.to(\".sub\", {{ opacity: 0, duration: 0.3, ease: \"power2.in\" }}, 4);"))),
        "W_MOTION_LONG_EXIT",
    );
}

#[test]
fn linear_by_design_is_not_reported() {
    // a progress bar, a marquee and a counter-like width change are linear on purpose
    for js in [
        r##"tl.to(".card", { width: "100%", duration: 4, ease: "none" }, 0);"##,
        r##"tl.to(".shot", { x: -500, duration: 6, ease: "none" }, 0);"##,
        r##"tl.fromTo(".card", { width: 0 }, { width: 720, duration: 2, ease: "none" }, 0);"##,
    ] {
        none(&page("", BODY, &tl(js)), "W_MOTION_LINEAR_UI");
    }
    // a random(...) string outside tween vars (copy text) is not GSAP's random
    none(
        &page("", BODY, &tl("const caption = \"random(3) picks\";\ntl.from(\".card\", { x: 30, duration: 0.5, stagger: 0.1 }, 0);")),
        "W_GSAP_RANDOM",
    );
}

#[test]
fn hostile_input_stays_fast_and_bounded() {
    let p = project();
    let time = |html: String| {
        let t = std::time::Instant::now();
        let f = lint_scene(&p, &p.scenes[0], &[("s.html".into(), html)]);
        (t.elapsed(), f)
    };
    // a 1 MB method chain (recursion and quadratic receiver walks before)
    let chain = format!("const tl = gsap.timeline();\ntl{};\n__mosio.timeline(tl);", ".to(\".a\", { x: 1 })".repeat(1 << 20 >> 4));
    let (d, f) = time(page("", "<div class=\"a\"></div>", &chain));
    assert!(d.as_secs_f64() < 10.0, "chain took {d:?}");
    assert!(f.iter().all(|f| CODES.contains(&f.code)));
    // deep bracket nesting, many awaits and unclosed calls (quadratic scans before)
    let nested = format!("const tl = gsap.timeline();\n{}tl.to(\".a\", {{ x: 1 }}){};", "(".repeat(200_000), ")".repeat(200_000));
    let (d, _) = time(page("", "<div class=\"a\"></div>", &nested));
    assert!(d.as_secs_f64() < 10.0, "nesting took {d:?}");
    let awaits =
        format!("async function f() {{ {} }}\nconst tl = gsap.timeline();\n{}", "await x; ".repeat(150_000), "gsap.to(".repeat(50_000));
    let (d, _) = time(page("", "<div class=\"a\"></div>", &awaits));
    assert!(d.as_secs_f64() < 10.0, "awaits took {d:?}");
    // deeply nested elements and many hiding rules
    let divs = format!("{}<p class=\"sub\">x</p>{}", "<div class=\"w\">".repeat(15_000), "</div>".repeat(15_000));
    let css: String = (0..300).map(|i| format!(".w .c{i} {{ opacity: 0 }}\n")).collect();
    let (d, _) = time(page(&css, &divs, &tl(r##"tl.from(".sub", { opacity: 0, duration: 0.6 }, 0);"##)));
    assert!(d.as_secs_f64() < 10.0, "dom took {d:?}");
    // an unclosed regex class on one long line (`/[/[/[...`), quadratic before
    let slashes = format!("const tl = gsap.timeline();\nconst r = {};\n", "/[".repeat(1 << 20 >> 1));
    let (d, _) = time(page("", "<div class=\"a\"></div>", &slashes));
    assert!(d.as_secs_f64() < 10.0, "regex scan took {d:?}");
    // too many hiding selectors: skipped
    let css: String = (0..MAX_HIDING_SELECTORS + 5).map(|i| format!(".h{i} {{ opacity: 0 }}\n")).collect();
    let (_, f) = time(page(&css, "<div class=\"a\"></div>", &tl(r##"tl.from(".a", { opacity: 0, duration: 0.6 }, 0);"##)));
    assert_eq!(f.iter().map(|f| f.code).collect::<Vec<_>>(), vec!["W_LINT_SKIPPED"]);
    // over the element cap: skipped with one finding
    let many = "<i></i>".repeat(MAX_ELEMENTS + 10);
    let (_, f) = time(page("", &many, &tl(r##"tl.from(".sub", { opacity: 0, duration: 0.6 }, 0);"##)));
    assert_eq!(f.iter().map(|f| f.code).collect::<Vec<_>>(), vec!["W_LINT_SKIPPED"]);
    // over the tween cap: skipped
    let lots: String = (0..MAX_TWEENS + 5).map(|i| format!("tl.to(\".a\", {{ x: {i}, duration: 0.5 }});\n")).collect();
    let (_, f) = time(page("", "<div class=\"a\"></div>", &tl(&lots)));
    assert_eq!(f.iter().map(|f| f.code).collect::<Vec<_>>(), vec!["W_LINT_SKIPPED"]);
}

#[test]
fn conditional_css_does_not_count_as_hidden() {
    let css = "@media (max-width: 10px) { .sub { opacity: 0; } }";
    none(&page(css, BODY, &tl(r##"tl.from(".sub", { opacity: 0, duration: 0.6 }, 0.2);"##)), "W_GSAP_FROM_HIDDEN");
    assert_eq!(
        top_level_rules(".a{opacity:0} @media x { .b { opacity: 0 } } .c , .d { color: red }"),
        vec![(".a", "opacity:0"), (".c , .d", " color: red ")]
    );
}

#[test]
fn regex_literals_do_not_desync_the_scan() {
    let js = "const re = /'[\"`(]/g;\ntl.from(\".sub\", { opacity: 0, y: 20, duration: 0.6, ease: \"none\" }, 0.2);";
    only(&page("", BODY, &tl(js)), "W_MOTION_LINEAR_UI");
}

#[test]
fn particle_budget_sums_the_calls_of_a_scene() {
    let call = |n: &str, c: Option<u32>| match c {
        Some(c) => format!("MosioPrims.{n}(tl, '.fx', {{ count: {c} }});"),
        None => format!("MosioPrims.{n}(tl, '.fx');"),
    };
    let files = |js: String| vec![("s.html".to_string(), page("", BODY, &tl(&js)))];
    assert!(particle_budget(&files(call("snow", Some(1500)))).is_none());
    assert!(particle_budget(&files(format!("{}\n{}", call("snow", Some(1000)), call("sparks", Some(1000))))).is_none());
    let f = particle_budget(&files(format!("{}\n{}", call("snow", Some(1500)), call("confettiRain", Some(600))))).unwrap();
    assert_eq!(f.code, "W_PARTICLES_BUDGET");
    assert!(f.message.contains("2100 particles"), "{}", f.message);
    assert_eq!(f.line, 4);
    // a call without `count` uses the preset default: 1500 + 320 stays under, + 320 more goes over
    assert!(particle_budget(&files(format!("{}\n{}", call("snow", Some(1500)), call("snow", None)))).is_none());
    assert!(particle_budget(&files(format!("{}\n{}\n{}", call("snow", Some(1500)), call("snow", None), call("snow", None)))).is_some());
    // nothing to report for a scene without particle calls or for the unrelated `count` of another call
    assert!(particle_budget(&files("MosioPrims.countUp(tl, '.n', { count: 9000 });".to_string())).is_none());
}

#[test]
fn scale_from_zero() {
    only(
        &page("", BODY, &tl(r##"tl.from(".shot", { scale: 0, opacity: 0, duration: 0.6, ease: "power3.out" }, 0);"##)),
        "W_MOTION_SCALE_FROM_ZERO",
    );
    only(
        &page("", BODY, &tl(r##"tl.fromTo(".shot", { scaleX: 0 }, { scaleX: 1, duration: 0.6, ease: "power3.out" }, 0);"##)),
        "W_MOTION_SCALE_FROM_ZERO",
    );
    none(
        &page("", BODY, &tl(r##"tl.from(".shot", { scale: 0.85, opacity: 0, duration: 0.6, ease: "power3.out" }, 0);"##)),
        "W_MOTION_SCALE_FROM_ZERO",
    );
    none(&page("", BODY, &tl(r##"tl.to(".shot", { scale: 0, duration: 0.3, ease: "power2.in" }, 2);"##)), "W_MOTION_SCALE_FROM_ZERO");
    // a chart bar rising from its baseline, a progress line drawn from its left end: a value drawn, not a pop
    none(
        &page("", BODY, &tl(r##"tl.from(".shot", { scaleY: 0, transformOrigin: "50% 100%", duration: 0.8, ease: "expo.out" }, 2.4);"##)),
        "W_MOTION_SCALE_FROM_ZERO",
    );
    none(
        &page("", BODY, &tl(r##"tl.fromTo(".shot", { scaleX: 0 }, { scaleX: 1, transformOrigin: "left center", duration: 0.6 }, 0);"##)),
        "W_MOTION_SCALE_FROM_ZERO",
    );
    // the edge must be on the axis that grows, and a uniform scale from nothing is still a pop
    only(
        &page("", BODY, &tl(r##"tl.from(".shot", { scaleX: 0, transformOrigin: "50% 100%", duration: 0.6, ease: "power3.out" }, 0);"##)),
        "W_MOTION_SCALE_FROM_ZERO",
    );
    only(
        &page("", BODY, &tl(r##"tl.from(".shot", { scale: 0, transformOrigin: "50% 100%", duration: 0.6, ease: "power3.out" }, 0);"##)),
        "W_MOTION_SCALE_FROM_ZERO",
    );
}

#[test]
fn overshoot_on_text() {
    only(
        &page("", BODY, &tl(r##"tl.from("#title", { y: 40, opacity: 0, duration: 0.6, ease: "back.out(1.7)" }, 0);"##)),
        "W_MOTION_OVERSHOOT_TEXT",
    );
    only(
        &page("", BODY, &tl(r##"tl.from(".sub", { scale: 0.8, duration: 0.6, ease: "elastic.out(1, 0.3)" }, 0);"##)),
        "W_MOTION_OVERSHOOT_TEXT",
    );
    // a pop on a non-text mark (a card, a button) is fine
    none(
        &page("", BODY, &tl(r##"tl.from(".card", { scale: 0.8, duration: 0.6, stagger: 0.08, ease: "back.out(2)" }, 0);"##)),
        "W_MOTION_OVERSHOOT_TEXT",
    );
    none(
        &page("", BODY, &tl(r##"tl.from("#title", { y: 40, opacity: 0, duration: 0.6, ease: "power3.out" }, 0);"##)),
        "W_MOTION_OVERSHOOT_TEXT",
    );
}

#[test]
fn motion_blur_cost() {
    // the scene is 5 s (150 frames at 30 fps)
    let blur = |args: &str| format!("<!doctype html><html><body><div></div><script>\n__mosio.motionBlur({args});\n</script></body></html>");
    assert_eq!(codes(&blur("{ samples: 8 }")), ["W_MOTION_BLUR_COST"]);
    assert_eq!(codes(&blur("")), ["W_MOTION_BLUR_COST"]);
    assert_eq!(codes(&blur("{ samples: 8, ranges: [[0, 2], [1.5, 3.2]] }")), ["W_MOTION_BLUR_COST"]);
    assert!(codes(&blur("{ samples: 8, ranges: [[1, 1.6], [3, 3.4]] }")).is_empty());
    assert!(codes(&blur("{ ranges: hits.map((t) => [t - 0.2, t + 0.2]) }")).is_empty(), "computed ranges are not guessed");
    assert!(codes("<!doctype html><html><body><script>// __mosio.motionBlur({})\n</script></body></html>").is_empty());
    assert!((super::blur::covered(&[(0.0, 2.0), (1.5, 3.2), (4.0, 9.0)], 5.0) - 4.2).abs() < 1e-9);
}
