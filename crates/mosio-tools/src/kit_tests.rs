//! Tests of the Kit document.
use super::*;

const CREATOR: &str = "---\nmosio_kit: 1\nname: Bima Ngoding\nkind: creator\nhandle: \"@bimangoding\"\ncolors: { background: \"#0b1020\", primary: \"#7c5cff\", accent: \"#22d3ee\" }\nfonts: { heading: Space Grotesk, body: Noto Sans }\nmotion: enerjik\nvoices:\n  - { id: bima, provider: elevenlabs, voice_id: abc, roles: [narration], default: true }\nrules:\n  strict:\n    - { text: \"Jangan bilang AI menggantikan programmer\", words: [\"menggantikan programmer\"] }\nvariants:\n  - { id: x, from: 2026-12-10, to: 2026-12-13, colors: { accent: \"#ff3d71\" } }\n---\n\n# Bima Ngoding\n\n## Tentang\nNgoding 60 detik.\n\n## Gaya bicara\nSantai.\n\n```md\n## not a heading\n```\n\n## Catatan\nSponsor #iklan.\n";

#[test]
fn reads_the_front_matter_and_the_known_sections() {
    let d = parse(CREATOR).unwrap();
    assert!(validate(&d).is_empty(), "{:?}", validate(&d));
    let c = d.core();
    assert_eq!(c.name, "Bima Ngoding");
    assert_eq!(c.kind, "creator");
    assert_eq!(c.handle.as_deref(), Some("@bimangoding"));
    assert_eq!(c.colors.get("accent").map(String::as_str), Some("#22d3ee"));
    assert_eq!(c.voices.len(), 1);
    assert_eq!(c.strict_rules.len(), 1);
    let keys: Vec<&str> = d.sections.iter().map(|s| s.key.as_str()).collect();
    assert_eq!(keys, [PREAMBLE, "about", "speaking", "notes"]);
    assert!(d.section("speaking").unwrap().contains("## not a heading"));
    assert_eq!(d.section("about").as_deref(), Some("Ngoding 60 detik."));
    assert_eq!(c.active_variants("2026-12-11").len(), 1);
    assert!(c.active_variants("2026-12-14").is_empty());
}

#[test]
fn only_a_name_is_required() {
    assert!(validate(&parse("---\nname: Rina\n---\n").unwrap()).is_empty());
    assert!(validate(&parse("Just notes, no front matter.\n").unwrap()).iter().any(|i| i.code == "kit_name"));
    let bad = parse("---\nname: X\ncolors: { primary: red, pink: \"#ffffff\" }\nmotion: fast\nkind: shop\n---\n").unwrap();
    let codes: Vec<&str> = validate(&bad).iter().map(|i| i.code).collect();
    assert!(
        codes.contains(&"kit_color") && codes.contains(&"kit_color_role") && codes.contains(&"kit_motion") && codes.contains(&"kit_kind"),
        "{codes:?}"
    );
    assert_eq!(parse("---\nname: [unclosed\n---\n").unwrap_err().code, "kit_front_matter");
    assert_eq!(parse(&"x".repeat(MAX_BYTES + 1)).unwrap_err().code, "kit_too_large");
}

#[test]
fn writes_a_front_matter_that_reads_back_the_same() {
    let d = parse(CREATOR).unwrap();
    let again = parse(&write(&d.front, &d.body)).unwrap();
    assert_eq!(again.front, d.front);
    assert_eq!(again.body, d.body);
    let mut f = Map::new();
    for v in ["true", "12", "2026-01-01", "a: b", "#x", "@h", "", "x #y", "plain words"] {
        f.insert("k".into(), json!(v));
        assert_eq!(parse(&write(&f, "")).unwrap().front.get("k"), Some(&json!(v)), "{v}");
    }
}

#[test]
fn diffs_by_key_and_section() {
    let a = parse(CREATOR).unwrap();
    let b = parse(
        &CREATOR
            .replace("Santai.", "Santai, kalimat pendek.")
            .replace("motion: enerjik", "motion: tenang")
            .replace("## Catatan\nSponsor #iklan.\n", ""),
    )
    .unwrap();
    let d = diff(&a, &b);
    assert_eq!(d.front.iter().map(|k| k.key.as_str()).collect::<Vec<_>>(), ["motion"]);
    let s: Vec<(&str, &str)> = d.sections.iter().map(|s| (s.key.as_str(), s.change)).collect();
    assert_eq!(s, [("speaking", "changed"), ("notes", "removed")]);
    assert!(d.summary().contains(&"~ ## Gaya bicara".to_string()));
    assert!(diff(&a, &a).is_empty());
}

