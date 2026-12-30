//! What src/fonts.rs asks fontconfig, asked of the machine's font collection on macOS and Windows (CoreText and
//! DirectWrite, through the crates that lay the page out and draw it). The questions and answers keep fontconfig's
//! form, as far as mnext uses it: a pattern `Name[:bold][:italic]`, `:charset=<hex>...` or `:family=Name`, and
//! `%{weight}`, `%{file}` and `%{family[0]}` in the format.
use blitz_dom::fontique::{Collection, CollectionOptions, FamilyInfo, FontInfo, FontStyle, FontWeight, FontWidth, GenericFamily, SourceKind};
use std::cell::RefCell;

/// Skia's font manager, made once: every new one reads the machine's whole font list.
pub fn manager() -> skia_safe::FontMgr {
    thread_local! { static MANAGER: skia_safe::FontMgr = skia_safe::FontMgr::new(); }
    MANAGER.with(Clone::clone)
}

/// The machine's fonts alone, without those of the page.
fn machine<T>(f: impl FnOnce(&mut Collection) -> T) -> T {
    thread_local! { static MACHINE: RefCell<Collection> = RefCell::new(Collection::new(CollectionOptions::default())); }
    MACHINE.with(|m| f(&mut m.borrow_mut()))
}

/// A family by its name; the names that stand for whatever the machine has are the collection's own generic ones.
fn family(name: &str) -> Option<FamilyInfo> {
    let generic = match name { "system-ui" => GenericFamily::SystemUi, "emoji" => GenericFamily::Emoji, "monospace" => GenericFamily::Monospace, _ => return machine(|m| m.family_by_name(name)) };
    machine(|m| { let ids: Vec<_> = m.generic_families(generic).collect(); ids.into_iter().find_map(|id| m.family(id)) })
}

/// The family the system itself takes a character from that the text's own font does not have.
fn family_with(c: char) -> Option<FamilyInfo> {
    let found = manager().match_family_style_character("Arial", skia_safe::FontStyle::normal(), &[], c as i32)?;
    // (macOS: newer PingFang files have no outlines but Apple's own kind, which only the system's text layout draws)
    let unusual = found.read_table_tags().is_some_and(|t| t.contains(&u32::from_be_bytes(*b"hvgl")) && !t.contains(&u32::from_be_bytes(*b"glyf")));
    machine(|m| m.family_by_name(if unusual { "Heiti SC".to_string() } else { found.family_name() }.as_str()))
}

fn file(font: &FontInfo) -> Option<&str> {
    match font.source().kind() { SourceKind::Path(p) => p.to_str(), SourceKind::Memory(_) => None }
}

/// fontconfig's weights: 80 is regular, 200 bold.
fn answer(format: &str, family: &FamilyInfo, font: &FontInfo) -> Option<String> {
    let weight = if font.weight().value() >= 600.0 { "200" } else { "80" };
    Some(format.replace("%{weight}", weight).replace("%{family[0]}", family.name()).replace("%{file}", file(font)?))
}

/// The font the machine has for a pattern. Unlike fontconfig, which always names one, this gives none for a family
/// or a character the machine does not have: such text stays a finding.
pub fn matched(format: &str, pattern: &str) -> Option<String> {
    let mut parts = pattern.split(':');
    let name = parts.next()?;
    let (mut bold, mut italic, mut letter) = (false, false, None);
    for p in parts {
        match p {
            "bold" => bold = true,
            "italic" => italic = true,
            p => if let Some(hex) = p.strip_prefix("charset=") { letter = Some(char::from_u32(u32::from_str_radix(hex, 16).ok()?)?); },
        }
    }
    let family = match letter { Some(c) => family_with(c)?, None => family(name)? };
    let font = family.match_font(FontWidth::NORMAL, if italic { FontStyle::Italic } else { FontStyle::Normal }, if bold { FontWeight::BOLD } else { FontWeight::NORMAL }, true)?;
    answer(format, &family, font)
}

/// Every font of the machine in the family a pattern names, each file once.
pub fn listed(format: &str, pattern: &str) -> Option<String> {
    let Some(family) = family(pattern.strip_prefix(":family=")?) else { return Some(String::new()) };
    let (mut seen, mut text) = (vec![], String::new());
    for font in family.fonts() {
        let Some(f) = file(font) else { continue };
        if seen.contains(&f) { continue; }
        seen.push(f);
        text.push_str(&answer(format, &family, font)?);
    }
    Some(text)
}
