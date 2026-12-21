use super::*;

fn opaque_of(file: &str, body: &str) -> bool {
    // one directory per call: tests run in parallel and two bodies can have the same length
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("mosio-opaque-{}-{n}", std::process::id()));
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    std::fs::write(dir.join("scenes/s.html"), "<p>x</p>").unwrap();
    std::fs::create_dir_all(dir.join("shared")).unwrap();
    std::fs::write(dir.join(file), body).unwrap();
    let p: Project = serde_json::from_str(
        r#"{"mosio":0,"name":"t","width":64,"height":64,"fps":30,"shared":["shared/a.js"],"scenes":[{"id":"s","src":"scenes/s.html","frames":2}]}"#,
    )
    .unwrap();
    std::fs::write(dir.join("scenes/s.html"), r#"<script src="/shared/a.js"></script>"#).unwrap();
    let o = scene_deps(&p, &dir, &p.scenes[0]).unwrap().opaque();
    let _ = std::fs::remove_dir_all(&dir);
    o
}

#[test]
fn opaque_scan_ignores_comments_and_strings_but_not_code() {
    assert!(!opaque_of("shared/a.js", "// eval(k)\nconst a = 1;"));
    assert!(!opaque_of("shared/a.js", "/* new Function('x')\n eval(k) */ const a = 1;"));
    assert!(!opaque_of("shared/a.js", "const s = \"eval(k)\"; const t = 'it\\'s eval(k)';"));
    assert!(!opaque_of("shared/a.js", "const t = `eval(k) ${1 + 1}`;"));
    assert!(opaque_of("shared/a.js", "// note\nconst r = eval(k);"));
    assert!(opaque_of("shared/a.js", "const x = new Function('return 1');"));
    assert!(opaque_of("shared/a.js", "const t = `a ${eval(k)} b`;"));
    assert!(opaque_of("shared/a.js", "/* c */ import(name);"));
}

/// Report 2026-12-04 #7: a data object's `src` field is not a page read, a comparison is not an assignment, and a
/// literal value is listed; a computed URL given to an element (property or setAttribute) still is opaque.
#[test]
fn opaque_src_href_only_for_dom_elements() {
    assert!(!opaque_of("shared/a.js", "const s = { src: () => 'x' };\nconst item = {};\nitem.src = s.src();"));
    assert!(!opaque_of("shared/a.js", "const data = { src: s.src(), href: link() };"));
    assert!(!opaque_of("shared/a.js", "const shot = {}; shot.href = make(1);"));
    assert!(!opaque_of("shared/a.js", "if (img.src == u || el.href === v) {}"));
    assert!(!opaque_of("shared/a.js", "img.src = '/assets/a.png'; el.setAttribute('src', '/assets/b.png');"));
    assert!(opaque_of("shared/a.js", "img.src = url;"));
    assert!(opaque_of("shared/a.js", "heroImage.src = pick(i);"));
    assert!(opaque_of("shared/a.js", "const p = document.createElement('img');\np.src = url;"));
    assert!(opaque_of("shared/a.js", "const q = new Image(); q.src = url;"));
    assert!(opaque_of("shared/a.js", "document.querySelector('#h').src = url;"));
    assert!(opaque_of("shared/a.js", "box.setAttribute('src', url);"));
    assert!(opaque_of("shared/a.js", "box.setAttribute(\"href\", base + '/x.css');"));
    // a commented-out setAttribute is not code
    assert!(!opaque_of("shared/a.js", "// box.setAttribute('src', url);\nconst a = 1;"));
}