#[test]
fn merges_changes_to_different_sections_and_refuses_the_same_one() {
    let base = parse(CREATOR).unwrap();
    let ours = parse(&CREATOR.replace("Ngoding 60 detik.", "Ngoding dan AI, 60 detik.")).unwrap();
    let theirs = parse(&set_section(&base, "rules", "Do & don't", "- Don't: janji pasti kerja.")).unwrap();
    let merged = parse(&merge3(&base, &ours, &theirs).unwrap()).unwrap();
    assert_eq!(merged.section("about").as_deref(), Some("Ngoding dan AI, 60 detik."));
    assert_eq!(merged.section("rules").as_deref(), Some("- Don't: janji pasti kerja."));
    let theirs2 = parse(&CREATOR.replace("Ngoding 60 detik.", "Belajar ngoding.")).unwrap();
    assert_eq!(merge3(&base, &ours, &theirs2).unwrap_err().sections, ["about"]);
    let core_change = parse(&CREATOR.replace("motion: enerjik", "motion: playful")).unwrap();
    assert_eq!(parse(&merge3(&base, &ours, &core_change).unwrap()).unwrap().core().motion.as_deref(), Some("playful"));
}

#[test]
fn sets_and_removes_a_section() {
    let d = parse(CREATOR).unwrap();
    let added = parse(&set_section(&d, "signature", "Ciri khas", "- Gas, kita bedah!")).unwrap();
    assert_eq!(added.section("signature").as_deref(), Some("- Gas, kita bedah!"));
    let replaced = parse(&set_section(&added, "about", "Tentang", "Baru.")).unwrap();
    assert_eq!(replaced.section("about").as_deref(), Some("Baru."));
    assert!(replaced.sections.iter().any(|s| s.heading == "Tentang"));
    let removed = parse(&set_section(&replaced, "notes", "", "")).unwrap();
    assert!(removed.section("notes").is_none());
}

#[test]
fn knows_section_names_in_both_languages() {
    assert_eq!(section_key("Do & Don't"), "rules");
    assert_eq!(section_key("Do & don’t"), "rules");
    assert_eq!(section_key("Ciri khas"), "signature");
    assert_eq!(section_key("Speaking style"), "speaking");
    assert_eq!(section_key("Produk & kontak"), "business");
    assert_eq!(section_key("Varian: Ramadan 2027"), "variant:ramadan-2027");
    assert_eq!(section_key("Behind the scenes!"), "behind-the-scenes");
}

#[test]
fn writes_the_theme_block_and_keeps_the_projects_own_rules() {
    let core = parse(CREATOR).unwrap().core();
    let block = theme_css(&core, Some(14)).unwrap();
    assert!(block.starts_with("/* mosio-kit:start Bima Ngoding r14 */"));
    for t in ["--latar: #0b1020", "--utama: #7c5cff", "--aksen: #22d3ee", "--font-judul:", "--sudut: 8px", "--tempo: 0.8", "--font-mono:"] {
        assert!(block.contains(t), "{t} in {block}");
    }
    assert!(!block.contains("@import"), "Space Grotesk and Noto Sans are bundled: {block}");
    let lora = theme_css(&parse(&CREATOR.replace("Space Grotesk", "Lora")).unwrap().core(), None).unwrap();
    assert!(lora.contains("@import url(") && lora.contains("Lora"), "{lora}");
    let own = "@import url(\"x.css\");\nbody { margin: 0 }\n";
    let once = apply_css(own, &block);
    assert!(once.starts_with("@import url(\"x.css\");\n/* mosio-kit:start"), "{once}");
    assert!(once.ends_with("body { margin: 0 }\n"));
    let other = theme_css(&parse(&CREATOR.replace("#7c5cff", "#112233")).unwrap().core(), Some(15)).unwrap();
    let twice = apply_css(&once, &other);
    assert!(twice.contains("--utama: #112233") && !twice.contains("#7c5cff") && twice.ends_with("body { margin: 0 }\n"), "{twice}");
    assert!(theme_css(&parse("---\nname: X\n---\n").unwrap().core(), None).is_none());
}

