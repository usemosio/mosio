//! The machine's own fonts, for the text a page's fonts do not cover.
use crate::fonts;
use blitz_dom::FontContext;

/// The machine's fonts, where Chromium would use them: for the generic families, for emoji, and for the letters of
/// other scripts that the page's text has. fontconfig is asked, as Chromium asks it, so the answer is the machine's
/// and a page that leans on it is drawn the same only next to a Chromium on the same machine. Returns the files
/// under the names the checker knows them by ("sans-serif", ..., and "*" for a fallback). Without fontconfig, or
/// with `MNEXT_SYSTEM_FONTS=0`, nothing is added and such text stays a finding.
pub(crate) fn system_fonts(ctx: &mut FontContext, html: &str) -> Vec<(String, Vec<u8>)> {
    use blitz_dom::fontique::{FontInfoOverride, FontWeight, GenericFamily, Script};
    let mut out = vec![];
    if std::env::var("MNEXT_SYSTEM_FONTS").is_ok_and(|v| v == "0") { return out; }
    // the file fontconfig answers a pattern with, and whether that face is a bold one
    let fc = |pattern: &str| -> Option<(bool, Vec<u8>)> {
        let text = fonts::matched("%{weight}\n%{file}", pattern)?;
        let (weight, path) = text.split_once('\n')?;
        if path.trim().is_empty() { return None; }
        Some((weight.trim().parse::<f32>().unwrap_or(80.0) >= 180.0, std::fs::read(path.trim()).ok()?))
    };
    // Every font goes in under a name of its own, so a page's @font-face of the same family cannot stand in for it.
    let mut names = vec![];
    // Chromium's standard fonts on Linux are these names, which fontconfig answers with what the machine has
    for (generic, css, asked) in [(GenericFamily::SansSerif, "sans-serif", "Arial"), (GenericFamily::Serif, "serif", "Times New Roman"), (GenericFamily::Monospace, "monospace", "Courier New"), (GenericFamily::SystemUi, "system-ui", "system-ui")] {
        let name = format!("mnext {css}");
        let mut seen: Vec<Vec<u8>> = vec![];
        for style in ["", ":bold", ":italic", ":bold:italic"] {
            let Some((_, bytes)) = fc(&format!("{asked}{style}")) else { continue };
            if seen.contains(&bytes) { continue; }
            // the regular file first: the checker reads a family's letters from it, canvas text takes all four
            out.push((css.to_string(), bytes.clone()));
            seen.push(bytes.clone());
            ctx.collection.register_fonts(bytes.into(), Some(FontInfoOverride { family_name: Some(&name), ..Default::default() }));
        }
        // and the family's other weights, which Chromium has too (a 600 takes the semibold file when there is one)
        let family = fonts::matched("%{family[0]}", asked).unwrap_or_default();
        if !family.trim().is_empty() {
            for path in fonts::listed("%{file}\n", &format!(":family={}", family.trim())).unwrap_or_default().lines().take(40) {
                let Ok(bytes) = std::fs::read(path.trim()) else { continue };
                if seen.contains(&bytes) { continue; }
                seen.push(bytes.clone());
                ctx.collection.register_fonts(bytes.into(), Some(FontInfoOverride { family_name: Some(&name), ..Default::default() }));
            }
        }
        // by name, because a generic family always has the machine's own list after ours (see GENERIC_NAMES)
        if let Some(id) = ctx.collection.family_id(&name) {
            ctx.collection.set_generic_families(generic, std::iter::once(id));
            names.push((generic, name));
        }
    }
    let _ = blitz_dom::util::GENERIC_NAMES.set(names);
    // Where `monospace` comes first in the list, Chromium asks fontconfig for that name itself too, after the list and
    // before a font for the character alone: in the regular style that adds nothing, in bold or italic it is this file
    for style in [":bold", ":italic", ":bold:italic"] {
        let Some((_, bytes)) = fc(&format!("monospace{style}")) else { continue };
        if out.iter().any(|f| f.1 == bytes) { continue; }
        // (under its own name: no other text falls back to it, nor does canvas text)
        out.push((blitz_dom::util::MONOSPACE_ITSELF.into(), bytes.clone()));
        ctx.collection.register_fonts(bytes.into(), Some(FontInfoOverride { family_name: Some(blitz_dom::util::MONOSPACE_ITSELF), ..Default::default() }));
    }
    // Emoji: clusters shown as emoji take this font first (see vendor/parley); fontconfig's own list follows it.
    #[cfg(not(target_os = "macos"))]
    let emoji = fc("emoji");
    // (macOS: that file is near 200 MB, so only for a page that writes or spells out a character that could be one)
    #[cfg(target_os = "macos")]
    let emoji = if html.contains("&#") || html.contains("\\u") || html.chars().any(|c| c as u32 >= 0x2030) { fc("emoji") } else { None };
    if let Some((_, bytes)) = emoji {
        out.push(("*".into(), bytes.clone()));
        let ids: Vec<_> = ctx.collection.register_fonts(bytes.into(), Some(FontInfoOverride { family_name: Some("mnext emoji"), ..Default::default() })).into_iter().map(|f| f.0).collect();
        ctx.collection.set_generic_families(GenericFamily::Emoji, ids.into_iter());
    }
    // A letter or sign none of the page's fonts has: Chromium asks fontconfig for a font that has that character,
    // takes the one file it answers, and thickens or slants it itself when the text is bold or italic and the
    // file is not. So each such file is a family of its own here, marked regular so that bold text thickens it.
    let mut files: Vec<(Vec<u8>, Vec<blitz_dom::fontique::FamilyId>)> = vec![];
    let mut fallback = |ctx: &mut FontContext, out: &mut Vec<(String, Vec<u8>)>, c: char| -> Vec<blitz_dom::fontique::FamilyId> {
        let Some((bold, bytes)) = fc(&format!(":charset={:x}:scalable=true", c as u32)) else { return vec![] };
        if let Some(f) = files.iter().find(|f| f.0 == bytes) { return f.1.clone(); }
        out.push(("*".into(), bytes.clone()));
        let name = format!("mnext fallback {}", files.len());
        let weight = if bold { None } else { Some(FontWeight::new(390.0)) };
        let ids: Vec<_> = ctx.collection.register_fonts(bytes.clone().into(), Some(FontInfoOverride { family_name: Some(&name), weight, ..Default::default() })).into_iter().map(|f| f.0).collect();
        files.push((bytes, ids.clone()));
        ids
    };
    // signs shown as text (arrows, check marks, stars) take the script of the letters around them
    let mut signs: Vec<blitz_dom::fontique::FamilyId> = vec![];
    let mut asked: Vec<char> = vec![];
    // (also those a script or an entity spells out: "\u2713", "\u{2713}", "&#10003;", "&#x2713;")
    let spelled = |mark: &str, radix: u32| {
        html.split(mark).skip(1).filter_map(move |rest| {
            let digits: String = rest.trim_start_matches('{').chars().take(5).take_while(|c| c.is_digit(radix)).collect();
            u32::from_str_radix(&digits, radix).ok().and_then(char::from_u32)
        }).collect::<Vec<_>>()
    };
    let named: Vec<char> = [("&larr;", '\u{2190}'), ("&uarr;", '\u{2191}'), ("&rarr;", '\u{2192}'), ("&darr;", '\u{2193}'), ("&harr;", '\u{2194}'), ("&rArr;", '\u{21d2}'), ("&check;", '\u{2713}'), ("&cross;", '\u{2717}'), ("&starf;", '\u{2605}'), ("&star;", '\u{2606}')]
        .iter().filter(|e| html.contains(e.0)).map(|e| e.1).collect();
    let written = [spelled("\\u", 16), spelled("&#x", 16), spelled("&#", 10), named].concat();
    for c in html.chars().chain(written).filter(|c| matches!(*c as u32, 0x2070..=0x2bff | 0x3000..=0x303f | 0x1f000..=0x1faff)) {
        // Chromium asks for each sign's font by itself. These are drawn by the emoji font (Unicode's
        // Emoji_Presentation and the keycap mark): the file fontconfig has for one must not take other signs.
        if asked.contains(&c) || asked.len() > 200 || matches!(c as u32, 0x20e3 | 0x231a..=0x231b | 0x23e9..=0x23ec | 0x23f0 | 0x23f3 | 0x25fd..=0x25fe | 0x2614..=0x2615 | 0x2648..=0x2653
            | 0x267f | 0x2693 | 0x26a1 | 0x26aa..=0x26ab | 0x26bd..=0x26be | 0x26c4..=0x26c5 | 0x26ce | 0x26d4 | 0x26ea | 0x26f2..=0x26f3 | 0x26f5 | 0x26fa | 0x26fd | 0x2705 | 0x270a..=0x270b
            | 0x2728 | 0x274c | 0x274e | 0x2753..=0x2755 | 0x2757 | 0x2795..=0x2797 | 0x27b0 | 0x27bf | 0x2b1b..=0x2b1c | 0x2b50 | 0x2b55 | 0x1f1e6..=0x1f1ff | 0x1f300..=0x1faff) { continue; }
        asked.push(c);
        for id in fallback(ctx, &mut out, c) { if !signs.contains(&id) { signs.push(id); } }
    }
    // the scripts of the page's own text, each with the font fontconfig gives for its first letter
    let script = |c: char| -> Option<&'static [u8; 4]> {
        Some(match c as u32 {
            0x0370..=0x03ff | 0x1f00..=0x1fff => b"Grek", 0x0400..=0x052f => b"Cyrl", 0x0590..=0x05ff => b"Hebr",
            0x0600..=0x06ff | 0x0750..=0x077f | 0xfb50..=0xfdff | 0xfe70..=0xfeff => b"Arab", 0x0900..=0x097f => b"Deva", 0x0e00..=0x0e7f => b"Thai",
            0x3040..=0x309f => b"Hira", 0x30a0..=0x30ff => b"Kana", 0x1100..=0x11ff | 0x3130..=0x318f | 0xac00..=0xd7af => b"Hang",
            0x2e80..=0x2fdf | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff | 0x20000..=0x2ffff => b"Hani",
            _ => return None,
        })
    };
    let mut done: Vec<&[u8; 4]> = vec![];
    for c in html.chars() {
        let Some(tag) = script(c) else { continue };
        if done.contains(&tag) { continue; }
        done.push(tag);
        let mut ids = fallback(ctx, &mut out, c);
        for id in &signs { if !ids.contains(id) { ids.push(*id); } }
        ctx.collection.set_fallbacks(Script::from_bytes(*tag), ids.into_iter());
    }
    for tag in [b"Latn", b"Zyyy", b"Zinh", b"Zzzz"] {
        let key = Script::from_bytes(*tag);
        let mut ids = signs.clone();
        for id in ctx.collection.fallback_families(key).collect::<Vec<_>>() { if !ids.contains(&id) { ids.push(id); } }
        ctx.collection.set_fallbacks(key, ids.into_iter());
    }
    out
}
