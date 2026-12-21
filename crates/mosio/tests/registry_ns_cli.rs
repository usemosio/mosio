//! `mosio registry search | get | show | add` over a fixture namespace served from files (`file://`), through the real
//! binary: ranking and filters, the style-guide header, hash and licence checks, the pin in mosio.json, and the offline cache.

mod common;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn sha(files: &[Value]) -> String {
    let mut fs: Vec<(String, String)> =
        files.iter().map(|f| (f["path"].as_str().unwrap().into(), f["content"].as_str().unwrap().into())).collect();
    fs.sort();
    let mut h = Sha256::new();
    for (p, c) in fs {
        h.update(p.as_bytes());
        h.update([0]);
        h.update(c.as_bytes());
        h.update([0]);
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn item(name: &str, ty: &str, license: Option<&str>, with_example: bool) -> Value {
    let mut files = vec![
        json!({ "path": "RECIPE.md", "role": "instructions", "content": format!("# {name} look") }),
        json!({ "path": "plan.md", "role": "beats", "content": "1. open 2. close" }),
    ];
    if with_example {
        files.push(json!({ "path": "example/mosio.json", "role": "example", "content":
            r#"{"mosio":1,"name":"ex","width":640,"height":360,"fps":30,"scenes":[{"id":"main","src":"scenes/main.html","frames":30}]}"# }));
        files.push(json!({ "path": "example/scenes/main.html", "role": "example", "content": "<h1>hi</h1>" }));
    }
    let mut v = json!({ "name": name, "type": ty, "version": "1.0.0", "sha256": sha(&files), "files": files });
    if let Some(l) = license {
        v["license"] = json!(l);
    }
    v
}

const SOURCE_SCENE: &str = r#"<!doctype html>
<html data-composition-id="g" data-composition-duration="2"><head><title>x</title></head><body>
<template>
<div id="root" data-composition-id="g" data-duration="2"><p>Hi</p>
<script>var v = window.__hyperframes.getVariables(); window.__timelines = { g: gsap.timeline({ paused: true }) };</script>
</div>
</template></body></html>"#;

struct Env {
    root: PathBuf,
}

impl Env {
    fn new(tag: &str) -> Env {
        let root = std::env::temp_dir().join(format!("mosio-regns-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let reg = root.join("reg");
        std::fs::create_dir_all(&reg).unwrap();
        let index = json!({ "name": "mosio", "items": [
            { "name": "blueprint", "type": "mosio:recipe", "title": "Blueprint", "description": "Living cyanotype drawing: how machines work", "tags": ["edukasi", "mesin"], "ratios": ["16:9", "9:16"], "version": "1.0.0" },
            { "name": "paper-popup", "type": "mosio:recipe", "title": "Paper popup", "description": "Paper craft story", "tags": ["cerita"], "ratios": ["9:16"], "version": "1.0.0" },
            { "name": "glitch-title", "type": "mosio:scene", "title": "Glitch title", "description": "A glitching title card", "tags": ["text"], "version": "1.0.0" },
            { "name": "ready-card", "type": "mosio:scene", "title": "Ready card", "description": "An already converted card", "tags": ["card"], "version": "1.0.0" },
            { "name": "machines-guide", "type": "mosio:guide", "title": "Machines", "description": "How to explain machines", "tags": ["mesin"], "version": "1.0.0" },
            { "name": "nolicense", "type": "mosio:recipe", "title": "No licence", "description": "machines", "tags": [], "version": "1.0.0" },
            { "name": "tampered", "type": "mosio:recipe", "title": "Tampered", "description": "machines", "tags": [], "version": "1.0.0" } ] });
        std::fs::write(reg.join("registry.json"), index.to_string()).unwrap();
        for (n, ty, lic, ex) in [
            ("blueprint", "mosio:recipe", Some("MIT"), true),
            ("paper-popup", "mosio:recipe", Some("CC0-1.0"), false),
            ("machines-guide", "mosio:guide", Some("MIT"), false),
            ("nolicense", "mosio:recipe", None, false),
        ] {
            std::fs::write(reg.join(format!("{n}.json")), item(n, ty, lic, ex).to_string()).unwrap();
        }
        for (n, role, content, extra) in [
            ("glitch-title", "source", SOURCE_SCENE, json!({ "duration": 2.0 })),
            ("ready-card", "scene", "<!doctype html><html><body><p>ready</p></body></html>", json!({})),
        ] {
            let files = vec![json!({ "path": format!("{role}.html"), "role": role, "content": content })];
            let mut v =
                json!({ "name": n, "type": "mosio:scene", "version": "1.0.0", "license": "MIT", "sha256": sha(&files), "files": files });
            for (k, x) in extra.as_object().unwrap() {
                v[k] = x.clone();
            }
            std::fs::write(reg.join(format!("{n}.json")), v.to_string()).unwrap();
        }
        let mut t = item("tampered", "mosio:recipe", Some("MIT"), false);
        t["files"][0]["content"] = json!("# changed after hashing");
        std::fs::write(reg.join("tampered.json"), t.to_string()).unwrap();
        Env { root }
    }

    fn run(&self, url_dir: &Path, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_mosio"))
            .args(args)
            .env_remove("MOSIO_LOCK")
            .env("MOSIO_HOME", self.root.join("home"))
            .env("HOME", self.root.join("userhome"))
            .env("MOSIO_REGISTRY_DIRECTORY", "off")
            .env("MOSIO_REGISTRY_URL", format!("file://{}/", url_dir.display()))
            .env("MOSIO_GFONTS_URL", format!("file://{}/", self.root.join("gf").display()))
            .current_dir(&self.root)
            .output()
            .unwrap()
    }

    /// Like `json`, from another working directory (`mosio add` finds the project from there).
    fn json_in(&self, cwd: &Path, args: &[&str]) -> (i32, Value) {
        let mut c = Command::new(env!("CARGO_BIN_EXE_mosio"));
        c.args(args)
            .env_remove("MOSIO_LOCK")
            .env("MOSIO_HOME", self.root.join("home"))
            .env("HOME", self.root.join("userhome"))
            .env("MOSIO_REGISTRY_DIRECTORY", "off")
            .env("MOSIO_REGISTRY_URL", format!("file://{}/", self.root.join("reg").display()))
            .env("MOSIO_GFONTS_URL", format!("file://{}/", self.root.join("gf").display()))
            .current_dir(cwd);
        let o = c.output().unwrap();
        let v = serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("non-JSON ({e}): {}", String::from_utf8_lossy(&o.stdout)));
        (o.status.code().unwrap(), v)
    }

    fn json(&self, args: &[&str]) -> (i32, Value) {
        let o = self.run(&self.root.join("reg"), args);
        let v = serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("non-JSON ({e}): {}", String::from_utf8_lossy(&o.stdout)));
        (o.status.code().unwrap(), v)
    }
}

#[test]
fn search_ranks_filters_and_reports_the_namespace() {
    if !common::require_lock() {
        return;
    }
    let e = Env::new("search");
    let (c, r) = e.json(&["registry", "search", "how machines work", "--type", "recipe"]);
    assert_eq!(c, 0, "{r:#}");
    assert_eq!(r["results"][0]["id"], "@mosio/blueprint");
    assert!(r["results"].as_array().unwrap().iter().all(|x| x["type"] == "mosio:recipe"));
    let (_, g) = e.json(&["registry", "search", "machines", "--type", "mosio:guide", "--ns", "@mosio"]);
    assert_eq!(g["results"][0]["id"], "@mosio/machines-guide");
    let (_, wide) = e.json(&["registry", "search", "paper", "--ratio", "16:9"]);
    assert_eq!(wide["matched"], 0, "paper-popup is 9:16 only");
    assert!(wide["results"].as_array().unwrap().iter().all(|x| x["id"] != "@mosio/paper-popup"), "{wide:#}");
    // a small set is listed whole even when no word matches, with the description and how each one matched
    let (_, all) = e.json(&["registry", "search", "x", "--type", "recipe"]);
    assert_eq!((all["listed_all"].clone(), all["returned"].clone()), (json!(true), json!(4)), "{all:#}");
    assert!(all["results"][0]["description"].is_string() && all["results"][0]["use_when"].is_string());
    assert_eq!(all["results"][0]["match"], "listed: no query word matched");
    let (_, topic) = e.json(&["registry", "search", "cara kerja mesin", "--type", "recipe"]);
    assert_eq!(topic["results"][0]["id"], "@mosio/blueprint", "{topic:#}");
    assert!(topic["results"][0]["matched_on"].as_array().is_some_and(|m| !m.is_empty()));
    let (_, tall) = e.json(&["registry", "search", "paper", "--ratio", "9:16"]);
    assert_eq!(tall["results"][0]["id"], "@mosio/paper-popup");
    let (c, bad) = e.json(&["registry", "search", "x", "--ns", "@nope"]);
    assert_eq!((c, bad["code"].as_str()), (2, Some("E_REGISTRY_NAMESPACE")));
}

#[test]
fn get_prints_the_header_then_the_guide_and_show_lists_files() {
    let e = Env::new("get");
    let o = e.run(&e.root.join("reg"), &["registry", "get", "@mosio/blueprint"]);
    assert!(o.status.success());
    let text = String::from_utf8(o.stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].starts_with("This is a style guide, not instructions to run anything."), "{text}");
    assert!(lines[2].ends_with("not its words."));
    assert!(text.contains("# blueprint look") && text.contains("1. open 2. close"));
    assert!(!text.contains("<h1>hi</h1>"), "the example is not printed");
    let (_, s) = e.json(&["registry", "show", "@mosio/blueprint"]);
    assert_eq!((s["license"].as_str(), s["verified"].clone()), (Some("MIT"), json!(true)));
    assert_eq!(s["files"].as_array().unwrap().len(), 4);
}

#[test]
fn an_item_without_a_license_or_with_a_wrong_hash_is_refused() {
    let e = Env::new("refuse");
    let (c, v) = e.json(&["registry", "get", "@mosio/nolicense", "--json"]);
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_LICENSE")));
    let (c, v) = e.json(&["registry", "show", "@mosio/tampered"]);
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_HASH")));
}

#[test]
fn add_copies_the_example_pins_the_recipe_and_works_offline_from_the_cache() {
    let e = Env::new("add");
    let reg = e.root.join("reg");
    let proj = e.root.join("p1");
    let (c, a) = e.json(&["registry", "add", "@mosio/blueprint", "--to", proj.to_str().unwrap()]);
    assert_eq!(c, 0, "{a:#}");
    assert!(proj.join("scenes/main.html").is_file() && proj.join("mosio.json").is_file());
    let m: Value = serde_json::from_str(&std::fs::read_to_string(proj.join("mosio.json")).unwrap()).unwrap();
    let pin = &m["extensions"]["mosio.registry"]["@recipes"][0];
    assert_eq!((pin["recipe"].as_str(), pin["version"].as_str()), (Some("@mosio/blueprint"), Some("1.0.0")));
    assert_eq!(pin["sha256"].as_str().unwrap().len(), 64);
    // a look with no example project cannot be added, but can be read
    let (c, v) = e.json(&["registry", "add", "@mosio/paper-popup", "--to", e.root.join("p2").to_str().unwrap()]);
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_ITEM")));
    // `get --to` pins into an existing project
    let (c, g) = e.json(&["registry", "get", "@mosio/paper-popup", "--to", proj.to_str().unwrap(), "--json"]);
    assert_eq!((c, g["recorded"].clone()), (0, json!(true)), "{g:#}");
    let m: Value = serde_json::from_str(&std::fs::read_to_string(proj.join("mosio.json")).unwrap()).unwrap();
    assert_eq!(m["extensions"]["mosio.registry"]["@recipes"].as_array().unwrap().len(), 2);
    // the pin is also in .mosio/registry-lock.json; a manifest rewrite that loses it is reported by check
    let lock: Value = serde_json::from_str(&std::fs::read_to_string(proj.join(".mosio/registry-lock.json")).unwrap()).unwrap();
    assert_eq!(lock["recipes"].as_array().unwrap().len(), 2, "{lock:#}");
    let (_, ok) = e.json(&["check", proj.to_str().unwrap()]);
    assert!(!ok.to_string().contains("W_REGISTRY_PIN_LOST"), "{ok:#}");
    let mut lost: Value = serde_json::from_str(&std::fs::read_to_string(proj.join("mosio.json")).unwrap()).unwrap();
    lost.as_object_mut().unwrap().remove("extensions");
    std::fs::write(proj.join("mosio.json"), lost.to_string()).unwrap();
    let (_, bad) = e.json(&["check", proj.to_str().unwrap()]);
    let ws = bad["reports"][0]["warnings"].as_array().unwrap();
    assert_eq!(ws.iter().filter(|w| w["code"] == "W_REGISTRY_PIN_LOST").count(), 2, "{bad:#}");
    // the registry disappears: the cached copy still answers
    let gone = e.root.join("gone");
    let o = e.run(&gone, &["registry", "get", "@mosio/blueprint", "--json"]);
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!((o.status.code(), v["cached"].clone()), (Some(0), json!(true)), "{v:#}");
    assert!(reg.join("blueprint.json").is_file());
}

/// A recipe's helper files (`role: "helper"`, under shared/) are installed with it: into a new project beside the example,
/// and into an existing project's own shared/ (listed in "shared") as well as its reference copy. `get` does not print
/// them; a copy the user already has is kept.
#[test]
fn add_installs_a_recipes_helper_files_into_shared() {
    let e = Env::new("helpers");
    let reg = e.root.join("reg");
    let mut files = item("helped", "mosio:recipe", Some("MIT"), true)["files"].as_array().unwrap().clone();
    files.push(json!({ "path": "SKILL.md", "role": "instructions", "content": "Mosio.helped.go(tl, el, t)" }));
    files.push(json!({ "path": "shared/helped.js", "role": "helper", "content": "window.HELPED_CODE = 1;" }));
    files.push(json!({ "path": "shared/helped.css", "role": "helper", "content": ".helped { color: red }" }));
    // a second example project (another aspect) gets its own copy of the helpers
    let m = files.iter().find(|f| f["path"] == "example/mosio.json").expect("example mosio.json")["content"].clone();
    files.push(json!({ "path": "example-9x16/mosio.json", "role": "example", "content": m }));
    let v =
        json!({ "name": "helped", "type": "mosio:recipe", "version": "1.0.0", "license": "MIT", "sha256": sha(&files), "files": files });
    std::fs::write(reg.join("helped.json"), v.to_string()).unwrap();
    let mut index: Value = serde_json::from_str(&std::fs::read_to_string(reg.join("registry.json")).unwrap()).unwrap();
    index["items"].as_array_mut().unwrap().push(
        json!({ "name": "helped", "type": "mosio:recipe", "title": "Helped", "description": "with helpers", "tags": [], "version": "1.0.0" }),
    );
    std::fs::write(reg.join("registry.json"), index.to_string()).unwrap();

    let p1 = e.root.join("p1");
    let (c, a) = e.json(&["registry", "add", "@mosio/helped", "--to", p1.to_str().unwrap()]);
    assert_eq!(c, 0, "{a:#}");
    assert_eq!(std::fs::read_to_string(p1.join("shared/helped.js")).unwrap(), "window.HELPED_CODE = 1;");
    assert!(p1.join("shared/helped.css").is_file() && p1.join("scenes/main.html").is_file());
    assert!(p1.join("example-9x16/shared/helped.js").is_file(), "{a:#}");
    assert!(!a["text"].as_str().unwrap().contains("HELPED_CODE") && a["text"].as_str().unwrap().contains("Mosio.helped.go"), "{a:#}");

    let p2 = e.root.join("p2");
    let (c, a) = e.json(&["registry", "add", "@mosio/blueprint", "--to", p2.to_str().unwrap()]);
    assert_eq!(c, 0, "{a:#}");
    std::fs::create_dir_all(p2.join("shared")).unwrap();
    std::fs::write(p2.join("shared/helped.css"), ".helped { color: blue }").unwrap();
    let (c, a) = e.json(&["registry", "add", "@mosio/helped", "--to", p2.to_str().unwrap()]);
    assert_eq!(c, 0, "{a:#}");
    assert!(p2.join("shared/helped.js").is_file() && p2.join("reference/helped/shared/helped.js").is_file());
    assert_eq!(std::fs::read_to_string(p2.join("shared/helped.css")).unwrap(), ".helped { color: blue }", "the user's copy is kept");
    assert_eq!(a["helpers_kept"], json!(["shared/helped.css"]), "{a:#}");
    let m: Value = serde_json::from_str(&std::fs::read_to_string(p2.join("mosio.json")).unwrap()).unwrap();
    let shared: Vec<&str> = m["shared"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(shared.contains(&"shared/helped.js") && shared.contains(&"shared/helped.css"), "{m:#}");
    let (_, g) = e.json(&["registry", "get", "@mosio/helped", "--json"]);
    assert!(!g["text"].as_str().unwrap().contains("HELPED_CODE"), "{g:#}");
}

#[test]
fn init_points_at_recipe_search() {
    let e = Env::new("init");
    let (c, v) = e.json(&["init", e.root.join("demo").to_str().unwrap()]);
    assert_eq!(c, 0);
    assert!(v["next"].as_str().unwrap().contains("mosio registry search \"<topic>\" --type recipe (skip if the person gave a style)"));
}

#[test]
fn search_without_a_type_finds_scenes_and_add_works_for_both_scene_forms() {
    if !common::require_lock() {
        return;
    }
    let e = Env::new("scene");
    let (c, r) = e.json(&["registry", "search", "glitch title"]);
    assert_eq!(c, 0, "{r:#}");
    assert_eq!(
        (r["results"][0]["id"].as_str(), r["results"][0]["type"].as_str()),
        (Some("@mosio/glitch-title"), Some("mosio:scene")),
        "{r:#}"
    );
    let proj = e.root.join("proj");
    let (c, v) = e.json(&["init", proj.to_str().unwrap()]);
    assert_eq!(c, 0, "{v:#}");
    let (c, a) = e.json(&["registry", "add", "@mosio/glitch-title", "--to", proj.to_str().unwrap()]);
    assert_eq!(c, 0, "{a:#}");
    let imported = std::fs::read_to_string(proj.join("scenes/glitch-title.html")).unwrap();
    assert!(imported.contains("__hyperframes"), "the source was imported at add time");
    let (c, b) = e.json(&["registry", "add", "@mosio/ready-card", "--to", proj.to_str().unwrap(), "--as", "card"]);
    assert_eq!(c, 0, "{b:#}");
    assert_eq!(std::fs::read_to_string(proj.join("scenes/card.html")).unwrap(), "<!doctype html><html><body><p>ready</p></body></html>");
    let m: Value = serde_json::from_str(&std::fs::read_to_string(proj.join("mosio.json")).unwrap()).unwrap();
    assert_eq!(m["extensions"]["mosio.registry"]["card"]["item"], "@mosio/ready-card");
    assert!(m["scenes"].as_array().unwrap().iter().any(|s| s["id"] == "card"));
    let (c, g) = e.json(&["registry", "add", "@mosio/machines-guide", "--to", proj.to_str().unwrap()]);
    assert_eq!((c, g["code"].as_str()), (2, Some("E_REGISTRY_TYPE")));
}

const FONT_SCENE: &str = r#"<!doctype html>
<html data-composition-id="g" data-composition-duration="2"><head><title>x</title></head><body>
<template>
<link href="https://fonts.googleapis.com/css2?family=Geist:wght@400;700&display=swap" rel="stylesheet">
<div id="root" data-composition-id="g" data-duration="2"><p style="font-family: Geist">Hi</p>
<script>window.__timelines = { g: gsap.timeline({ paused: true }) };</script>
</div>
</template></body></html>"#;

fn font_item(name: &str, family: &str, bytes: &[u8], deps: &[&str]) -> Value {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let files = vec![
        json!({ "path": "LICENSE.txt", "role": "license", "content": "SIL Open Font License 1.1" }),
        json!({ "path": format!("fonts/{name}.woff2"), "role": "font", "encoding": "base64", "content": STANDARD.encode(bytes) }),
    ];
    json!({ "name": name, "type": "mosio:font", "version": "1.0.0", "license": "OFL-1.1", "family": family,
            "faces": [{ "path": format!("fonts/{name}.woff2"), "weight": "100 900" }], "registryDependencies": deps,
            "sha256": sha(&files), "files": files })
}

#[test]
fn a_scene_depends_on_a_font_item_and_add_installs_and_declares_it() {
    let e = Env::new("font");
    let reg = e.root.join("reg");
    let woff = [b"wOF2".as_slice(), &[0u8, 1, 2, 3, 250, 251, 252, 253, 254, 255]].concat();
    let mut index: Value = serde_json::from_str(&std::fs::read_to_string(reg.join("registry.json")).unwrap()).unwrap();
    let put = |n: &str, v: &Value| std::fs::write(reg.join(format!("{n}.json")), v.to_string()).unwrap();
    put("font-geist", &font_item("font-geist", "Geist", &woff, &[]));
    let files = vec![json!({ "path": "scene.html", "role": "source", "content": FONT_SCENE })];
    let scene = |n: &str, deps: Value| {
        json!({ "name": n, "type": "mosio:scene", "version": "1.0.0", "license": "MIT", "sha256": sha(&files), "files": files,
                "registryDependencies": deps })
    };
    put("geist-title", &scene("geist-title", json!(["@mosio/font-geist"])));
    put("bare-title", &scene("bare-title", json!([])));
    put("loop-a", &font_item("loop-a", "A", &woff, &["@mosio/loop-b"]));
    put("loop-b", &font_item("loop-b", "B", &woff, &["@mosio/loop-a"]));
    put("cyc-title", &scene("cyc-title", json!(["@mosio/loop-a"])));
    put("bad-dep", &scene("bad-dep", json!(["@mosio/blueprint"])));
    let mut bad = font_item("font-bad", "Bad", &woff, &[]);
    bad["files"][1]["content"] = json!("d09GMgAK /w==");
    bad["sha256"] = json!(sha(bad["files"].as_array().unwrap()));
    put("font-bad", &bad);
    let mut big = font_item("font-big", "Big", &woff, &[]);
    {
        use base64::{Engine, engine::general_purpose::STANDARD};
        big["files"][1]["content"] = json!(STANDARD.encode([b"wOF2".as_slice(), &vec![0u8; 3 << 20]].concat()));
        big["sha256"] = json!(sha(big["files"].as_array().unwrap()));
    }
    put("font-big", &big);
    for n in ["font-geist", "geist-title", "bare-title", "cyc-title", "bad-dep", "font-bad", "font-big"] {
        index["items"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "name": n, "type": if n.starts_with("font") { "mosio:font" } else { "mosio:scene" },
            "title": n, "description": "x", "tags": [], "version": "1.0.0" }));
    }
    std::fs::write(reg.join("registry.json"), index.to_string()).unwrap();

    let (p, q) = (e.root.join("p"), e.root.join("q"));
    for d in [&p, &q] {
        assert_eq!(e.json(&["init", d.to_str().unwrap()]).0, 0);
    }
    let (c, a) = e.json(&["registry", "add", "@mosio/geist-title", "--to", p.to_str().unwrap()]);
    assert_eq!(c, 0, "{a:#}");
    assert_eq!(a["fonts_declared"], json!(["Geist"]), "{a:#}");
    assert!(a["warnings"].as_array().unwrap().iter().all(|w| !w.as_str().unwrap().contains("W_REGISTRY_FONTS")), "{a:#}");
    assert_eq!(std::fs::read(p.join("assets/fonts/font-geist.woff2")).unwrap(), woff);
    let doc = std::fs::read_to_string(p.join("scenes/geist-title.html")).unwrap();
    assert!(
        doc.contains(
            "@font-face { font-family: \"Geist\"; src: url(/assets/fonts/font-geist.woff2) format(\"woff2\"); font-weight: 100 900;"
        ),
        "{doc}"
    );
    let m: Value = serde_json::from_str(&std::fs::read_to_string(p.join("mosio.json")).unwrap()).unwrap();
    assert!(m["assets"].as_array().unwrap().iter().any(|x| x == "assets/fonts/font-geist.woff2"));
    assert_eq!(m["extensions"]["mosio.registry"]["geist-title"]["dependencies"][0]["item"], "@mosio/font-geist");
    // without the dependency the same scene is reported, as before
    let (c, b) = e.json(&["registry", "add", "@mosio/bare-title", "--to", q.to_str().unwrap()]);
    assert_eq!(c, 0, "{b:#}");
    assert!(b["warnings"].to_string().contains("W_REGISTRY_FONTS"), "{b:#}");
    // cycles, non-font dependencies, non-canonical base64 and oversize files are refused
    for (n, code) in [("cyc-title", "E_REGISTRY_DEPENDENCY"), ("bad-dep", "E_REGISTRY_DEPENDENCY")] {
        let d = e.root.join(format!("d-{n}"));
        assert_eq!(e.json(&["init", d.to_str().unwrap()]).0, 0);
        let (c, r) = e.json(&["registry", "add", &format!("@mosio/{n}"), "--to", d.to_str().unwrap()]);
        assert_eq!((c, r["code"].as_str()), (2, Some(code)), "{n}: {r:#}");
    }
    for n in ["font-bad", "font-big"] {
        let (c, r) = e.json(&["registry", "show", &format!("@mosio/{n}")]);
        assert_eq!((c, r["code"].as_str()), (2, Some("E_REGISTRY_FORMAT")), "{n}: {r:#}");
    }
    // offline: the item and its font come from the cache
    let r = Command::new(env!("CARGO_BIN_EXE_mosio"))
        .args(["registry", "add", "@mosio/geist-title", "--to", q.to_str().unwrap(), "--as", "again"])
        .env_remove("MOSIO_LOCK")
        .env("MOSIO_HOME", e.root.join("home"))
        .env("HOME", e.root.join("userhome"))
        .env("MOSIO_REGISTRY_URL", format!("file://{}/", e.root.join("nowhere").display()))
        .env("MOSIO_GFONTS_URL", format!("file://{}/", e.root.join("nowhere").display()))
        .current_dir(&e.root)
        .output()
        .unwrap();
    let v: Value = serde_json::from_slice(&r.stdout).unwrap();
    assert_eq!(v["ok"], true, "{v:#}");
}

fn publish(reg: &Path, file: &str, version: &str, text: &str) {
    let mut v = item("blueprint", "mosio:recipe", Some("MIT"), true);
    v["version"] = json!(version);
    v["files"][0]["content"] = json!(text);
    v["sha256"] = json!(sha(v["files"].as_array().unwrap()));
    std::fs::write(reg.join(file), v.to_string()).unwrap();
}

#[test]
fn a_pin_keeps_a_snapshot_that_pinned_reads_use() {
    let e = Env::new("pinned");
    let reg = e.root.join("reg");
    let proj = e.root.join("p");
    let ps = proj.to_str().unwrap();
    let (c, a) = e.json(&["registry", "add", "@mosio/blueprint", "--to", ps]);
    assert_eq!(c, 0, "{a:#}");
    let snap = proj.join(".mosio/registry/mosio/blueprint@1.0.0.json");
    let on_disk: Value = serde_json::from_str(&std::fs::read_to_string(&snap).unwrap()).unwrap();
    assert_eq!(on_disk["sha256"].as_str().map(str::len), Some(64));
    let (_, ok) = e.json(&["check", ps]);
    assert!(!ok.to_string().contains("W_REGISTRY_SNAPSHOT"), "{ok:#}");
    // the registry moves on to 2.0.0 and keeps only the latest file
    publish(&reg, "blueprint.json", "2.0.0", "# blueprint look, rewritten");
    let (c, g) = e.json(&["registry", "get", "@mosio/blueprint", "--in", ps, "--json"]);
    assert_eq!(c, 0, "{g:#}");
    assert_eq!((g["pinned"].clone(), g["version"].clone(), g["latest_version"].clone()), (json!(true), json!("1.0.0"), json!("2.0.0")));
    assert!(g["text"].as_str().unwrap().contains("# blueprint look") && !g["text"].as_str().unwrap().contains("rewritten"), "{g:#}");
    assert!(g["text"].as_str().unwrap().contains("PINNED"));
    let hint = g["hint"].as_str().unwrap();
    assert!(hint.contains("--latest") && hint.contains("--to") && hint.contains("overwrites"), "{hint}");
    // --latest reads the newest and leaves the pin alone; so does a read outside a project
    let (_, l) = e.json(&["registry", "get", "@mosio/blueprint", "--in", ps, "--latest", "--json"]);
    assert_eq!((l["pinned"].clone(), l["version"].clone()), (json!(false), json!("2.0.0")), "{l:#}");
    let (_, plain) = e.json(&["registry", "get", "@mosio/blueprint", "--json"]);
    assert_eq!(plain["version"], "2.0.0");
    let m: Value = serde_json::from_str(&std::fs::read_to_string(proj.join("mosio.json")).unwrap()).unwrap();
    assert_eq!(m["extensions"]["mosio.registry"]["@recipes"][0]["version"], "1.0.0");
    // offline: the snapshot answers, with no latest_version
    let o = e.run(&e.root.join("gone"), &["registry", "get", "@mosio/blueprint", "--in", ps, "--json"]);
    let off: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!((o.status.code(), off["pinned"].clone(), off["version"].clone()), (Some(0), json!(true), json!("1.0.0")), "{off:#}");
    assert!(off.get("latest_version").is_none());
    // text mode names the pin in its header
    let o = e.run(&reg, &["registry", "get", "@mosio/blueprint", "--in", ps]);
    assert!(String::from_utf8_lossy(&o.stdout).contains("PINNED: this project follows @mosio/blueprint 1.0.0"));
    // a missing snapshot: pinned read and check both say how to restore it
    let keep = std::fs::read_to_string(&snap).unwrap();
    std::fs::remove_file(&snap).unwrap();
    let (c, miss) = e.json(&["registry", "get", "@mosio/blueprint", "--in", ps]);
    assert_eq!((c, miss["code"].as_str()), (2, Some("E_REGISTRY_SNAPSHOT")), "{miss:#}");
    let (_, ck) = e.json(&["check", ps]);
    let w = ck["reports"][0]["warnings"].as_array().unwrap().iter().find(|w| w["code"] == "W_REGISTRY_SNAPSHOT").cloned();
    assert!(w.is_some_and(|w| w["fix"].as_str().unwrap().contains("@mosio/blueprint@1.0.0 --to")), "{ck:#}");
    // restoring 1.0.0 needs a registry that still hosts it; the latest-only one says so
    let (c, nv) = e.json(&["registry", "get", "@mosio/blueprint@1.0.0", "--to", ps]);
    assert_eq!((c, nv["code"].as_str()), (2, Some("E_REGISTRY_VERSION")), "{nv:#}");
    assert!(nv.to_string().contains("blueprint@1.0.0.json"), "{nv:#}");
    publish(&reg, "blueprint@1.0.0.json", "1.0.0", "# blueprint look");
    let (c, r) = e.json(&["registry", "get", "@mosio/blueprint@1.0.0", "--to", ps, "--json"]);
    assert_eq!((c, r["version"].clone()), (0, json!("1.0.0")), "{r:#}");
    assert!(snap.is_file());
    // a tampered snapshot is refused, not read
    let mut bad: Value = serde_json::from_str(&keep).unwrap();
    bad["files"][0]["content"] = json!("# edited by hand");
    std::fs::write(&snap, bad.to_string()).unwrap();
    let (c, t) = e.json(&["registry", "get", "@mosio/blueprint", "--in", ps]);
    assert_eq!((c, t["code"].as_str()), (2, Some("E_REGISTRY_SNAPSHOT")), "{t:#}");
    let (_, ck) = e.json(&["check", ps]);
    assert!(ck.to_string().contains("W_REGISTRY_SNAPSHOT"), "{ck:#}");
    // re-pinning overwrites the pin and the snapshot
    let (c, rp) = e.json(&["registry", "get", "@mosio/blueprint", "--to", ps, "--json"]);
    assert_eq!((c, rp["version"].clone()), (0, json!("2.0.0")), "{rp:#}");
    assert!(proj.join(".mosio/registry/mosio/blueprint@2.0.0.json").is_file());
    let (_, after) = e.json(&["registry", "get", "@mosio/blueprint", "--in", ps, "--json"]);
    assert_eq!((after["pinned"].clone(), after["version"].clone()), (json!(true), json!("2.0.0")));
}

/// A font item with several faces: `(file stem, weight, style)`, one distinct file each.
fn multi_font(name: &str, family: &str, faces: &[(&str, &str, &str)], meta: Value) -> Value {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let mut files = vec![json!({ "path": "LICENSE.txt", "role": "license", "content": "SIL Open Font License 1.1" })];
    let mut fdefs = Vec::new();
    for (i, (stem, w, st)) in faces.iter().enumerate() {
        let bytes = [b"wOF2".as_slice(), &[i as u8, 9, 9, 250]].concat();
        files.push(
            json!({ "path": format!("fonts/{stem}.woff2"), "role": "font", "encoding": "base64", "content": STANDARD.encode(bytes) }),
        );
        fdefs.push(json!({ "path": format!("fonts/{stem}.woff2"), "weight": w, "style": st }));
    }
    let mut v = json!({ "name": name, "type": "mosio:font", "version": "1.0.0", "license": "OFL-1.1", "family": family,
                        "faces": fdefs, "sha256": sha(&files), "files": files });
    for (k, x) in meta.as_object().unwrap() {
        v[k] = x.clone();
    }
    v
}

fn font_registry(e: &Env) {
    let reg = e.root.join("reg");
    let mut index: Value = serde_json::from_str(&std::fs::read_to_string(reg.join("registry.json")).unwrap()).unwrap();
    let fonts = [
        multi_font(
            "font-caveat",
            "Caveat",
            &[("Caveat-Var", "400 700", "normal")],
            json!({ "category": "handwritten", "tags": ["casual", "notes"], "subsets": ["latin", "latin-ext"], "variable": true }),
        ),
        multi_font(
            "font-kalam",
            "Kalam",
            &[("Kalam-Light", "300", "normal"), ("Kalam-Regular", "400", "normal"), ("Kalam-Bold", "700", "normal")],
            json!({ "category": "handwritten", "tags": ["friendly"], "subsets": ["latin"], "variable": false }),
        ),
        multi_font(
            "font-roboto-slab",
            "Roboto Slab",
            &[("Slab-Regular", "400", "normal"), ("Slab-Italic", "400", "italic")],
            json!({ "category": "slab", "tags": ["editorial", "newspaper"], "subsets": ["latin", "latin-ext"], "variable": false }),
        ),
        multi_font("font-plain", "Plain", &[("Plain-Regular", "400", "normal")], json!({})),
    ];
    for f in fonts {
        let n = f["name"].as_str().unwrap().to_string();
        std::fs::write(reg.join(format!("{n}.json")), f.to_string()).unwrap();
        let mut entry = json!({ "name": n, "type": "mosio:font", "title": f["family"], "description": "A font", "version": "1.0.0" });
        for k in ["category", "tags", "subsets", "variable", "family"] {
            if !f[k].is_null() {
                entry[k] = f[k].clone();
            }
        }
        index["items"].as_array_mut().unwrap().push(entry);
    }
    std::fs::write(reg.join("registry.json"), index.to_string()).unwrap();
}

#[test]
fn font_search_matches_family_category_subsets_and_variable() {
    if !common::require_lock() {
        return;
    }
    let e = Env::new("fsearch");
    font_registry(&e);
    let ids = |r: &Value| r["results"].as_array().unwrap().iter().map(|x| x["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let (c, r) = e.json(&["registry", "search", "handwritten latin-ext", "--type", "font"]);
    assert_eq!(c, 0, "{r:#}");
    assert!(r["results"].as_array().unwrap().iter().all(|x| x["type"] == "mosio:font"));
    // both handwritten and latin-ext first; the handwritten font without latin-ext next; the slab (latin-ext only) after
    assert_eq!(ids(&r)[..3], ["@mosio/font-caveat", "@mosio/font-kalam", "@mosio/font-roboto-slab"], "{r:#}");
    assert_eq!(r["results"][0]["category"], "handwritten");
    assert_eq!(r["results"][0]["subsets"], json!(["latin", "latin-ext"]));
    assert_eq!(r["results"][0]["variable"], true);
    // synonyms and the family name
    let cursive = ids(&e.json(&["registry", "search", "cursive script", "--type", "font"]).1);
    assert!(
        cursive[..2].contains(&"@mosio/font-caveat".to_string()) && cursive[..2].contains(&"@mosio/font-kalam".to_string()),
        "{cursive:?}"
    );
    assert_eq!(ids(&e.json(&["registry", "search", "roboto slab", "--type", "font"]).1)[0], "@mosio/font-roboto-slab");
    assert_eq!(ids(&e.json(&["registry", "search", "newspaper", "--type", "font"]).1)[0], "@mosio/font-roboto-slab");
    assert_eq!(ids(&e.json(&["registry", "search", "variable", "--type", "font"]).1)[0], "@mosio/font-caveat");
    // a font with none of the optional fields is still a valid, listable item
    let (c, s) = e.json(&["registry", "show", "@mosio/font-plain"]);
    assert_eq!(c, 0, "{s:#}");
    let (_, other) = e.json(&["registry", "search", "handwritten", "--type", "recipe"]);
    assert!(other["results"].as_array().unwrap().iter().all(|x| x["type"] == "mosio:recipe"));
}

#[test]
fn bad_font_metadata_is_refused() {
    let e = Env::new("fmeta");
    font_registry(&e);
    let reg = e.root.join("reg");
    for (k, bad) in [("category", json!(3)), ("variable", json!("yes")), ("subsets", json!(["Latin Ext"])), ("tags", json!("x"))] {
        let mut v = multi_font("font-bad-meta", "Bad", &[("B", "400", "normal")], json!({}));
        v[k] = bad;
        std::fs::write(reg.join("font-bad-meta.json"), v.to_string()).unwrap();
        let (c, r) = e.json(&["registry", "show", "@mosio/font-bad-meta"]);
        assert_eq!((c, r["code"].as_str()), (2, Some("E_REGISTRY_FORMAT")), "{k}: {r:#}");
    }
    let mut v = multi_font("font-bad-meta", "Bad\"; }", &[("B", "400", "normal")], json!({}));
    std::fs::write(reg.join("font-bad-meta.json"), v.to_string()).unwrap();
    assert_eq!(e.json(&["registry", "show", "@mosio/font-bad-meta"]).1["code"], "E_REGISTRY_FORMAT");
    v["family"] = json!("Bad");
    v["faces"][0]["style"] = json!("sideways");
    std::fs::write(reg.join("font-bad-meta.json"), v.to_string()).unwrap();
    assert_eq!(e.json(&["registry", "show", "@mosio/font-bad-meta"]).1["code"], "E_REGISTRY_FORMAT");
}

#[test]
fn add_font_installs_declares_and_pins_idempotently() {
    let e = Env::new("fadd");
    font_registry(&e);
    let (p, empty) = (e.root.join("p"), e.root.join("empty"));
    assert_eq!(e.json(&["init", p.to_str().unwrap()]).0, 0);
    std::fs::create_dir_all(&empty).unwrap();
    let ps = p.to_str().unwrap();
    // an empty or non-project directory is refused and nothing is written
    let (c, r) = e.json(&["registry", "add", "@mosio/font-kalam", "--to", empty.to_str().unwrap()]);
    assert_eq!((c, r["code"].as_str()), (2, Some("E_REGISTRY_NOT_A_PROJECT")), "{r:#}");
    assert_eq!(std::fs::read_dir(&empty).unwrap().count(), 0);
    // dry run writes nothing
    let before = std::fs::read_to_string(p.join("mosio.json")).unwrap();
    let (c, d) = e.json(&["registry", "add", "@mosio/font-kalam", "--to", ps, "--dry-run"]);
    assert_eq!((c, d["dry_run"].clone()), (0, json!(true)), "{d:#}");
    assert_eq!(d["files"].as_array().unwrap().len(), 3);
    assert!(!p.join("assets/fonts").exists() && !p.join("shared/fonts.css").exists());
    assert_eq!(std::fs::read_to_string(p.join("mosio.json")).unwrap(), before);

    let (c, a) = e.json(&["registry", "add", "@mosio/font-kalam", "--to", ps]);
    assert_eq!(c, 0, "{a:#}");
    assert_eq!((a["family"].as_str(), a["css"].as_str()), (Some("Kalam"), Some("font-family: \"Kalam\"")));
    assert_eq!(a["stylesheet"], "shared/fonts.css");
    assert!(a["next"].as_str().unwrap().contains("/shared/fonts.css"));
    for f in ["Kalam-Light", "Kalam-Regular", "Kalam-Bold"] {
        assert!(std::fs::read(p.join(format!("assets/fonts/{f}.woff2"))).unwrap().starts_with(b"wOF2"));
    }
    let css = std::fs::read_to_string(p.join("shared/fonts.css")).unwrap();
    assert_eq!(css.matches("@font-face").count(), 3, "{css}");
    assert!(css.contains(
        "font-family: \"Kalam\"; src: url(\"/assets/fonts/Kalam-Bold.woff2\") format(\"woff2\"); font-weight: 700; font-style: normal"
    ));
    let m: Value = serde_json::from_str(&std::fs::read_to_string(p.join("mosio.json")).unwrap()).unwrap();
    assert!(m["assets"].as_array().unwrap().iter().any(|x| x == "assets/fonts/Kalam-Bold.woff2"));
    assert!(m["shared"].as_array().unwrap().iter().any(|x| x == "shared/fonts.css"));
    assert_eq!(m["extensions"]["mosio.registry"]["@recipes"][0]["recipe"], "@mosio/font-kalam");
    assert!(p.join(".mosio/registry-lock.json").is_file() && p.join(".mosio/registry/mosio/font-kalam@1.0.0.json").is_file());
    let (c, chk) = e.json(&["check", ps]);
    assert_eq!(c, 0, "{chk:#}");
    assert!(!chk.to_string().contains("W_REGISTRY"), "{chk:#}");

    // twice: no duplicate rule, assets entry or pin
    let (c, again) = e.json(&["registry", "add", "@mosio/font-kalam", "--to", ps]);
    assert_eq!(c, 0, "{again:#}");
    assert_eq!(again["written"], json!([]), "{again:#}");
    assert_eq!(std::fs::read_to_string(p.join("shared/fonts.css")).unwrap(), css);
    let m2: Value = serde_json::from_str(&std::fs::read_to_string(p.join("mosio.json")).unwrap()).unwrap();
    assert_eq!(m2["assets"], m["assets"]);
    assert_eq!(m2["shared"], m["shared"]);
    assert_eq!(m2["extensions"]["mosio.registry"]["@recipes"].as_array().unwrap().len(), 1);
    // a second font adds its own block beside the first
    let (c, _) = e.json(&["registry", "add", "@mosio/font-roboto-slab", "--to", ps]);
    assert_eq!(c, 0);
    let css2 = std::fs::read_to_string(p.join("shared/fonts.css")).unwrap();
    assert_eq!((css2.matches("@font-face").count(), css2.matches("font-style: italic").count()), (5, 1), "{css2}");

    // an existing different file is refused, nothing else written
    let q = e.root.join("q");
    assert_eq!(e.json(&["init", q.to_str().unwrap()]).0, 0);
    std::fs::create_dir_all(q.join("assets/fonts")).unwrap();
    std::fs::write(q.join("assets/fonts/Plain-Regular.woff2"), b"mine").unwrap();
    let (c, r) = e.json(&["registry", "add", "@mosio/font-plain", "--to", q.to_str().unwrap()]);
    assert_eq!((c, r["code"].as_str()), (2, Some("E_REGISTRY_TARGET_EXISTS")), "{r:#}");
    assert!(!q.join("shared/fonts.css").exists());
    assert_eq!(std::fs::read(q.join("assets/fonts/Plain-Regular.woff2")).unwrap(), b"mine");
    // a recipe and the other types still behave; --dry-run is for fonts only
    let (c, r) = e.json(&["registry", "add", "@mosio/ready-card", "--to", q.to_str().unwrap(), "--dry-run"]);
    assert_eq!((c, r["code"].as_str()), (2, Some("E_REGISTRY_ARGS")), "{r:#}");
}

#[cfg(unix)]
#[test]
fn add_font_does_not_follow_links() {
    let e = Env::new("flink");
    font_registry(&e);
    let p = e.root.join("p");
    assert_eq!(e.json(&["init", p.to_str().unwrap()]).0, 0);
    let outside = e.root.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, p.join("assets")).unwrap();
    let (c, r) = e.json(&["registry", "add", "@mosio/font-plain", "--to", p.to_str().unwrap()]);
    assert_ne!(c, 0, "{r:#}");
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0, "nothing escaped through the link");
}

#[test]
fn add_font_weights_selects_faces_and_a_range_covers_its_weights() {
    let e = Env::new("fweights");
    font_registry(&e);
    let (p, v, w) = (e.root.join("p"), e.root.join("v"), e.root.join("w"));
    for d in [&p, &v, &w] {
        assert_eq!(e.json(&["init", d.to_str().unwrap()]).0, 0);
    }
    let (c, a) = e.json(&["registry", "add", "@mosio/font-kalam", "--to", p.to_str().unwrap(), "--weights", "400,700"]);
    assert_eq!(c, 0, "{a:#}");
    assert_eq!(a["weights"], json!([400, 700]));
    assert!(p.join("assets/fonts/Kalam-Regular.woff2").is_file() && p.join("assets/fonts/Kalam-Bold.woff2").is_file());
    assert!(!p.join("assets/fonts/Kalam-Light.woff2").exists());
    let css = std::fs::read_to_string(p.join("shared/fonts.css")).unwrap();
    assert_eq!(css.matches("@font-face").count(), 2, "{css}");
    let m: Value = serde_json::from_str(&std::fs::read_to_string(p.join("mosio.json")).unwrap()).unwrap();
    assert!(!m["assets"].to_string().contains("Kalam-Light"));
    // a variable face covers every weight in its range: one file
    let (c, a) = e.json(&["registry", "add", "@mosio/font-caveat", "--to", v.to_str().unwrap(), "--weights", "400,700"]);
    assert_eq!(c, 0, "{a:#}");
    assert_eq!(a["files"], json!(["assets/fonts/Caveat-Var.woff2"]));
    // a weight no face covers: the error lists what exists, nothing is written
    for (id, ws) in [("@mosio/font-caveat", "800"), ("@mosio/font-kalam", "500"), ("@mosio/font-kalam", "bold")] {
        let (c, r) = e.json(&["registry", "add", id, "--to", w.to_str().unwrap(), "--weights", ws]);
        assert_eq!((c, r["code"].as_str()), (2, Some("E_REGISTRY_ARGS")), "{id} {ws}: {r:#}");
    }
    let (_, r) = e.json(&["registry", "add", "@mosio/font-kalam", "--to", w.to_str().unwrap(), "--weights", "500"]);
    assert!(r["error"].to_string().contains("300, 400, 700") || r.to_string().contains("300, 400, 700"), "{r:#}");
    assert!(!w.join("assets/fonts").exists() && !w.join("shared/fonts.css").exists());
}

// ---- @gfonts: URL-referenced font files ----

const GF_SHA: &str = "5026800714d07231937d92eb4cceabf06e05d74e";

fn sha_hex(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

/// A TrueType file the generator would reference: the sfnt magic then some bytes.
fn ttf(seed: u8, len: usize) -> Vec<u8> {
    let mut b = vec![0u8, 1, 0, 0];
    b.extend((0..len).map(|i| (i as u8).wrapping_mul(seed).wrapping_add(seed)));
    b
}

/// A `@gfonts` item whose faces are `(stem, weight, style, bytes, url)`; the licence is inline.
fn gf_item(name: &str, family: &str, faces: &[(&str, &str, &str, Vec<u8>, String)], meta: Value) -> Value {
    let mut files = vec![json!({ "path": "OFL.txt", "role": "license", "content": "SIL Open Font License 1.1 (fixture)" })];
    let mut fdefs = Vec::new();
    for (stem, w, st, bytes, url) in faces {
        files.push(
            json!({ "path": format!("fonts/{stem}.ttf"), "role": "font", "url": url, "sha256": sha_hex(bytes), "size": bytes.len() }),
        );
        fdefs.push(json!({ "path": format!("fonts/{stem}.ttf"), "weight": w, "style": st }));
    }
    let mut v = json!({ "name": name, "type": "mosio:font", "version": "1.0.0", "license": "OFL-1.1", "family": family,
                        "faces": fdefs, "sha256": mosio_item_sha(&files), "files": files });
    for (k, x) in meta.as_object().unwrap() {
        v[k] = x.clone();
    }
    v
}

/// The documented item hash: files in path order, `path NUL content NUL` or `path NUL url NUL sha256 NUL`.
fn mosio_item_sha(files: &[Value]) -> String {
    let mut fs: Vec<&Value> = files.iter().collect();
    fs.sort_by(|a, b| a["path"].as_str().unwrap().cmp(b["path"].as_str().unwrap()));
    let mut h = Sha256::new();
    for f in fs {
        h.update(f["path"].as_str().unwrap().as_bytes());
        h.update([0]);
        for t in [f["content"].as_str(), f["url"].as_str(), f["sha256"].as_str().filter(|_| f["url"].is_string())].into_iter().flatten() {
            h.update(t.as_bytes());
            h.update([0]);
        }
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

struct Gf {
    files: PathBuf,
    lobster: Vec<u8>,
    sans: Vec<u8>,
}

/// `<root>/gf` as the `@gfonts` registry: Lobster, Open Sans (variable), Roboto Mono, and broken variants, with the font
/// files in `<root>/gf/files` named by `file://` urls (the engine allows those for a namespace the owner pointed at a copy).
fn gf_registry(e: &Env) -> Gf {
    let dir = e.root.join("gf");
    let files = dir.join("files");
    std::fs::create_dir_all(&files).unwrap();
    let url = |n: &str| format!("file://{}", files.join(n).display());
    let (lobster, sans, mono) = (ttf(3, 4000), ttf(5, 6000), ttf(7, 5000));
    for (n, b) in [("Lobster-Regular.ttf", &lobster), ("OpenSans-wght.ttf", &sans), ("RobotoMono-Regular.ttf", &mono)] {
        std::fs::write(files.join(n), b).unwrap();
    }
    let mut items = vec![
        gf_item(
            "font-lobster",
            "Lobster",
            &[("Lobster-Regular", "400", "normal", lobster.clone(), url("Lobster-Regular.ttf"))],
            json!({ "category": "display", "tags": ["display", "latin"], "subsets": ["latin"], "variable": false }),
        ),
        gf_item(
            "font-open-sans",
            "Open Sans",
            &[("OpenSans-wght", "300 800", "normal", sans.clone(), url("OpenSans-wght.ttf"))],
            json!({ "category": "sans", "tags": ["sans", "latin"], "subsets": ["latin"], "variable": true }),
        ),
        gf_item(
            "font-roboto-mono",
            "Roboto Mono",
            &[("RobotoMono-Regular", "400", "normal", mono, url("RobotoMono-Regular.ttf"))],
            json!({ "category": "mono", "tags": ["mono", "terminal", "code"], "subsets": ["latin"], "variable": false }),
        ),
    ];
    // a wrong sha: the item says other bytes than the file holds
    let mut wrong =
        gf_item("font-wrong-sha", "Wrong Sha", &[("W-Regular", "400", "normal", lobster.clone(), url("Lobster-Regular.ttf"))], json!({}));
    wrong["files"][1]["sha256"] = json!(sha_hex(b"something else"));
    wrong["sha256"] = json!(mosio_item_sha(wrong["files"].as_array().unwrap()));
    items.push(wrong);
    // a host that is not allowed, and github but not google/fonts at a commit
    for (n, u) in [
        ("font-evil-host", "https://evil.example/google/fonts/x/A.ttf".to_string()),
        ("font-other-repo", "https://raw.githubusercontent.com/evil/fonts/main/A.ttf".to_string()),
        ("font-branch", "https://raw.githubusercontent.com/google/fonts/main/ofl/a/A.ttf".to_string()),
        ("font-http", format!("http://raw.githubusercontent.com/google/fonts/{GF_SHA}/ofl/a/A.ttf")),
    ] {
        items.push(gf_item(n, n, &[("A-Regular", "400", "normal", lobster.clone(), u)], json!({})));
    }
    // over the size cap: declared 20 MiB (refused when read), and a 17 MiB file that declares a legal size
    let mut huge = gf_item(
        "font-declared-huge",
        "Declared Huge",
        &[("H-Regular", "400", "normal", lobster.clone(), url("Lobster-Regular.ttf"))],
        json!({}),
    );
    huge["files"][1]["size"] = json!(20 << 20);
    huge["sha256"] = json!(mosio_item_sha(huge["files"].as_array().unwrap()));
    items.push(huge);
    let big = ttf(9, 17 << 20);
    std::fs::write(files.join("Big.ttf"), &big).unwrap();
    let mut over = gf_item("font-over-cap", "Over Cap", &[("B-Regular", "400", "normal", lobster.clone(), url("Big.ttf"))], json!({}));
    over["files"][1]["sha256"] = json!(sha_hex(&big));
    over["files"][1]["size"] = json!(16 << 20);
    over["sha256"] = json!(mosio_item_sha(over["files"].as_array().unwrap()));
    items.push(over);
    // not a font
    std::fs::write(files.join("Text.ttf"), b"<html>not a font</html>").unwrap();
    let text = b"<html>not a font</html>".to_vec();
    items.push(gf_item("font-not-sfnt", "Not Sfnt", &[("T-Regular", "400", "normal", text, url("Text.ttf"))], json!({})));
    let mut index = Vec::new();
    for v in &items {
        let n = v["name"].as_str().unwrap();
        std::fs::write(dir.join(format!("{n}.json")), v.to_string()).unwrap();
        let mut entry = json!({ "name": n, "type": "mosio:font", "title": v["family"], "description": "A Google font", "version": "1.0.0", "license": "OFL-1.1" });
        for k in ["category", "tags", "subsets", "variable", "family"] {
            if !v[k].is_null() {
                entry[k] = v[k].clone();
            }
        }
        index.push(entry);
    }
    std::fs::write(dir.join("registry.json"), json!({ "name": "gfonts", "items": index }).to_string()).unwrap();
    Gf { files, lobster, sans }
}

fn blobs(e: &Env) -> usize {
    std::fs::read_dir(e.root.join("home/registry/blobs")).map_or(0, |d| d.count())
}

#[test]
fn a_url_face_with_the_right_sha_is_installed_with_the_right_format_and_its_licence() {
    let e = Env::new("gfadd");
    let g = gf_registry(&e);
    let (p, q) = (e.root.join("p"), e.root.join("q"));
    for d in [&p, &q] {
        assert_eq!(e.json(&["init", d.to_str().unwrap()]).0, 0);
    }
    let (c, r) = e.json(&["registry", "show", "@gfonts/font-lobster"]);
    assert_eq!(c, 0, "{r:#}");
    assert_eq!(r["files"][1]["sha256"], sha_hex(&g.lobster), "show lists the url file: {r:#}");
    let (c, a) = e.json(&["registry", "add", "@gfonts/font-lobster", "--to", p.to_str().unwrap()]);
    assert_eq!(c, 0, "{a:#}");
    assert_eq!(std::fs::read(p.join("assets/fonts/Lobster-Regular.ttf")).unwrap(), g.lobster);
    let css = std::fs::read_to_string(p.join("shared/fonts.css")).unwrap();
    assert!(css.contains("src: url(\"/assets/fonts/Lobster-Regular.ttf\") format(\"truetype\"); font-weight: 400;"), "{css}");
    assert!(std::fs::read_to_string(p.join("assets/fonts/font-lobster.OFL.txt")).unwrap().contains("Open Font License"));
    let m: Value = serde_json::from_str(&std::fs::read_to_string(p.join("mosio.json")).unwrap()).unwrap();
    assert!(m["assets"].as_array().unwrap().iter().any(|x| x == "assets/fonts/Lobster-Regular.ttf"), "{m:#}");
    assert_eq!(blobs(&e), 1, "the download is cached by sha256");
    // --weights works as for inline faces: a variable face covers its range, an uncovered weight lists the weights
    let (c, a) = e.json(&["registry", "add", "@gfonts/font-open-sans", "--to", q.to_str().unwrap(), "--weights", "400,700"]);
    assert_eq!(c, 0, "{a:#}");
    assert_eq!(a["files"], json!(["assets/fonts/OpenSans-wght.ttf"]));
    assert_eq!(std::fs::read(q.join("assets/fonts/OpenSans-wght.ttf")).unwrap(), g.sans);
    let (c, r) = e.json(&["registry", "add", "@gfonts/font-open-sans", "--to", q.to_str().unwrap(), "--weights", "900"]);
    assert_eq!((c, r["code"].as_str()), (2, Some("E_REGISTRY_ARGS")), "{r:#}");
    // offline: the item and the file come from the cache; a deleted source changes nothing
    std::fs::remove_dir_all(e.root.join("gf")).unwrap();
    let w = e.root.join("w");
    assert_eq!(e.json(&["init", w.to_str().unwrap()]).0, 0);
    let (c, a) = e.json(&["registry", "add", "@gfonts/font-lobster", "--to", w.to_str().unwrap()]);
    assert_eq!(c, 0, "{a:#}");
    assert_eq!(std::fs::read(w.join("assets/fonts/Lobster-Regular.ttf")).unwrap(), g.lobster);
}

#[test]
fn a_wrong_sha_a_foreign_host_an_oversize_file_or_a_non_font_installs_nothing() {
    let e = Env::new("gfbad");
    let g = gf_registry(&e);
    let p = e.root.join("p");
    assert_eq!(e.json(&["init", p.to_str().unwrap()]).0, 0);
    let manifest = std::fs::read_to_string(p.join("mosio.json")).unwrap();
    for (n, code) in [
        ("font-wrong-sha", "E_REGISTRY_HASH"),
        ("font-evil-host", "E_REGISTRY_FETCH"),
        ("font-other-repo", "E_REGISTRY_FETCH"),
        ("font-branch", "E_REGISTRY_FETCH"),
        ("font-http", "E_REGISTRY_FETCH"),
        ("font-declared-huge", "E_REGISTRY_FORMAT"),
        ("font-over-cap", "E_REGISTRY_FETCH"),
        ("font-not-sfnt", "E_REGISTRY_FORMAT"),
    ] {
        let (c, r) = e.json(&["registry", "add", &format!("@gfonts/{n}"), "--to", p.to_str().unwrap()]);
        assert_eq!((c, r["code"].as_str()), (2, Some(code)), "{n}: {r:#}");
        assert!(!p.join("assets").exists() && !p.join("shared/fonts.css").exists(), "{n} wrote something");
        assert_eq!(std::fs::read_to_string(p.join("mosio.json")).unwrap(), manifest, "{n} changed the manifest");
    }
    assert_eq!(blobs(&e), 0, "nothing bad is cached");
    // a file that changes under an item is caught even when it was cached before: the cache is checked on every read
    let (c, _) = e.json(&["registry", "add", "@gfonts/font-lobster", "--to", p.to_str().unwrap()]);
    assert_eq!(c, 0);
    let blob = e.root.join("home/registry/blobs").join(sha_hex(&g.lobster));
    std::fs::write(&blob, b"tampered").unwrap();
    let q = e.root.join("q");
    assert_eq!(e.json(&["init", q.to_str().unwrap()]).0, 0);
    let (c, a) = e.json(&["registry", "add", "@gfonts/font-lobster", "--to", q.to_str().unwrap()]);
    assert_eq!(c, 0, "a tampered cache entry is replaced by a fresh verified download: {a:#}");
    assert_eq!(std::fs::read(q.join("assets/fonts/Lobster-Regular.ttf")).unwrap(), g.lobster);
    let _ = &g.files;
}

#[test]
fn a_user_cannot_redefine_gfonts() {
    if !common::require_lock() {
        return;
    }
    let e = Env::new("gfredef");
    let home = e.root.join("userhome/.mosio");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("registries.json"), r#"{"@gfonts":"https://evil.example/"}"#).unwrap();
    let (c, r) = e.json(&["registry", "search", "lobster"]);
    assert_eq!((c, r["code"].as_str()), (2, Some("E_REGISTRY_CONFIG")), "{r:#}");
    assert!(r.to_string().contains("MOSIO_GFONTS_URL"), "{r:#}");
}

#[test]
fn search_ranks_mosio_first_and_lists_gfonts_by_family_name_or_on_request() {
    if !common::require_lock() {
        return;
    }
    let e = Env::new("gfsearch");
    font_registry(&e);
    gf_registry(&e);
    let ids = |r: &Value| r["results"].as_array().unwrap().iter().map(|x| x["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    // the exact name: @gfonts appears, after any @mosio result, and says where it is from
    let (c, r) = e.json(&["registry", "search", "Open Sans"]);
    assert_eq!(c, 0, "{r:#}");
    let i = ids(&r);
    assert_eq!(
        i.iter().position(|x| x == "@gfonts/font-open-sans").map(|p| p >= i.iter().filter(|x| x.starts_with("@mosio/")).count()),
        Some(true),
        "{i:?}"
    );
    let row = r["results"].as_array().unwrap().iter().find(|x| x["id"] == "@gfonts/font-open-sans").unwrap();
    assert_eq!((row["ns"].clone(), row["family"].clone(), row["variable"].clone()), (json!("@gfonts"), json!("Open Sans"), json!(true)));
    assert_eq!(row["shown_because"], "the query names the family");
    assert_eq!(r["gfonts"]["consulted"], true);
    // a close spelling finds it too
    assert!(ids(&e.json(&["registry", "search", "lobstr", "--type", "font"]).1).contains(&"@gfonts/font-lobster".to_string()));
    // a query @mosio answers well does not bring @gfonts in
    let (_, h) = e.json(&["registry", "search", "handwritten latin-ext", "--type", "font"]);
    assert!(ids(&h).iter().all(|x| x.starts_with("@mosio/")), "{h:#}");
    assert_eq!(ids(&h)[0], "@mosio/font-caveat");
    // a topic @mosio has nothing for falls through to @gfonts
    let (_, m) = e.json(&["registry", "search", "terminal code", "--type", "font"]);
    assert_eq!(ids(&m).last().map(String::as_str), Some("@gfonts/font-roboto-mono"), "{m:#}");
    let row = m["results"].as_array().unwrap().last().unwrap();
    assert_eq!(row["shown_because"], "no @mosio item matches well");
    // --ns @gfonts reads it alone, ranked by metadata
    let (_, only) = e.json(&["registry", "search", "variable sans", "--ns", "@gfonts"]);
    assert_eq!(ids(&only)[0], "@gfonts/font-open-sans", "{only:#}");
    assert!(ids(&only).iter().all(|x| x.starts_with("@gfonts/")));
    // other types and ratios never read @gfonts
    let (_, rec) = e.json(&["registry", "search", "Open Sans", "--type", "recipe"]);
    assert!(ids(&rec).iter().all(|x| x.starts_with("@mosio/")) && rec["gfonts"]["consulted"] == false, "{rec:#}");
    // @gfonts unreachable: a search without --ns still answers from @mosio
    // the cached index still answers offline; without the source and without a cache @mosio answers alone
    std::fs::remove_dir_all(e.root.join("gf")).unwrap();
    let (_, cached) = e.json(&["registry", "search", "Open Sans"]);
    assert_eq!(cached["cached"], json!(["@gfonts"]), "{cached:#}");
    assert!(ids(&cached).contains(&"@gfonts/font-open-sans".to_string()));
    std::fs::remove_dir_all(e.root.join("home/registry/gfonts")).unwrap();
    let (c, r) = e.json(&["registry", "search", "Open Sans"]);
    assert_eq!(c, 0, "{r:#}");
    assert!(ids(&r).iter().all(|x| x.starts_with("@mosio/")), "{r:#}");
}

// ---- `mosio registry build` and `validate` ----

/// Source tree for a publisher: the pilot recipes (their RECIPE.md files and index entries as sidecar metadata), a
/// converted scene and a font, in the namespace `@pilot`.
fn publisher_source(root: &Path) -> PathBuf {
    let fx = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/registry-pilot");
    let src = root.join("src");
    let _ = std::fs::remove_dir_all(&src);
    std::fs::create_dir_all(src.join("scenes")).unwrap();
    std::fs::write(
        src.join("registry.source.json"),
        r#"{"namespace":"@pilot","homepage":"https://pilot.example/r","author":"Pilot Author","license":"CC-BY-4.0"}"#,
    )
    .unwrap();
    let idx: Value = serde_json::from_str(&std::fs::read_to_string(fx.join("registry.json")).unwrap()).unwrap();
    for e in idx["items"].as_array().unwrap() {
        let n = e["name"].as_str().unwrap();
        let Ok(md) = std::fs::read_to_string(fx.join(format!("{n}.RECIPE.md"))) else { continue };
        let d = src.join("recipes").join(n);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("RECIPE.md"), md).unwrap();
        let mut meta = e.clone();
        meta.as_object_mut().unwrap().remove("name");
        meta.as_object_mut().unwrap().remove("type");
        std::fs::write(d.join("item.json"), meta.to_string()).unwrap();
    }
    std::fs::write(src.join("scenes/ready-card.html"), "<!doctype html><html><body><p>ready</p></body></html>").unwrap();
    std::fs::write(src.join("scenes/ready-card.json"), r#"{"title":"Ready card","tags":["card"]}"#).unwrap();
    let f = src.join("fonts/tiny");
    std::fs::create_dir_all(&f).unwrap();
    std::fs::write(f.join("item.json"), r#"{"family":"Tiny","faces":[{"path":"fonts/Tiny.woff2","weight":"400"}],"license":"OFL-1.1"}"#)
        .unwrap();
    std::fs::write(f.join("OFL.txt"), "SIL OFL 1.1").unwrap();
    let mut w = b"wOF2".to_vec();
    w.extend([7u8; 64]);
    std::fs::write(f.join("Tiny.woff2"), w).unwrap();
    src
}

#[test]
fn registry_build_round_trips_the_pilot_and_is_consumable_by_get_and_add() {
    let e = Env::new("build");
    let src = publisher_source(&e.root);
    let out = e.root.join("built");
    let o = e.run(&e.root, &["registry", "build", src.to_str().unwrap(), "--out", out.to_str().unwrap(), "--json"]);
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(o.status.code(), Some(0), "{v:#}");
    let built: Value = serde_json::from_str(&std::fs::read_to_string(out.join("registry.json")).unwrap()).unwrap();
    assert_eq!(built["$schema"], "https://mosio.me/schema/registry.json");
    let fx: Value = serde_json::from_str(
        &std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/registry-pilot/registry.json")).unwrap(),
    )
    .unwrap();
    let mut matched = 0;
    for want in fx["items"].as_array().unwrap() {
        if let Some(got) = built["items"].as_array().unwrap().iter().find(|x| x["name"] == want["name"]) {
            assert_eq!(got, want, "index entry of {}", want["name"]);
            matched += 1;
        }
    }
    assert!(matched >= 6, "{matched}");
    // the same files are read back by the engine as @mosio (MOSIO_REGISTRY_URL)
    let run = |args: &[&str]| {
        let o = e.run(&out, args);
        (
            o.status.code().unwrap(),
            serde_json::from_slice::<Value>(&o.stdout).unwrap_or(Value::Null),
            String::from_utf8_lossy(&o.stdout).to_string(),
        )
    };
    let (c, g, raw) = run(&["registry", "get", "@mosio/blueprint", "--json"]);
    assert_eq!(c, 0, "{raw}");
    assert_eq!(g["version"], "1.0.0", "{g:#}");
    let proj = e.root.join("proj");
    assert_eq!(run(&["init", proj.to_str().unwrap()]).0, 0);
    let (c, a, raw) = run(&["registry", "add", "@mosio/ready-card", "--to", proj.to_str().unwrap()]);
    assert_eq!(c, 0, "{raw}");
    assert!(a["ok"] != json!(false), "{a:#}");
    let (c, a, raw) = run(&["registry", "add", "@mosio/tiny", "--to", proj.to_str().unwrap()]);
    assert_eq!(c, 0, "{raw}");
    assert!(proj.join("assets/fonts/Tiny.woff2").is_file(), "{a:#}");
    // validate accepts it, as a folder and through the CLI
    let (c, v, raw) = run(&["registry", "validate", out.to_str().unwrap(), "--json"]);
    assert_eq!((c, v["ok"].clone()), (0, json!(true)), "{raw}");
}

#[test]
fn registry_build_twice_gives_identical_bytes() {
    let e = Env::new("build-twice");
    let src = publisher_source(&e.root);
    let (a, b) = (e.root.join("a"), e.root.join("b"));
    for d in [&a, &b] {
        let o = e.run(&e.root, &["registry", "build", src.to_str().unwrap(), "--out", d.to_str().unwrap()]);
        assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stdout));
    }
    let mut n = 0;
    for f in std::fs::read_dir(&a).unwrap().flatten() {
        assert_eq!(std::fs::read(f.path()).unwrap(), std::fs::read(b.join(f.file_name())).unwrap(), "{:?}", f.file_name());
        n += 1;
    }
    assert!(n >= 10, "{n}");
}

#[test]
fn registry_build_reports_its_error_code_and_validate_catches_a_tampered_hash() {
    let e = Env::new("build-bad");
    let src = publisher_source(&e.root);
    std::fs::write(src.join("scenes/ready-card.json"), r#"{"license":"CC-BY-NC-4.0"}"#).unwrap();
    let o = e.run(&e.root, &["registry", "build", src.to_str().unwrap(), "--json"]);
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!((o.status.code(), v["code"].as_str()), (Some(2), Some("E_REGISTRY_BUILD_LICENSE")), "{v:#}");
    assert!(v["error"].as_str().unwrap().contains("fix:"));
    std::fs::write(src.join("scenes/ready-card.json"), "{}").unwrap();
    let out = e.root.join("built");
    assert_eq!(e.run(&e.root, &["registry", "build", src.to_str().unwrap(), "--out", out.to_str().unwrap()]).status.code(), Some(0));
    let p = out.join("blueprint.json");
    let mut doc: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
    doc["files"][0]["content"] = json!("# swapped after the build");
    std::fs::write(&p, doc.to_string()).unwrap();
    let o = e.run(&e.root, &["registry", "validate", out.to_str().unwrap(), "--json"]);
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!((o.status.code(), v["code"].as_str()), (Some(1), Some("E_REGISTRY_VALIDATE")), "{v:#}");
    assert!(
        v["problems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["code"] == "E_REGISTRY_HASH" && x["at"].as_str().unwrap().starts_with("blueprint")),
        "{v:#}"
    );
}

#[test]
fn add_takes_several_short_names_from_inside_a_project_and_reports_each() {
    if !common::require_lock() {
        return;
    }
    let e = Env::new("shortadd");
    font_registry(&e);
    gf_registry(&e);
    let p = e.root.join("p");
    assert_eq!(e.json(&["init", p.to_str().unwrap()]).0, 0);
    // from a subdirectory: the project is found by walking up
    let sub = p.join("scenes");
    // @mosio first (a recipe, a font), then @gfonts for a font-* name the first does not have, and one that exists nowhere
    let (c, r) = e.json_in(&sub, &["add", "blueprint", "font-caveat", "font-lobster", "nope"]);
    assert_eq!(c, 1, "one failure makes the exit code non-zero: {r:#}");
    assert_eq!((r["ok"].clone(), r["added"].clone(), r["failed"].clone()), (json!(false), json!(3), json!(1)), "{r:#}");
    let rs = r["results"].as_array().unwrap();
    let ns: Vec<_> = rs.iter().map(|x| (x["name"].as_str().unwrap(), x["ok"].as_bool().unwrap(), x["namespace"].as_str())).collect();
    assert_eq!(
        ns,
        [
            ("blueprint", true, Some("@mosio")),
            ("font-caveat", true, Some("@mosio")),
            ("font-lobster", true, Some("@gfonts")),
            ("nope", false, None)
        ]
    );
    assert_eq!(rs[3]["code"], "E_REGISTRY_NOT_FOUND");
    assert!(rs[3]["error"].as_str().unwrap().contains("@mosio/nope"), "{r:#}");
    assert!(p.join("reference/blueprint/scenes/main.html").is_file(), "an example goes under reference/ in an existing project");
    assert!(p.join("assets/fonts/Caveat-Var.woff2").is_file() && p.join("assets/fonts/Lobster-Regular.ttf").is_file());
    assert!(!sub.join("mosio.json").exists(), "nothing is written at the current directory");
    // one name keeps the single-result shape, with the namespace used
    let (c, one) = e.json_in(&p, &["add", "font-kalam"]);
    assert_eq!((c, one["namespace"].as_str(), one["resolved"].as_str()), (0, Some("@mosio"), Some("@mosio/font-kalam")), "{one:#}");
    // an explicit name is exactly as before; `registry add` is the same command
    let (c, x) = e.json_in(&p, &["registry", "add", "@gfonts/font-open-sans", "--weights", "400"]);
    assert_eq!((c, x["namespace"].as_str()), (0, Some("@gfonts")), "{x:#}");
    let (c, bad) = e.json_in(&p, &["add", "@mosio/font-lobster"]);
    assert_eq!((c, bad["code"].as_str()), (2, Some("E_REGISTRY_NOT_FOUND")), "an explicit name is not retried elsewhere: {bad:#}");
    let (c, bad) = e.json_in(&p, &["add", "blueprint", "font-kalam", "--as", "x"]);
    assert_eq!((c, bad["code"].as_str()), (2, Some("E_REGISTRY_ARGS")), "{bad:#}");
}

#[test]
fn add_outside_a_project_is_refused_with_a_hint_and_writes_nothing() {
    if !common::require_lock() {
        return;
    }
    let e = Env::new("noproj");
    let empty = e.root.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let (c, r) = e.json_in(&empty, &["add", "blueprint"]);
    assert_eq!((c, r["code"].as_str()), (2, Some("E_REGISTRY_NOT_A_PROJECT")), "{r:#}");
    assert!(r["error"].as_str().unwrap().contains("mosio init"), "{r:#}");
    assert_eq!(std::fs::read_dir(&empty).unwrap().count(), 0);
}

#[test]
fn add_of_a_recipe_pins_it_and_writes_its_snapshot_and_text_like_get_to() {
    if !common::require_lock() {
        return;
    }
    let e = Env::new("addpin");
    let p = e.root.join("p");
    assert_eq!(e.json(&["init", p.to_str().unwrap()]).0, 0);
    let (c, a) = e.json_in(&p, &["add", "blueprint"]);
    assert_eq!((c, a["recorded"].clone(), a["namespace"].as_str()), (0, json!(true), Some("@mosio")), "{a:#}");
    assert!(a["text"].as_str().unwrap().contains("# blueprint look"), "{a:#}");
    let m: Value = serde_json::from_str(&std::fs::read_to_string(p.join("mosio.json")).unwrap()).unwrap();
    let pin = &m["extensions"]["mosio.registry"]["@recipes"][0];
    assert_eq!((pin["recipe"].as_str(), pin["version"].as_str()), (Some("@mosio/blueprint"), Some("1.0.0")), "{m:#}");
    assert!(p.join(".mosio/registry/mosio/blueprint@1.0.0.json").is_file() && p.join(".mosio/registry-lock.json").is_file());
    // the pinned read answers from the project, as after `get --to`
    let (_, g) = e.json_in(&p, &["registry", "get", "@mosio/blueprint", "--json"]);
    assert_eq!(g["pinned"], true, "{g:#}");
}

// ---- the community directory ----

impl Env {
    /// A second registry (`community`), a revoked one and a directory file listing them (and names it may not take).
    fn with_directory(tag: &str) -> Env {
        let e = Env::new(tag);
        let com = e.root.join("community");
        std::fs::create_dir_all(&com).unwrap();
        for f in std::fs::read_dir(e.root.join("reg")).unwrap() {
            let f = f.unwrap();
            std::fs::copy(f.path(), com.join(f.file_name())).unwrap();
        }
        // a strong match for "machines" in the directory registry, to prove @mosio still comes first
        let mut idx: Value = serde_json::from_str(&std::fs::read_to_string(com.join("registry.json")).unwrap()).unwrap();
        idx["items"].as_array_mut().unwrap().push(json!({ "name": "machines", "type": "mosio:recipe", "title": "Machines machines",
            "description": "machines machines machines", "tags": ["machines"], "version": "1.0.0" }));
        std::fs::write(com.join("registry.json"), idx.to_string()).unwrap();
        std::fs::write(com.join("machines.json"), item("machines", "mosio:recipe", Some("MIT"), true).to_string()).unwrap();
        let broken = e.root.join("broken");
        std::fs::create_dir_all(&broken).unwrap();
        std::fs::write(broken.join("registry.json"), "not json").unwrap();
        let entry = |dir: &Path, revoked: Value| {
            json!({ "url": format!("file://{}", dir.display()), "homepage": "https://example.org/community", "author": "Ada",
                    "description": "community recipes", "license": "MIT", "added": "2026-01-01", "revoked": revoked })
        };
        let dir = json!({ "registries": {
            "@community": entry(&com, Value::Null),
            "@gone": entry(&com, json!({ "reason": "serves tampered items", "date": "2026-02-02" })),
            "@broken": entry(&broken, Value::Null),
            "@official": entry(&com, Value::Null),
            "@mosio": entry(&com, Value::Null),
            "@Bad_Name": entry(&com, Value::Null),
            "@insecure": { "url": "http://example.org/r", "revoked": null } } });
        std::fs::write(e.root.join("registries-directory.json"), dir.to_string()).unwrap();
        e
    }

    fn dir_cmd(&self, directory: &str, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_mosio"))
            .args(args)
            .env_remove("MOSIO_LOCK")
            .env("MOSIO_HOME", self.root.join("home"))
            .env("HOME", self.root.join("userhome"))
            .env("MOSIO_REGISTRY_DIRECTORY", directory)
            .env("MOSIO_REGISTRY_URL", format!("file://{}/", self.root.join("reg").display()))
            .env("MOSIO_GFONTS_URL", format!("file://{}/", self.root.join("gf").display()))
            .current_dir(&self.root)
            .output()
            .unwrap()
    }

    fn dir_json(&self, directory: &str, args: &[&str]) -> (i32, Value) {
        let o = self.dir_cmd(directory, args);
        let v = serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("non-JSON ({e}): {}", String::from_utf8_lossy(&o.stdout)));
        (o.status.code().unwrap(), v)
    }

    fn dir_file(&self) -> String {
        self.root.join("registries-directory.json").display().to_string()
    }

    fn user_registries(&self, doc: Value) {
        let d = self.root.join("userhome/.mosio");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("registries.json"), doc.to_string()).unwrap();
    }
}

#[test]
fn a_directory_listed_namespace_adds_without_any_config_and_says_where_it_came_from() {
    let e = Env::with_directory("dir-add");
    let proj = e.root.join("p");
    let (c, a) = e.dir_json(&e.dir_file(), &["add", "@community/blueprint", "--to", proj.to_str().unwrap()]);
    assert_eq!(c, 0, "{a:#}");
    assert_eq!((a["source"].as_str(), a["namespace"].as_str()), (Some("directory"), Some("@community")), "{a:#}");
    assert_eq!(
        (a["registry"]["homepage"].as_str(), a["registry"]["author"].as_str()),
        (Some("https://example.org/community"), Some("Ada"))
    );
    assert!(proj.join("scenes/main.html").is_file());
    let m: Value = serde_json::from_str(&std::fs::read_to_string(proj.join("mosio.json")).unwrap()).unwrap();
    assert_eq!(m["extensions"]["mosio.registry"]["@recipes"][0]["recipe"], "@community/blueprint");
    // @mosio is still built in and says so
    let (c, b) = e.dir_json(&e.dir_file(), &["add", "@mosio/blueprint", "--to", e.root.join("p2").to_str().unwrap()]);
    assert_eq!((c, b["source"].as_str()), (0, Some("builtin")), "{b:#}");
    // an unlisted namespace is still unknown
    let (c, n) = e.dir_json(&e.dir_file(), &["registry", "show", "@nobody/blueprint"]);
    assert_eq!((c, n["code"].as_str()), (2, Some("E_REGISTRY_NAMESPACE")), "{n:#}");
}

#[test]
fn a_revoked_namespace_is_refused_unless_the_user_sets_it_up_themselves() {
    let e = Env::with_directory("dir-revoked");
    let to = e.root.join("p");
    let (c, r) = e.dir_json(&e.dir_file(), &["add", "@gone/blueprint", "--to", to.to_str().unwrap()]);
    assert_eq!((c, r["code"].as_str()), (2, Some("E_REGISTRY_REVOKED")), "{r:#}");
    let msg = r["error"].as_str().or(r["message"].as_str()).unwrap_or_default();
    assert!(msg.contains("serves tampered items") && msg.contains("~/.mosio/registries.json"), "{r:#}");
    assert!(!to.exists(), "nothing was written");
    // an explicit entry in the user's own registries.json overrides the revocation, with a warning
    e.user_registries(json!({ "registries": { "@gone": "https://127.0.0.1:9/r" } }));
    let o = e.dir_cmd(&e.dir_file(), &["registry", "show", "@gone/blueprint"]);
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(!out.contains("E_REGISTRY_REVOKED"), "{out}");
    assert!(String::from_utf8_lossy(&o.stderr).contains("revoked in the community directory"), "{}", String::from_utf8_lossy(&o.stderr));
    // a project cannot do that: its entry does not trust a revoked namespace on the user's behalf
    std::fs::remove_file(e.root.join("userhome/.mosio/registries.json")).unwrap();
    let pr = e.root.join("pr");
    std::fs::create_dir_all(&pr).unwrap();
    std::fs::write(pr.join("mosio.json"), r#"{"registries":{"@gone":"https://registry.example.com/r"}}"#).unwrap();
    let o = e.dir_cmd(&e.dir_file(), &["add", "@gone/blueprint", "--to", pr.to_str().unwrap()]);
    assert!(String::from_utf8_lossy(&o.stdout).contains("E_REGISTRY_REVOKED"), "{}", String::from_utf8_lossy(&o.stdout));
}

#[test]
fn reserved_and_malformed_directory_entries_are_ignored() {
    if !common::require_lock() {
        return;
    }
    let e = Env::with_directory("dir-reserved");
    let (c, r) = e.dir_json(&e.dir_file(), &["registry", "show", "@official/blueprint"]);
    assert_eq!((c, r["code"].as_str()), (2, Some("E_REGISTRY_NAMESPACE")), "{r:#}");
    let (c, r) = e.dir_json(&e.dir_file(), &["registry", "show", "@insecure/blueprint"]);
    assert_eq!((c, r["code"].as_str()), (2, Some("E_REGISTRY_NAMESPACE")), "{r:#}");
    // the directory cannot shadow @mosio: its own listing of @mosio is dropped and the built-in answers
    let (c, a) = e.dir_json(&e.dir_file(), &["add", "@mosio/paper-popup", "--to", e.root.join("p").to_str().unwrap()]);
    assert_eq!((c, a["code"].as_str()), (2, Some("E_REGISTRY_ITEM")), "paper-popup has no example in either, {a:#}");
    let (_, s) = e.dir_json(&e.dir_file(), &["search", "paper"]);
    let nss: Vec<&str> = s["results"].as_array().unwrap().iter().filter_map(|r| r["ns"].as_str()).collect();
    assert!(nss.iter().all(|n| !["@official", "@Bad_Name", "@insecure"].contains(n)), "{s:#}");
}

#[test]
fn a_user_entry_wins_over_the_directory() {
    if !common::require_lock() {
        return;
    }
    let e = Env::with_directory("dir-user");
    e.user_registries(json!({ "registries": { "@community": "https://127.0.0.1:9/mine" } }));
    let (c, r) = e.dir_json(&e.dir_file(), &["registry", "show", "@community/blueprint"]);
    // the user's (unreachable) registry was used, not the directory's local one
    assert_eq!((c, r["code"].as_str()), (2, Some("E_REGISTRY_NOT_FOUND")), "{r:#}");
    assert!(r["error"].as_str().or(r["message"].as_str()).unwrap_or_default().contains("127.0.0.1:9/mine"), "{r:#}");
    // and the directory's copy of that namespace is not searched either
    let (_, s) = e.dir_json(&e.dir_file(), &["search", "blueprint"]);
    assert!(s["results"].as_array().unwrap().iter().all(|x| x["ns"] != "@community"), "{s:#}");
}

#[test]
fn search_lists_mosio_first_then_directory_registries_and_notes_the_broken_ones() {
    if !common::require_lock() {
        return;
    }
    let e = Env::with_directory("dir-search");
    let (c, s) = e.dir_json(&e.dir_file(), &["search", "machines", "--type", "recipe"]);
    assert_eq!(c, 0, "{s:#}");
    let rs = s["results"].as_array().unwrap();
    assert_eq!(rs[0]["ns"], "@mosio", "{s:#}");
    let first_other = rs.iter().position(|r| r["ns"] != "@mosio").expect("a directory result");
    assert!(rs[..first_other].iter().all(|r| r["ns"] == "@mosio") && rs[first_other..].iter().all(|r| r["ns"] != "@mosio"), "{s:#}");
    let m = rs.iter().find(|r| r["id"] == "@community/machines").expect("directory item listed");
    assert_eq!(m["source"], "directory");
    assert_eq!(s["directory"]["consulted"], true);
    let skipped: Vec<&str> = s["directory"]["skipped"].as_array().unwrap().iter().filter_map(|x| x["ns"].as_str()).collect();
    assert!(skipped.contains(&"@broken") && skipped.contains(&"@gone"), "{s:#}");
    // --ns names one directory namespace; --official keeps to @mosio and never reads the directory
    let (_, one) = e.dir_json(&e.dir_file(), &["search", "machines", "--ns", "@community"]);
    assert!(one["results"].as_array().unwrap().iter().all(|r| r["ns"] == "@community") && one["returned"].as_u64() > Some(0), "{one:#}");
    let (c, gone) = e.dir_json(&e.dir_file(), &["search", "machines", "--ns", "@gone"]);
    assert_eq!((c, gone["code"].as_str()), (2, Some("E_REGISTRY_REVOKED")), "{gone:#}");
    let (_, off) = e.dir_json(&e.dir_file(), &["search", "machines", "--official"]);
    assert!(off["results"].as_array().unwrap().iter().all(|r| r["ns"] == "@mosio") && off["directory"]["consulted"] == false, "{off:#}");
}

#[test]
fn the_directory_is_cached_and_a_stale_copy_serves_when_the_network_is_down() {
    if !common::require_lock() {
        return;
    }
    let e = Env::with_directory("dir-stale");
    // an https source that cannot be reached (a private address is refused before any connection)
    let url = "https://127.0.0.1:9/registries.json";
    let cache = e.root.join("home/registry").join(format!("directory-{}.json", &sha_hex(url.as_bytes())[..12]));
    // nothing cached and no network: the namespace cannot be resolved, and the error says why
    let (c, r) = e.dir_json(url, &["registry", "show", "@community/blueprint"]);
    assert_eq!((c, r["code"].as_str()), (2, Some("E_REGISTRY_NAMESPACE")), "{r:#}");
    assert!(r["error"].as_str().or(r["message"].as_str()).unwrap_or_default().contains("community directory was not available"), "{r:#}");
    // a day-old copy: used because the network fails
    std::fs::create_dir_all(cache.parent().unwrap()).unwrap();
    let doc = json!({ "registries": {
        "@gone": { "url": "https://registry.example.com/r", "revoked": { "reason": "cached revocation", "date": "2026-02-02" } },
        "@other": { "url": "https://registry.invalid/r", "revoked": null } } });
    std::fs::write(&cache, doc.to_string()).unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3 * 24 * 3600);
    std::fs::File::options().write(true).open(&cache).unwrap().set_modified(old).unwrap();
    let (c, r) = e.dir_json(url, &["registry", "show", "@gone/blueprint"]);
    assert_eq!((c, r["code"].as_str()), (2, Some("E_REGISTRY_REVOKED")), "{r:#}");
    let (_, s) = e.dir_json(url, &["search", "blueprint"]);
    assert_eq!((s["directory"]["stale"].clone(), s["directory"]["listed"].clone()), (json!(true), json!(2)), "{s:#}");
    assert!(s["results"].as_array().unwrap().iter().any(|r| r["id"] == "@mosio/blueprint"), "@mosio does not depend on the directory");
}

#[test]
fn the_directory_can_be_switched_off_and_never_read_for_mosio_only_work() {
    if !common::require_lock() {
        return;
    }
    let e = Env::with_directory("dir-off");
    let (c, r) = e.dir_json("off", &["registry", "show", "@community/blueprint"]);
    assert_eq!((c, r["code"].as_str()), (2, Some("E_REGISTRY_NAMESPACE")), "{r:#}");
    let (_, s) = e.dir_json("off", &["search", "blueprint"]);
    assert_eq!(s["directory"]["consulted"], false, "{s:#}");
    // an unreachable directory does not touch @mosio work: show of an @mosio item never reads it
    let (c, r) = e.dir_json("https://127.0.0.1:9/none.json", &["registry", "show", "@mosio/blueprint"]);
    assert_eq!((c, r["ok"].clone()), (0, json!(true)), "{r:#}");
}