#[test]
fn local_fonts_are_imported_from_the_project_not_from_google() {
    let core = parse(&CREATOR.replace("Space Grotesk", "Lora")).unwrap().core();
    assert_eq!(external_fonts(&core), ["Lora"]);
    let mut local = BTreeMap::new();
    local.insert("Lora".to_string(), "/assets/kit/fonts/lora.css".to_string());
    let block = theme_css_with(&core, Some(2), &local).unwrap();
    assert!(block.contains("@import url(\"/assets/kit/fonts/lora.css\");"), "{block}");
    assert!(!block.contains("googleapis"), "{block}");
    assert!(block.contains("--utama: #7c5cff"), "{block}");
    // another family stays on Google, and with nothing local the output is theme_css's
    let other = theme_css_with(&core, Some(2), &BTreeMap::from([("Nope".to_string(), "/x.css".to_string())])).unwrap();
    assert!(other.contains("googleapis"), "{other}");
    assert_eq!(theme_css_with(&core, None, &BTreeMap::new()), theme_css(&core, None));
}

#[test]
fn a_bundled_font_is_imported_only_from_the_project() {
    let core = parse(&CREATOR.replace("Space Grotesk", "Lora")).unwrap().core();
    assert_eq!(theme_fonts(&core), ["Lora", "Noto Sans"]);
    assert!(!theme_css(&core, None).unwrap().contains("family=Noto"), "the cloud bundles Noto Sans: no import");
    let local = BTreeMap::from([("Noto Sans".to_string(), "/assets/kit/fonts/noto-sans.css".to_string())]);
    let block = theme_css_with(&core, None, &local).unwrap();
    assert!(block.contains("@import url(\"/assets/kit/fonts/noto-sans.css\");"), "{block}");
    assert!(block.contains("css?family=Lora"), "{block}");
}

#[test]
fn a_section_edit_changes_only_that_section() {
    let a = parse("---\nname: X\n---\n\n## Tentang\nSatu.\n\n## Gaya bicara\nDua.\n").unwrap();
    let added = parse(&set_section(&a, "business", "Produk & kontak", "Kopi susu")).unwrap();
    let d = diff(&a, &added);
    assert_eq!(d.summary(), ["+ ## Produk & kontak"], "{d:?}");
    let replaced = parse(&set_section(&a, "speaking", "Gaya bicara", "Santai")).unwrap();
    let d = diff(&a, &replaced);
    assert_eq!(d.summary(), ["~ ## Gaya bicara"], "{d:?}");
    // a suggestion that adds a section merges cleanly onto a document whose last section lost its blank line
    let merged = merge3(&a, &a, &added).unwrap();
    assert_eq!(diff(&a, &parse(&merged).unwrap()).summary(), ["+ ## Produk & kontak"]);
}

const SEASONAL: &str = "---\nname: Kopi Senja\ncolors: { background: \"#0b1020\", primary: \"#7c5cff\", accent: \"#22d3ee\" }\nfonts: { heading: Space Grotesk }\nmotion: enerjik\ntagline: Ngopi tiap hari\nshape: { radius: round, density: airy }\nspeaking: { tone: [santai], pace: sedang, energy: sedang, address: kamu }\nvoices:\n  - { id: bima, name: Bima, provider: elevenlabs, voice_id: abc, roles: [narration, promo], style: { energy: tinggi } }\n  - { id: sari, provider: gemini, voice: Kore, roles: [dialogue, \"character:sari\"], default: true }\nvariants:\n  - { id: ramadan-2027, name: \"Ramadan 2027\", from: 2027-02-17, to: 2027-03-19, colors: { accent: \"#0f9d58\" }, fonts: { body: Lora }, motion: tenang, voices_role: { promo: sari }, tagline: Ngopi sahur, shape: { radius: pill } }\n  - { id: promo-akhir, from: 2027-03-01, to: 2027-03-05, colors: { primary: \"#ff3d71\" }, tagline: Diskon akhir }\ncharacters:\n  - { slug: sari, name: Sari, role: host, voice: sari, rigo: { recipe: \"kit/characters/sari.json\", version: 1 }, preview: \"kit/characters/sari.png\", notes: Ramah }\n---\n";

fn seasonal() -> Core {
    parse(SEASONAL).unwrap().core()
}

#[test]
fn the_seasonal_kit_is_valid() {
    let d = parse(SEASONAL).unwrap();
    assert!(validate(&d).is_empty(), "{:?}", validate(&d));
}

