use super::*;

const SRC: &str = r#"{"namespace":"@sekolahku","homepage":"https://sekolahku.example/r","author":"Sekolahku","license":"CC-BY-4.0"}"#;

fn tree(files: &[(&str, &str)]) -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    for (p, c) in std::iter::once(&(SOURCE_FILE, SRC)).chain(files.iter()) {
        let f = d.path().join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, c).unwrap();
    }
    d
}

fn code(d: &tempfile::TempDir) -> String {
    let e = build(d.path(), None, None).unwrap_err().to_string();
    e.split(':').next().unwrap().to_string()
}

const R: &str = "# A look\nbody";

#[test]
fn registry_build_front_matter_sidecar_and_output_shape() {
    let d = tree(&[
        ("recipes/paper.md", "---\ntitle: Paper\ntags: [a, b]\nratios:\n- 16:9\n---\n# Paper\n"),
        ("guides/how/GUIDE.md", "# How"),
        ("guides/how/item.json", r#"{"title":"How to","license":"MIT","author":"Other"}"#),
    ]);
    let v = build(d.path(), None, None).unwrap();
    assert_eq!(v["items"].as_array().unwrap().len(), 2, "{v}");
    let idx: Value = serde_json::from_str(&std::fs::read_to_string(d.path().join("public/r/registry.json")).unwrap()).unwrap();
    assert_eq!(idx["$schema"], INDEX_ID);
    assert_eq!(idx["name"], "sekolahku");
    assert_eq!(idx["items"][1]["name"], "paper");
    assert_eq!(idx["items"][1]["tags"], json!(["a", "b"]));
    assert_eq!(idx["items"][1]["ratios"], json!(["16:9"]));
    let how: Value = serde_json::from_str(&std::fs::read_to_string(d.path().join("public/r/how.json")).unwrap()).unwrap();
    assert_eq!((how["license"].as_str(), how["author"].as_str()), (Some("MIT"), Some("Other")));
    assert!(d.path().join("public/r/how@1.0.0.json").is_file());
    assert!(schema_problems(INDEX_SCHEMA, &idx).is_empty(), "{:?}", schema_problems(INDEX_SCHEMA, &idx));
    assert!(schema_problems(ITEM_SCHEMA, &how).is_empty(), "{:?}", schema_problems(ITEM_SCHEMA, &how));
    let paper: Value = serde_json::from_str(&std::fs::read_to_string(d.path().join("public/r/paper.json")).unwrap()).unwrap();
    assert_eq!(paper["files"][0]["content"], "# Paper\n", "front matter is stripped");
    assert!(validate(d.path().to_str().unwrap()).unwrap()["ok"] == true);
}

#[test]
fn registry_build_is_reproducible() {
    let d = tree(&[("recipes/a/RECIPE.md", R), ("recipes/a/plan.md", "1."), ("scenes/s.html", "<p>x</p>")]);
    let (o1, o2) = (d.path().join("o1"), d.path().join("o2"));
    build(d.path(), Some(&o1), None).unwrap();
    build(d.path(), Some(&o2), None).unwrap();
    let mut n = 0;
    for e in std::fs::read_dir(&o1).unwrap().flatten() {
        assert_eq!(std::fs::read(e.path()).unwrap(), std::fs::read(o2.join(e.file_name())).unwrap());
        n += 1;
    }
    assert!(n >= 5);
}

#[test]
fn registry_build_licence_rules() {
    let ok = |l: &str| {
        let d = tree(&[("recipes/a/RECIPE.md", R), ("recipes/a/item.json", &format!(r#"{{"license":"{l}"}}"#))]);
        build(d.path(), None, None).is_ok()
    };
    for l in ["MIT", "Apache-2.0", "CC0-1.0", "CC-BY-4.0", "CC-BY-SA-4.0", "MIT OR Apache-2.0"] {
        assert!(ok(l), "{l}");
    }
    for l in ["CC-BY-NC-4.0", "CC-BY-ND-4.0", "Proprietary", "OFL-1.1"] {
        assert!(!ok(l), "{l}");
    }
    let d = tree(&[("recipes/a/RECIPE.md", R), ("recipes/a/item.json", r#"{"license":"CC-BY-NC-4.0"}"#)]);
    assert_eq!(code(&d), "E_REGISTRY_BUILD_LICENSE");
    // no licence anywhere
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join(SOURCE_FILE), r#"{"namespace":"@x","homepage":"https://x.example","author":"A"}"#).unwrap();
    std::fs::create_dir_all(d.path().join("guides/g")).unwrap();
    std::fs::write(d.path().join("guides/g/GUIDE.md"), "# g").unwrap();
    assert_eq!(code(&d), "E_REGISTRY_BUILD_LICENSE");
}

fn woff2() -> Vec<u8> {
    let mut b = b"wOF2".to_vec();
    b.extend([0u8; 40]);
    b
}

#[test]
fn registry_build_fonts_need_their_own_licence_and_are_base64() {
    let d = tree(&[
        ("fonts/kalam/item.json", r#"{"family":"Kalam","faces":[{"path":"fonts/Kalam.woff2","weight":"400"}],"license":"OFL-1.1"}"#),
        ("fonts/kalam/OFL.txt", "OFL text"),
    ]);
    std::fs::write(d.path().join("fonts/kalam/Kalam.woff2"), woff2()).unwrap();
    let v = build(d.path(), None, None).unwrap();
    assert_eq!(v["items"][0]["type"], "mosio:font", "{v}");
    let f: Value = serde_json::from_str(&std::fs::read_to_string(d.path().join("public/r/kalam.json")).unwrap()).unwrap();
    let face = f["files"].as_array().unwrap().iter().find(|x| x["path"] == "fonts/Kalam.woff2").unwrap();
    assert_eq!(face["encoding"], "base64");
    // the default licence is not inherited by a font
    std::fs::write(d.path().join("fonts/kalam/item.json"), r#"{"family":"Kalam","faces":[{"path":"fonts/Kalam.woff2"}]}"#).unwrap();
    assert_eq!(code(&d), "E_REGISTRY_BUILD_LICENSE");
}

#[test]
fn registry_build_author_missing() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join(SOURCE_FILE), r#"{"namespace":"@x","homepage":"https://x.example","license":"MIT"}"#).unwrap();
    std::fs::create_dir_all(d.path().join("guides/g")).unwrap();
    std::fs::write(d.path().join("guides/g/GUIDE.md"), "# g").unwrap();
    assert_eq!(code(&d), "E_REGISTRY_BUILD_AUTHOR");
}

#[test]
fn registry_build_names_and_duplicates() {
    for bad in ["Paper", "paper_popup", "-a", "a--b"] {
        let d = tree(&[(&format!("recipes/{bad}/RECIPE.md"), R)]);
        assert_eq!(code(&d), "E_REGISTRY_BUILD_NAME", "{bad}");
    }
    let d = tree(&[("recipes/a/RECIPE.md", R), ("guides/a/GUIDE.md", R)]);
    assert_eq!(code(&d), "E_REGISTRY_BUILD_DUPLICATE");
}

#[test]
fn registry_build_namespace_rules() {
    for ns in ["sekolah", "@Sekolah", "@mosio", "@a b", ""] {
        let d = tree(&[("recipes/a/RECIPE.md", R)]);
        std::fs::write(
            d.path().join(SOURCE_FILE),
            format!(r#"{{"namespace":"{ns}","homepage":"https://x.example","author":"A","license":"MIT"}}"#),
        )
        .unwrap();
        assert_eq!(code(&d), "E_REGISTRY_BUILD_NAMESPACE", "{ns}");
    }
}

#[test]
fn registry_build_dependencies() {
    let font = ("fonts/kalam/item.json", r#"{"family":"Kalam","faces":[{"path":"fonts/K.woff2"}],"license":"OFL-1.1"}"#);
    let dep = |t: &str| format!(r#"{{"registryDependencies":["{t}"]}}"#);
    let d = tree(&[("recipes/a/RECIPE.md", R), ("recipes/a/item.json", &dep("@sekolahku/nope"))]);
    assert_eq!(code(&d), "E_REGISTRY_BUILD_DEPENDENCY");
    let d = tree(&[("recipes/a/RECIPE.md", R), ("recipes/a/item.json", &dep("@sekolahku/b")), ("guides/b/GUIDE.md", R)]);
    assert_eq!(code(&d), "E_REGISTRY_BUILD_DEPENDENCY", "a guide is not a font");
    let d = tree(&[("recipes/a/RECIPE.md", R), ("recipes/a/item.json", &dep("@sekolahku/kalam")), font]);
    std::fs::write(d.path().join("fonts/kalam/K.woff2"), woff2()).unwrap();
    build(d.path(), None, None).unwrap();
    let d = tree(&[("recipes/a/RECIPE.md", R), ("recipes/a/item.json", &dep("@mosio/font-geist"))]);
    build(d.path(), None, None).unwrap();
}

#[cfg(unix)] // plants a symlink, FIFO or Unix mode
#[test]
fn registry_build_refuses_links_and_escapes() {
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret.md"), "secret").unwrap();
    let d = tree(&[("recipes/a/RECIPE.md", R)]);
    std::os::unix::fs::symlink(outside.path().join("secret.md"), d.path().join("recipes/a/plan.md")).unwrap();
    assert_eq!(code(&d), "E_REGISTRY_BUILD_PATH");
    let d = tree(&[("recipes/a/RECIPE.md", R)]);
    std::os::unix::fs::symlink(outside.path(), d.path().join("recipes/a/example")).unwrap();
    assert_eq!(code(&d), "E_REGISTRY_BUILD_PATH");
    let d = tree(&[("guides/g/GUIDE.md", R)]);
    std::os::unix::fs::symlink(outside.path(), d.path().join("recipes")).unwrap();
    assert_eq!(code(&d), "E_REGISTRY_BUILD_PATH");
    let d = tree(&[]);
    std::fs::create_dir_all(d.path().join("recipes")).unwrap();
    std::os::unix::fs::symlink(outside.path().join("secret.md"), d.path().join("recipes/x.md")).unwrap();
    assert_eq!(code(&d), "E_REGISTRY_BUILD_PATH");
}

#[test]
fn registry_build_size_limits() {
    let d = tree(&[("guides/g/GUIDE.md", R)]);
    std::fs::write(d.path().join("guides/g/big.png"), vec![1u8; regns::MAX_BINARY_FILE + 1]).unwrap();
    assert_eq!(code(&d), "E_REGISTRY_BUILD_SIZE");
    let d = tree(&[("guides/g/GUIDE.md", R)]);
    std::fs::write(d.path().join("guides/g/huge.txt"), vec![b'a'; regns::MAX_BYTES + 1]).unwrap();
    assert_eq!(code(&d), "E_REGISTRY_BUILD_SIZE");
}

#[test]
fn registry_build_scenes_may_not_fetch() {
    for bad in [
        r#"<script src="https://cdn.example/x.js"></script>"#,
        r#"<link rel="stylesheet" href="//cdn.example/a.css">"#,
        r#"<img src='http://x.example/a.png'>"#,
        r#"<div style="background:url(https://x.example/a.png)"></div>"#,
        r#"<style>@import "https://x.example/a.css";</style>"#,
        r#"<script>fetch("/data.json")</script>"#,
        r#"<script>var x = new XMLHttpRequest()</script>"#,
        r#"<script>img.src = "https://x.example/a.png"</script>"#,
    ] {
        let d = tree(&[("scenes/s.html", bad)]);
        assert_eq!(code(&d), "E_REGISTRY_BUILD_NETWORK", "{bad}");
    }
    let ok =
        r#"<svg xmlns="http://www.w3.org/2000/svg"><image href="data:image/png;base64,AAAA"/></svg><a href="https://example.org">link</a>"#;
    let d = tree(&[("scenes/s.html", ok)]);
    build(d.path(), None, None).unwrap();
}

#[test]
fn registry_build_source_errors() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(build(d.path(), None, None).unwrap_err().to_string().split(':').next().unwrap(), "E_REGISTRY_BUILD_SOURCE");
    let d = tree(&[]);
    assert_eq!(code(&d), "E_REGISTRY_BUILD_SOURCE", "no items");
    let d = tree(&[("recipes/a/RECIPE.md", "---\ntitle: x\n# never closed")]);
    assert_eq!(code(&d), "E_REGISTRY_BUILD_SOURCE");
}

#[test]
fn registry_validate_reports_every_problem() {
    let d = tree(&[("recipes/a/RECIPE.md", R), ("recipes/b/RECIPE.md", R)]);
    build(d.path(), None, None).unwrap();
    let out = d.path().join("public/r");
    for n in ["a", "b"] {
        let p = out.join(format!("{n}.json"));
        let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        v["files"][0]["content"] = json!("# tampered");
        v["license"] = json!("CC-BY-NC-4.0");
        std::fs::write(p, v.to_string()).unwrap();
    }
    let v = validate(out.to_str().unwrap()).unwrap();
    assert_eq!(v["ok"], false);
    let codes: Vec<&str> = v["problems"].as_array().unwrap().iter().map(|p| p["code"].as_str().unwrap()).collect();
    assert!(codes.iter().filter(|c| **c == "E_REGISTRY_HASH").count() >= 2, "{codes:?}");
    assert_eq!(codes.iter().filter(|c| **c == "E_REGISTRY_BUILD_LICENSE").count(), 2, "{codes:?}");
    assert!(validate("http://example.com/r").unwrap_err().to_string().starts_with("E_REGISTRY_CONFIG"));
}
