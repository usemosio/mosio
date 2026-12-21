//! The brand tokens and sound kits against what the previous API's TypeScript (`brand-tokens.ts`, `sfx.ts`) gave for
//! the same input (`tests/fixtures/guide_golden.json`, written by that code).
#![expect(clippy::unwrap_used, reason = "tests: an unexpected error is the failure")]

use mosio_tools::guide;
use mosio_tools::tokens::{self, Brand, FontFile};
use serde_json::Value;

fn golden() -> Value {
    serde_json::from_str(include_str!("fixtures/guide_golden.json")).unwrap()
}

fn brand(v: &Value) -> Brand {
    let s = |k: &str| v[k].as_str().map(String::from);
    Brand {
        warna_utama: s("warna_utama").unwrap(),
        warna_latar: s("warna_latar").unwrap(),
        warna_aksen: s("warna_aksen"),
        font_judul: s("font_judul"),
        font_isi: s("font_isi"),
        font_files: v["font_files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| FontFile {
                family: f["family"].as_str().unwrap().into(),
                weight: u16::try_from(f["weight"].as_u64().unwrap()).unwrap(),
                style: f["style"].as_str().unwrap().into(),
                format: f["format"].as_str().unwrap().into(),
            })
            .collect(),
    }
}

#[test]
fn brand_tokens_are_those_of_the_previous_api() {
    let g = golden();
    let html = g["html"].as_str().unwrap();
    for case in g["cases"].as_array().unwrap() {
        let b = brand(&case["brand"]);
        let plain = tokens::brand_token_css(&tokens::brand_tokens(&b, &Default::default(), true), &b, "");
        assert_eq!(plain, case["plain"].as_str().unwrap(), "{b:?}");
        assert_eq!(tokens::apply_brand_tokens(html, &b, true), case["applied"].as_str().unwrap(), "{b:?}");
    }
}

#[test]
fn sound_kits_are_those_of_the_previous_api() {
    let g = golden();
    for (style, want) in g["kits"].as_object().unwrap() {
        let style = (style != "null").then_some(style.as_str());
        assert_eq!(guide::sfx_kit(style), want.as_str().unwrap(), "{style:?}");
    }
}

/// A registry recipe item (`<name>.json`, as mosio.me/r/ serves it), cut down.
fn item() -> Value {
    let page = |w: u32, h: u32| {
        format!(
            "<!doctype html><html><head><style>:root {{ --latar: #f4f1ea; --utama: #1d4ed8; --teks: #1a1a1a; }}</style></head><body><div data-composition-id=\"main\" data-width=\"{w}\" data-height=\"{h}\"></div></body></html>"
        )
    };
    let project = |w: u32, h: u32| {
        serde_json::json!({ "fps": 30, "width": w, "height": h, "scenes": [{ "id": "main", "src": "index.html", "frames": 450 }] })
            .to_string()
    };
    serde_json::json!({
        "name": "anatomi-iso", "type": "mosio:recipe", "version": "1.0.0",
        "files": [
            { "path": "RECIPE.md", "role": "instructions", "content": "# Isometric anatomy\n\nOne real machine.\n" },
            { "path": "plan.md", "role": "beats", "content": "# Isometric anatomy: beat plan\n\nDefault length 15 s. Tempo per beat (seconds): short 2.4, medium 3.0, long 4.2.\n\n## hook\n\n- en: the whole machine\n- id: seluruh mesin\n\n## cta\n\n- en: the logo plate\n- id: pelat logo\n" },
            { "path": "example-9x16/index.html", "role": "example", "content": page(1080, 1920) },
            { "path": "example-9x16/mosio.json", "role": "example", "content": project(1080, 1920) },
            { "path": "example/index.html", "role": "example", "content": page(1920, 1080) },
            { "path": "example/mosio.json", "role": "example", "content": project(1920, 1080) },
        ]
    })
}