/// Imported pages embed images as `data:` URLs (base64 full of `/` and `,`) and SVG data URLs whose filters say
/// `url(%23n)`: neither names a project file.
#[test]
fn inline_data_urls_and_encoded_fragments_are_not_reads() {
    let dir = std::env::temp_dir().join(format!("mosio-compile-datauri-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("index.html"),
        r#"<img src="data:image/jpeg;base64,/9j/4AAQSkZJRg/ABC,def"><img src="data:image/svg+xml,%3Csvg%3E%3Crect filter='url(%23n)'/%3E%3C/svg%3E">"#,
    )
    .unwrap();
    let p: Project = serde_json::from_str(
        r#"{"mosio":1,"name":"t","width":64,"height":64,"fps":30,"scenes":[{"id":"main","src":"index.html","frames":2}]}"#,
    )
    .unwrap();
    let d = scene_deps(&p, &dir, &p.scenes[0]).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(d.reads.is_empty(), "{:?}", d.reads);
}

/// An imported HyperFrames page keeps its root-level layout: import map targets, nested static imports and a
/// `fetch()` of a json are tracked reads, so the scene stays non-opaque and the runtime gate admits exactly them.
#[test]
fn import_map_module_imports_and_fetch_are_tracked_reads() {
    let dir = std::env::temp_dir().join(format!("mosio-compile-hfimport-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("engine/vendor")).unwrap();
    std::fs::write(
        dir.join("index.html"),
        r#"<script type="importmap">{ "imports": { "lib": "./engine/vendor/lib.js" } }</script>
<script type="module">
  import { a } from "./engine/a.js";
  import { v } from "lib";
  const words = await (await fetch("words.json")).json();
</script>"#,
    )
    .unwrap();
    std::fs::write(dir.join("engine/a.js"), "import { b } from \"./b.js\";\nexport const a = b;").unwrap();
    for (f, body) in [("engine/b.js", "export const b = 1;"), ("engine/vendor/lib.js", "export const v = 1;"), ("words.json", "[]")] {
        std::fs::write(dir.join(f), body).unwrap();
    }
    let mut p: Project = serde_json::from_str(
        r#"{"mosio":1,"name":"t","width":64,"height":64,"fps":30,"scenes":[{"id":"main","src":"index.html","frames":2}]}"#,
    )
    .unwrap();
    p.assets = ["engine/a.js", "engine/b.js", "engine/vendor/lib.js", "words.json"].map(String::from).to_vec().into();
    let d = scene_deps(&p, &dir, &p.scenes[0]).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!d.opaque(), "{:?}", d.opaque_reasons);
    assert!(d.undeclared.is_empty(), "{:?}", d.undeclared);
    let reads: Vec<&str> = d.reads.iter().map(String::as_str).collect();
    assert_eq!(reads, ["engine/a.js", "engine/b.js", "engine/vendor/lib.js", "words.json"]);
}

/// Report 2026-12-04 #7: `import("/shared/x.js")` with a string literal names one file: it is followed and
/// declared like a `<script src>`, and the scene stays tracked; a computed `import()` keeps it opaque.
#[test]
fn literal_dynamic_import_is_tracked_not_opaque() {
    let dir = std::env::temp_dir().join(format!("mosio-compile-dynimport-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    std::fs::create_dir_all(dir.join("shared")).unwrap();
    std::fs::write(
        dir.join("scenes/s.html"),
        "<script type=\"module\">const m = await import(\"/shared/x.js\"); const n = await import('../shared/y.mjs');</script>",
    )
    .unwrap();
    std::fs::write(dir.join("shared/x.js"), "export const v = (await import(`./z.js`)).v;").unwrap();
    std::fs::write(dir.join("shared/y.mjs"), "export const w = 2;").unwrap();
    std::fs::write(dir.join("shared/z.js"), "export const v = 1;").unwrap();
    let project = |shared: &str| -> Project {
        serde_json::from_str(&format!(
            r#"{{"mosio":0,"name":"t","width":64,"height":64,"fps":30,"shared":[{shared}],"scenes":[{{"id":"s","src":"scenes/s.html","frames":2}}]}}"#
        ))
        .unwrap()
    };
    let p = project(r#""shared/x.js","shared/y.mjs","shared/z.js""#);
    let d = scene_deps(&p, &dir, &p.scenes[0]).unwrap();
    assert!(!d.opaque(), "{:?}", d.opaque_reasons);
    assert_eq!(d.reads.iter().collect::<Vec<_>>(), ["shared/x.js", "shared/y.mjs", "shared/z.js"]);
    let (e, w) = dep_issues(&p, &[("s".to_string(), d)].into_iter().collect());
    assert!(e.is_empty() && w.is_empty());
    // an undeclared literal import is an undeclared read, as for any other literal reference
    let p = project(r#""shared/x.js","shared/y.mjs""#);
    let d = scene_deps(&p, &dir, &p.scenes[0]).unwrap();
    assert_eq!(d.undeclared.iter().collect::<Vec<_>>(), ["shared/z.js"]);
    // a computed specifier still makes the scene opaque
    std::fs::write(dir.join("shared/y.mjs"), "const k = 'z'; export const w = await import(`./${k}.js`);").unwrap();
    let p = project(r#""shared/x.js","shared/y.mjs","shared/z.js""#);
    let d = scene_deps(&p, &dir, &p.scenes[0]).unwrap();
    assert!(d.opaque_reasons.iter().any(|r| r == "shared/y.mjs: dynamic import() with a computed URL"), "{:?}", d.opaque_reasons);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn finds_libraries_in_import_maps_renders_and_gltf_dependencies() {
    let dir = std::env::temp_dir().join(format!("mosio-compile-3d-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    std::fs::create_dir_all(dir.join("assets/m")).unwrap();
    let gl = serde_json::json!({"asset":{"version":"2.0"},"buffers":[{"uri":"m.bin","byteLength":4}],"images":[{"uri":"tex.png"}]});
    std::fs::write(dir.join("assets/m/a.gltf"), serde_json::to_vec(&gl).unwrap()).unwrap();
    std::fs::write(
        dir.join("scenes/s.html"),
        r#"<script type="importmap">{"imports":{"three":"/_lib/three@0.187.0/build/three.module.js"}}</script>
<img data-mosio-render="hero"><script type="module">import { createStage } from "/_lib/mosio-three@0.1.0/mosio-three.js";
const g = "/assets/m/a.gltf";</script>"#,
    )
    .unwrap();
    let p: Project = serde_json::from_str(
        r#"{"mosio":0,"name":"t","width":64,"height":64,"fps":30,"libraries":["three@0.187.0","mosio-three@0.1.0"],
            "assets":["assets/m/a.gltf","assets/m/m.bin"],"scenes":[{"id":"s","src":"scenes/s.html","frames":2}]}"#,
    )
    .unwrap();
    let d = scene_deps(&p, &dir, &p.scenes[0]).unwrap();
    assert_eq!(d.libraries.iter().collect::<Vec<_>>(), ["mosio-three@0.1.0", "three@0.187.0"]);
    assert!(d.reads.contains("assets/m/m.bin") && d.reads.contains("assets/m/tex.png"));
    assert_eq!(d.undeclared.iter().collect::<Vec<_>>(), ["assets/m/tex.png"]);
    assert_eq!(d.renders.iter().collect::<Vec<_>>(), ["hero"]);
    let (e, _) = dep_issues(&p, &[("s".to_string(), d)].into_iter().collect());
    assert!(e.iter().any(|i| i.code == "E_UNKNOWN_RENDER"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every pinned library is a complete lock entry (https tarball, both digests, a version that matches its tarball
/// URL), and a scene that loads the optional page libraries (lottie-web, d3) from `/_lib/` checks clean once it
/// declares them, and fails with E_UNDECLARED_LIBRARY when it does not.
#[test]
fn pinned_libraries_are_complete_and_load_clean_when_declared() {
    let lock: serde_json::Value = serde_json::from_str(include_str!("../../../../toolchain.lock.json")).unwrap();
    let hex = |v: &serde_json::Value| {
        v.as_str().is_some_and(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
    };
    for (name, l) in lock["libraries"].as_object().unwrap() {
        let (ver, url) = (l["version"].as_str().unwrap(), l["tarball"].as_str().unwrap());
        assert!(url.starts_with("https://registry.npmjs.org/") && url.ends_with(&format!("-{ver}.tgz")), "{name}: tarball {url}");
        assert!(hex(&l["tarball_sha256"]) && hex(&l["file_sha256"]), "{name}: digests");
        assert!(l["file_in_tarball"].as_str().is_some_and(|f| f.starts_with("package/")), "{name}: file_in_tarball");
    }
    let pin = |n: &str| format!("{n}@{}", lock["libraries"][n]["version"].as_str().unwrap());
    let (lottie, d3) = (pin("lottie-web"), pin("d3"));
    let dir = std::env::temp_dir().join(format!("mosio-compile-libs-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    std::fs::write(
        dir.join("scenes/s.html"),
        format!(r#"<script src="/_lib/{lottie}/build/player/lottie.min.js"></script><script src="/_lib/{d3}/d3.min.js"></script><p>x</p>"#),
    )
    .unwrap();
    let project = |libs: &str| -> Project {
        serde_json::from_str(&format!(
            r#"{{"mosio":0,"name":"t","width":64,"height":64,"fps":30,"libraries":[{libs}],"scenes":[{{"id":"s","src":"scenes/s.html","frames":2}}]}}"#
        ))
        .unwrap()
    };
    let declared = project(&format!("\"{lottie}\",\"{d3}\""));
    let deps = scene_deps(&declared, &dir, &declared.scenes[0]).unwrap();
    assert_eq!(deps.libraries.len(), 2);
    let (errors, _) = dep_issues(&declared, &[("s".to_string(), deps)].into_iter().collect());
    assert!(errors.is_empty(), "{:?}", errors.iter().map(|i| &i.code).collect::<Vec<_>>());
    let bare = project("");
    let deps = scene_deps(&bare, &dir, &bare.scenes[0]).unwrap();
    let (errors, _) = dep_issues(&bare, &[("s".to_string(), deps)].into_iter().collect());
    assert_eq!(errors.iter().filter(|i| i.code == "E_UNDECLARED_LIBRARY").count(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn template_literal_urls_are_dynamic_not_undeclared() {
    let dir = std::env::temp_dir().join(format!("mosio-compile-tpl-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    std::fs::write(
        dir.join("scenes/s.html"),
        "<script>const name = 'crate'; ctx.load.gltf(`/assets/props/${name}.gltf`); ctx.load.gltf(\"/assets/props/lamp.gltf\");</script>",
    )
    .unwrap();
    let p: Project = serde_json::from_str(
        r#"{"mosio":0,"name":"t","width":64,"height":64,"fps":30,"assets":["assets/props/crate.gltf","assets/props/lamp.gltf"],
            "scenes":[{"id":"s","src":"scenes/s.html","frames":2}]}"#,
    )
    .unwrap();
    let d = scene_deps(&p, &dir, &p.scenes[0]).unwrap();
    assert!(d.undeclared.is_empty(), "template literal reported as undeclared: {:?}", d.undeclared);
    assert!(d.reads.contains("assets/props/lamp.gltf") && d.reads.len() == 1);
    assert!(d.opaque(), "a computed URL makes the scene opaque");
    let (e, w) = dep_issues(&p, &[("s".to_string(), d)].into_iter().collect());
    assert!(e.is_empty(), "{:?}", e.iter().map(|i| &i.message).collect::<Vec<_>>());
    assert!(w.iter().any(|i| i.code == "W_OPAQUE_SCENE"));
    // a literal path that is not declared still fails
    std::fs::write(dir.join("scenes/s.html"), "<script>ctx.load.gltf('/assets/props/nope.gltf');</script>").unwrap();
    let d = scene_deps(&p, &dir, &p.scenes[0]).unwrap();
    assert_eq!(d.undeclared.iter().collect::<Vec<_>>(), ["assets/props/nope.gltf"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn resolves_relative_and_absolute_urls() {
    assert_eq!(resolve("/assets/a.png", "scenes/x.html").as_deref(), Some("assets/a.png"));
    assert_eq!(resolve("../shared/b.css", "scenes/x.html").as_deref(), Some("shared/b.css"));
    assert_eq!(resolve("#warp", "scenes/x.html"), None);
    assert_eq!(resolve("../../etc/passwd", "scenes/x.html"), None);
}

#[test]
fn ids_ignore_selector_strings() {
    let html = r#"<h2 data-mosio-id="f/title">Hi</h2><script>gsap.from('[data-mosio-id="f/title"]', {})</script>"#;
    let ids: Vec<String> = ID_ATTR.captures_iter(html).map(|c| c[1].to_string()).collect();
    assert_eq!(ids, ["f/title"]);
}

#[test]
fn an_undeclared_read_of_a_missing_file_says_the_file_is_missing_and_what_supplies_it() {
    let dir = std::env::temp_dir().join(format!("mosio-missing-read-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    std::fs::write(dir.join("assets/there.png"), "x").unwrap();
    std::fs::write(
        dir.join("scenes/s.html"),
        r#"<script src="vendor/gsap.min.js"></script><link href="/assets/Poppins-800.woff2"><img src="/assets/gone.png"><img src="/assets/there.png">"#,
    )
    .unwrap();
    let p: Project = serde_json::from_str(
        r#"{"mosio":0,"name":"t","width":64,"height":64,"fps":30,"scenes":[{"id":"s","src":"scenes/s.html","frames":2}]}"#,
    )
    .unwrap();
    let d = scene_deps(&p, &dir, &p.scenes[0]).unwrap();
    let (errors, _) = dep_issues(&p, &[("s".to_string(), d)].into_iter().collect());
    let by = |needle: &str| errors.iter().find(|e| e.message.contains(needle)).unwrap_or_else(|| panic!("{needle}: {errors:?}"));
    // a pinned library: run `mosio fix`, or the pinned copy
    let lib = by("gsap.min.js");
    assert_eq!(lib.code, "E_ASSET_MISSING");
    assert!(lib.message.contains("scene 's'") && lib.message.contains("not in the project"), "{}", lib.message);
    assert!(
        lib.fix.contains("mosio fix") && lib.fix.contains("gsap@3.15.1") && lib.fix.contains("/_lib/gsap@3.15.1/gsap.min.js"),
        "{}",
        lib.fix
    );
    // a font: the file under assets/, or mosio fix
    let font = by("Poppins-800.woff2");
    assert_eq!(font.code, "E_ASSET_MISSING");
    assert!(
        font.fix.contains("assets/Poppins-800.woff2") && font.fix.contains("mosio fix") && font.fix.contains("Google Fonts"),
        "{}",
        font.fix
    );
    // any other file: put it there or remove the reference, naming the scene and the path
    let other = by("gone.png");
    assert_eq!(other.code, "E_ASSET_MISSING");
    assert!(other.fix.contains("assets/gone.png") && other.fix.contains("scene 's'"), "{}", other.fix);
    // a file that exists but is not declared is a warning: the render serves it, `mosio fix` declares it
    assert!(!errors.iter().any(|e| e.message.contains("there.png")), "{errors:?}");
    let (_, warnings) = dep_issues(&p, &[("s".to_string(), scene_deps(&p, &dir, &p.scenes[0]).unwrap())].into_iter().collect());
    let there = warnings.iter().find(|w| w.message.contains("there.png")).unwrap_or_else(|| panic!("{warnings:?}"));
    assert_eq!(there.code, "W_UNDECLARED_READ");
    assert!(there.fix.contains("mosio fix") && there.fix.contains("\"assets/there.png\" to \"assets\""), "{}", there.fix);
}

#[test]
fn library_code_is_not_scanned_for_reads_but_its_imports_are_followed() {
    let dir = std::env::temp_dir().join(format!("mosio-library-reads-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for d in ["scenes", "assets/ext", "vendor"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
    }
    // what PixiJS, p5 and Matter hold: path-like text that is no read of the project, timers, computed fetches
    let lib = r#"var u=`assets/${a.src}`;var v="/assets/"+name;fetch(url);new Worker(w);setTimeout(f,1);el.src=x;
import {k} from "./dep.js"; import "/assets/ext/gone-dep.js";"#;
    std::fs::write(dir.join("assets/ext/0123456789abcdef.js"), lib).unwrap();
    std::fs::write(dir.join("assets/ext/dep.js"), "export const k = 1; var p = '/assets/also-not-a-read.png';").unwrap();
    std::fs::write(dir.join("vendor/p5.js"), "var q = '/assets/sprites/${i}.png'; loadImage('/data/none.json');").unwrap();
    std::fs::write(
        dir.join("scenes/s.html"),
        r#"<script src="/assets/ext/0123456789abcdef.js"></script><script src="/vendor/p5.js"></script><img src="/assets/mine-missing.png">"#,
    )
    .unwrap();
    let p: Project = serde_json::from_str(
        r#"{"mosio":0,"name":"t","width":64,"height":64,"fps":30,"assets":["assets/ext/0123456789abcdef.js","assets/ext/dep.js"],
            "scenes":[{"id":"s","src":"scenes/s.html","frames":2}]}"#,
    )
    .unwrap();
    let d = scene_deps(&p, &dir, &p.scenes[0]).unwrap();
    // the library's import of a file that exists is a read; nothing else it names is
    assert!(d.reads.contains("assets/ext/dep.js"), "{:?}", d.reads);
    assert!(
        !d.reads.iter().any(|r| r.contains("${") || r.contains("gone-dep") || r.contains("also-not") || r.contains("none.json")),
        "{:?}",
        d.reads
    );
    // the author's own missing image is still an error, and only it
    assert_eq!(d.missing.iter().collect::<Vec<_>>(), ["assets/mine-missing.png"]);
    // the scene is opaque (the library fetches by computed URL), but no warning blames the author for it
    assert!(d.opaque() && d.opaque_reasons.is_empty() && !d.library_opaque.is_empty(), "{d:?}");
    let (errors, warnings) = dep_issues(&p, &[("s".to_string(), d)].into_iter().collect());
    assert_eq!(errors.iter().map(|e| e.code).collect::<Vec<_>>(), ["E_ASSET_MISSING"], "{errors:?}");
    assert!(!warnings.iter().any(|w| w.code == "W_OPAQUE_SCENE"), "{warnings:?}");
    // which files count as library code
    for (path, len, lib) in [
        ("assets/ext/ab.js", 10, true),
        ("vendor/x.js", 10, true),
        ("shared/libs/matter.js", 10, true),
        ("shared/pixi.min.js", 10, true),
        ("shared/app.js", 10, false),
        ("shared/app.js", 300 * 1024, true),
        ("assets/ext/ab.css", 10, false),
    ] {
        assert_eq!(is_library_file(path, len), lib, "{path}");
    }
}

#[test]
fn a_css_url_built_at_run_time_is_not_a_file_the_scene_reads() {
    let dir = std::env::temp_dir().join(format!("mosio-computed-css-url-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for d in ["scenes", "shared"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
    }
    // Matter.js's Render sets a canvas background this way; a copy kept under a name that is not library code
    // (shared/matter.js, under 256 KiB) is scanned like the author's own script
    std::fs::write(dir.join("shared/matter.js"), r#"m=function(e,t){var n=t;/(jpg|gif|png)$/.test(t)&&(n="url("+t+")")}"#).unwrap();
    std::fs::write(
        dir.join("scenes/s.html"),
        r#"<script src="/shared/matter.js"></script><div id="d" style="background:url('/assets/bg-missing.png')"></div>
<script>d.style.backgroundImage = "url(" + src + ")"; e.style.background = `url(${img})`;</script>"#,
    )
    .unwrap();
    let p: Project = serde_json::from_str(
        r#"{"mosio":0,"name":"t","width":64,"height":64,"fps":30,"shared":["shared/matter.js"],
            "scenes":[{"id":"s","src":"scenes/s.html","frames":2}]}"#,
    )
    .unwrap();
    let d = scene_deps(&p, &dir, &p.scenes[0]).unwrap();
    // the expression between the parentheses is no file: before, "+t+" became shared/+t+, a missing file
    assert!(!d.reads.iter().any(|r| r.contains('+') || r.contains("${")), "{:?}", d.reads);
    // a written url() is still a read, and a missing one is still an error
    assert_eq!(d.missing.iter().collect::<Vec<_>>(), ["assets/bg-missing.png"]);
    // the file is only known at run time, so the scene is opaque (the render gate admits any project file)
    assert!(d.opaque_reasons.iter().any(|r| r.ends_with("builds a CSS url() at run time")), "{:?}", d.opaque_reasons);
    let (errors, _) = dep_issues(&p, &[("s".to_string(), d)].into_iter().collect());
    assert_eq!(errors.iter().map(|e| e.code).collect::<Vec<_>>(), ["E_ASSET_MISSING"], "{errors:?}");
    let _ = std::fs::remove_dir_all(&dir);
    for (u, computed) in [("+t+", true), ("${src}", true), ("a+", true), ("/assets/a.png", false), ("img/x+y.png", false)] {
        assert_eq!(computed_css_url(u), computed, "{u}");
    }
}

/// The engine's own scene primitives (`/_lib/mosio/mosio.min.js`) are built in: a scene loads them, from a script tag
/// or a module import, without a `libraries` entry, and nothing about them is reported.
#[test]
fn the_builtin_mosio_library_needs_no_declaration() {
    let dir = std::env::temp_dir().join(format!("mosio-compile-builtin-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    std::fs::write(
        dir.join("scenes/s.html"),
        r#"<script src="/_lib/gsap@3.15.1/gsap.min.js"></script><script src="/_lib/mosio/mosio.min.js"></script>
<script type="module">import "/_lib/mosio/mosio.min.js";</script><p>x</p>"#,
    )
    .unwrap();
    let p: Project = serde_json::from_str(
        r#"{"mosio":0,"name":"t","width":64,"height":64,"fps":30,"libraries":["gsap@3.15.1"],"scenes":[{"id":"s","src":"scenes/s.html","frames":2}]}"#,
    )
    .unwrap();
    let d = scene_deps(&p, &dir, &p.scenes[0]).unwrap();
    assert_eq!(d.libraries.iter().collect::<Vec<_>>(), ["gsap@3.15.1"]);
    let (errors, warnings) = dep_issues(&p, &[("s".to_string(), d)].into_iter().collect());
    assert!(errors.is_empty() && warnings.is_empty(), "{errors:?} {warnings:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