#[test]
fn picks_a_voice_by_role_then_default_then_first() {
    let c = seasonal();
    let p = voice_for(&c, "Promo").unwrap();
    assert_eq!((p.id.as_str(), p.why, p.voice_id.as_deref(), p.provider.as_deref()), ("bima", "role", Some("abc"), Some("elevenlabs")));
    // the voice's style wins over `speaking`, key by key
    assert_eq!(p.style.get("energy"), Some(&json!("tinggi")));
    assert_eq!(p.style.get("pace"), Some(&json!("sedang")));
    assert_eq!(p.style.get("address"), Some(&json!("kamu")));
    let ch = voice_for(&c, "character:sari").unwrap();
    assert_eq!((ch.id.as_str(), ch.why, ch.voice.as_deref()), ("sari", "role", Some("Kore")));
    // unknown role: the default voice, even though it is not first
    let d = voice_for(&c, "explainer").unwrap();
    assert_eq!((d.id.as_str(), d.why), ("sari", "default"));
    // no default: the first
    let mut nodefault = seasonal();
    nodefault.voices[1].as_object_mut().unwrap().remove("default");
    let f = voice_for(&nodefault, "explainer").unwrap();
    assert_eq!((f.id.as_str(), f.why), ("bima", "first"));
    assert_eq!(voice_for(&nodefault, "").unwrap().why, "first");
    assert!(voice_for(&Core::default(), "promo").is_none());
}

#[test]
fn validates_voices_styles_and_roles() {
    let bad = parse("---\nname: X\nspeaking: { pace: [1] }\nvoices:\n  - { id: a, voice: K, roles: [\"character:Bad Slug\"], style: { energy: 3 } }\n  - { id: a, voice: K, roles: nope }\n---\n").unwrap();
    let codes: Vec<&str> = validate(&bad).iter().map(|i| i.code).collect();
    for c in ["kit_voice_style", "kit_voice_role", "kit_voice_id"] {
        assert!(codes.contains(&c), "{c} in {codes:?}");
    }
}

#[test]
fn a_variant_applies_only_inside_its_dates_in_document_order() {
    let c = seasonal();
    let before = resolve(&c, "2027-02-16", &[]);
    assert!(before.active.is_empty());
    assert_eq!(before.core, c);

    let r = resolve(&c, "2027-03-02", &[]);
    assert_eq!(r.active, ["ramadan-2027", "promo-akhir"]);
    let k = &r.core;
    assert_eq!(k.colors["accent"], "#0f9d58");
    assert_eq!(k.colors["primary"], "#ff3d71");
    assert_eq!(k.colors["background"], "#0b1020");
    assert_eq!((k.fonts["heading"].as_str(), k.fonts["body"].as_str()), ("Space Grotesk", "Lora"));
    assert_eq!(k.motion.as_deref(), Some("tenang"));
    // the later variant wins the tagline
    assert_eq!(k.tagline.as_deref(), Some("Diskon akhir"));
    assert_eq!(k.shape.get("radius"), Some(&json!("pill")));
    assert_eq!(k.shape.get("density"), Some(&json!("airy")));
    // the end date is included, and only the first variant is still on
    assert_eq!(resolve(&c, "2027-03-19", &[]).active, ["ramadan-2027"]);
    assert!(resolve(&c, "2027-03-20", &[]).active.is_empty());

    // voices_role: sari now speaks promo, bima no longer does
    let p = voice_for(&resolve(&c, "2027-02-20", &[]).core, "promo").unwrap();
    assert_eq!((p.id.as_str(), p.why), ("sari", "role"));
    assert_eq!(voice_for(&c, "promo").unwrap().id, "bima");

    // the theme follows the resolved core
    let css = theme_css(&resolve(&c, "2027-02-20", &[]).core, None).unwrap();
    assert!(css.contains("--aksen: #0f9d58") && css.contains("--sudut: 999px") && css.contains("--tempo: 1.25"), "{css}");
    assert!(theme_css(&c, None).unwrap().contains("--aksen: #22d3ee"));
}

#[test]
fn a_project_can_opt_out_of_one_variant_or_all() {
    let c = seasonal();
    let one = resolve(&c, "2027-03-02", &["ramadan-2027".to_string()]);
    assert_eq!(one.active, ["promo-akhir"]);
    assert_eq!(one.core.colors["accent"], "#22d3ee");
    let all = resolve(&c, "2027-03-02", &["*".to_string()]);
    assert!(all.active.is_empty());
    assert_eq!(all.core, c);
    // a disabled variant never applies
    let mut off = seasonal();
    off.variants[0].as_object_mut().unwrap().insert("enabled".into(), json!(false));
    assert_eq!(resolve(&off, "2027-03-02", &[]).active, ["promo-akhir"]);
}

#[test]
fn validates_variant_ids_ranges_and_overrides() {
    let bad = parse("---\nname: X\nvariants:\n  - { id: a, from: 2027-03-10, to: 2027-03-01 }\n  - { id: a }\n  - { from: 2027-01-01 }\n  - { id: b, colors: { accent: red }, motion: fast, voices_role: { promo: 3 } }\n---\n").unwrap();
    let v = validate(&bad);
    let at = |code: &str| v.iter().filter(|i| i.code == code).count();
    assert_eq!((at("kit_variant_range"), at("kit_variant_id")), (1, 2), "{v:?}");
    assert_eq!(at("kit_variant"), 3, "{v:?}");
}