fn entry() -> Value {
    serde_json::json!({ "name": "anatomi-iso", "type": "mosio:recipe", "title": "Isometric anatomy",
        "description": "A precise isometric drawing of one real machine.", "tags": ["edukasi", "ilustrasi"], "ratios": ["16:9", "9:16"] })
}

#[test]
fn a_registry_recipe_gives_its_plan_sizes_and_a_start() {
    let r = guide::Recipe::from_registry(&entry(), &item()).unwrap();
    assert_eq!((r.title.as_str(), r.examples.len()), ("Isometric anatomy", 2));
    assert_eq!((r.examples[0].size.as_str(), r.examples[0].seconds), ("16:9", 15.0), "the default example first");
    assert_eq!(r.sample(Some("9:16")).unwrap().height, 1920);
    assert_eq!(r.sample(Some("1:1")).unwrap().size, "16:9", "no such size: the default");

    let text = guide::recipe_section(&r, None, None, false, guide::Format::Hyperframes);
    assert!(text.starts_with("## Recipe plan: `anatomi-iso`\nTempo: short 2.4 s, medium 3 s, long 4.2 s"), "{text}");
    assert!(text.contains("- hook: the whole machine\n"));
    assert!(text.contains("## Recipe `anatomi-iso`: Isometric anatomy\nA precise isometric drawing of one real machine. 1920×1080 (16:9), 15 s in the example. It also has a 9:16 sample (1080×1920): call again with `size: \"9:16\"` for it."));
    assert!(text.contains("`edit_composition` with `start: { recipe: \"anatomi-iso\" }`"));
    assert!(!text.contains("```html"));
    assert!(guide::recipe_section(&r, None, Some("9:16"), true, guide::Format::Hyperframes).contains("```html\n<!doctype html>"));

    // in the Mosio format the example's beats become scenes, and `start` (one scene) is only for a short video
    let mosio = guide::recipe_section(&r, None, None, false, guide::Format::Mosio);
    assert!(mosio.contains("Each approved beat is one scene"), "{mosio}");
    assert!(mosio.contains("each `data-role` section becomes its own scene: declare the scenes from the approved storyboard with `edit_composition` `scenes` and `size`"));
    assert!(mosio.contains("only for a video under 10 s"));
    assert!(
        guide::recipe_section(&r, None, Some("9:16"), true, guide::Format::Mosio)
            .contains("each `data-role` section becomes one scene file")
    );

    let b = brand(
        &serde_json::json!({ "warna_utama": "#e11d48", "warna_latar": "#0b0b0f", "warna_aksen": null, "font_judul": null, "font_isi": null, "font_files": [] }),
    );
    let with_brand = guide::recipe_section(&r, Some(&b), None, false, guide::Format::Hyperframes);
    assert!(with_brand.contains("## Brand tokens\nThe brand's values for the example's token contract."));
    let start = guide::start_html(&r, Some(&b), Some("9:16")).unwrap();
    assert!(start.contains("data-recipe=\"anatomi-iso\" data-composition-id=\"main\" data-width=\"1080\""));
    assert!(start.contains("<style data-brand>\n:root {\n  --latar: #0b0b0f;"));

    let story = guide::storyboard_recipe(&[("hook".into(), "short".into()), ("cta".into(), "short".into())], &r);
    assert_eq!(story["total_seconds"], 4.8);
    assert_eq!(
        story["plan"][1],
        serde_json::json!({ "role": "cta", "start": 2.4, "end": 4.8, "technique": "the logo plate", "technique_id": "pelat logo" })
    );

    let index = serde_json::json!({ "items": [entry(), { "name": "pita", "type": "mosio:recipe", "tags": ["promo"] }, { "name": "x", "type": "mosio:scene" }] });
    assert_eq!(
        guide::recipe_list(&index),
        "## Recipes (`recipe` ids)\nBy main tag; each is an item of the recipe registry with its plan, art direction and example code.\n- promo: `pita`\n- edukasi: `anatomi-iso`\n"
    );
}