#[test]
fn lists_characters_and_validates_their_slots() {
    let slots = characters(&seasonal());
    assert_eq!(slots.len(), 1);
    let s = &slots[0];
    assert_eq!((s.slug.as_str(), s.name.as_str(), s.voice.as_deref(), s.version), ("sari", "Sari", Some("sari"), Some(1)));
    assert_eq!(s.recipe.as_deref(), Some("kit/characters/sari.json"));
    assert_eq!(s.preview.as_deref(), Some("kit/characters/sari.png"));

    let bad = parse("---\nname: X\nvoices:\n  - { id: v1, voice: K }\ncharacters:\n  - { slug: \"Bad Slug\", name: A }\n  - { slug: ok, name: \"\" }\n  - { slug: ok, name: B, rigo: { recipe: \"../x.json\" } }\n  - { slug: c, name: C, rigo: { recipe: \"https://x.test/c.json\" }, voice: ghost }\n  - { slug: d, name: D, rigo: { recipe: \"/etc/d.json\" }, voice: v1 }\n---\n").unwrap();
    let v = validate(&bad);
    let at = |code: &str| v.iter().filter(|i| i.code == code).count();
    // bad slug, empty name, duplicate slug, three bad recipes
    assert_eq!(at("kit_character"), 6, "{v:?}");
    assert_eq!(at("kit_character_voice"), 1, "{v:?}");
    // every slot with a slug text is listed (the validator reports the bad ones)
    assert_eq!(characters(&bad.core()).len(), 5);
    assert!(
        validate(&parse("---\nname: X\ncharacters:\n  - { slug: a, name: A, rigo: { recipe: \"sari.json\" } }\n---\n").unwrap()).is_empty()
    );
}

#[test]
fn the_character_snippet_is_deterministic_and_degrades_to_a_placeholder() {
    let s = &characters(&seasonal())[0];
    let a = character_snippet(s, "assets/kit/");
    assert_eq!(a, character_snippet(s, "assets/kit"));
    assert!(a.starts_with("<div class=\"mosio-character\" data-character=\"sari\" data-recipe=\"assets/kit/characters/sari.json\""), "{a}");
    assert!(a.contains("<img class=\"mosio-character-preview\" src=\"assets/kit/characters/sari.png\" alt=\"Sari\""));
    assert!(a.contains(">rigo</span>") && a.contains("<script>") && a.trim_end().ends_with("</script>"));
    assert!(a.contains("window.__mosioRigo") && a.contains("R.mount(el,url,{transparent:true") && a.contains("h.seek(f,fps)"));
    assert!(!a.contains("http"), "no network: {a}");
    // no recipe, no preview: a bare placeholder that never mounts; markup in names is escaped
    let bare = CharacterSlot {
        slug: "x".into(),
        name: "A \"<b>\"".into(),
        role: None,
        voice: None,
        recipe: None,
        version: None,
        preview: None,
        notes: None,
    };
    let b = character_snippet(&bare, "");
    assert!(b.contains("data-recipe=\"\"") && !b.contains("<img"), "{b}");
    let named = CharacterSlot { preview: Some("p.png".into()), ..bare };
    assert!(character_snippet(&named, "").contains("alt=\"A &quot;&lt;b&gt;&quot;\""));
}

#[test]
fn remove_css_undoes_apply_css_and_leaves_the_projects_rules() {
    let core = parse(CREATOR).unwrap().core();
    let block = theme_css(&core, Some(2)).unwrap();
    for own in [
        "",
        "body { margin: 0 }\n",
        "@import url(\"x.css\");\nbody { margin: 0 }\n",
        "@charset \"utf-8\";\n\n.a { color: red }\n.b { top: 0 }",
    ] {
        let applied = apply_css(own, &block);
        assert!(applied.contains(CSS_START), "{applied}");
        assert_eq!(remove_css(&applied), own, "{applied:?}");
        // applying again replaces the block in place; removing still gives the original
        assert_eq!(remove_css(&apply_css(&applied, &block)), own);
    }
    assert_eq!(remove_css("a { b: c }\n"), "a { b: c }\n", "no block: unchanged");
    assert_eq!(
        remove_css(&format!("a {{}}\n{CSS_START} x */\nno end")),
        format!("a {{}}\n{CSS_START} x */\nno end"),
        "an unfinished block is left alone"
    );
}
