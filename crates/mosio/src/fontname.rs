//! Family names of a font file, read from its `name` table in Rust: no fc-scan, no fontconfig, the same answer on
//! Linux, macOS and Windows. TrueType/OpenType (`.ttf`, `.otf`) and collections (`.ttc`); WOFF/WOFF2 are refused
//! with a pointer to convert them.
//!
//! Two kinds of family name matter to captions. The legacy family (name ID 1) is what libass matches a font from
//! `fontsdir` by on every platform; the typographic family (name ID 16) groups the weights of a family ("Inter" for
//! "Inter ExtraBold") and is what fontconfig also offers on Linux. A track may name either; [`resolve`] turns the name
//! into the legacy family of one declared face, so the generated script finds that face on any font provider (libass
//! uses DirectWrite on Windows and CoreText on macOS, which never see the private fontconfig file).

/// The names of one face.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Face {
    /// name ID 1, every language
    pub family: Vec<String>,
    /// name ID 16, every language (empty when the font has none)
    pub typographic: Vec<String>,
    /// OS/2 usWeightClass (400 when the font has no OS/2 table)
    pub weight: u16,
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(o..o + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

fn table<'a>(b: &'a [u8], sfnt: usize, tag: &[u8; 4]) -> Option<&'a [u8]> {
    let n = u16_at(b, sfnt + 4)? as usize;
    (0..n).find_map(|i| {
        let r = sfnt + 12 + i * 16;
        (b.get(r..r + 4)? == tag).then_some(())?;
        let (off, len) = (u32_at(b, r + 8)? as usize, u32_at(b, r + 12)? as usize);
        b.get(off..off.checked_add(len)?)
    })
}

fn push(v: &mut Vec<String>, s: String) {
    let s = s.trim().to_string();
    if !s.is_empty() && !v.contains(&s) {
        v.push(s);
    }
}

fn face_at(b: &[u8], sfnt: usize) -> Result<Face, String> {
    let ver = u32_at(b, sfnt).ok_or("truncated font header")?;
    if !matches!(ver, 0x0001_0000 | 0x4F54_544F | 0x7472_7565) {
        return Err("not a TrueType/OpenType font".into());
    }
    let name = table(b, sfnt, b"name").ok_or("the font has no name table")?;
    let (count, strings) = (u16_at(name, 2).ok_or("truncated name table")? as usize, u16_at(name, 4).unwrap_or(0) as usize);
    let mut f = Face { family: vec![], typographic: vec![], weight: 400 };
    for i in 0..count {
        let r = 6 + i * 12;
        let (Some(platform), Some(encoding), Some(id), Some(len), Some(off)) =
            (u16_at(name, r), u16_at(name, r + 2), u16_at(name, r + 6), u16_at(name, r + 8), u16_at(name, r + 10))
        else {
            break;
        };
        if id != 1 && id != 16 {
            continue;
        }
        let Some(raw) = name.get(strings + off as usize..strings + off as usize + len as usize) else { continue };
        let text = match (platform, encoding) {
            // Unicode and Windows: UTF-16BE (Windows symbol fonts too)
            (0, _) | (3, 0 | 1 | 10) => {
                String::from_utf16_lossy(&raw.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect::<Vec<_>>())
            }
            // Macintosh Roman: the ASCII range is what family names use
            (1, 0) => raw.iter().map(|&c| if c.is_ascii() { c as char } else { '\u{FFFD}' }).collect(),
            _ => continue,
        };
        push(if id == 1 { &mut f.family } else { &mut f.typographic }, text);
    }
    if f.family.is_empty() && f.typographic.is_empty() {
        return Err("the font's name table has no family name".into());
    }
    if let Some(w) = table(b, sfnt, b"OS/2").and_then(|t| u16_at(t, 4)) {
        f.weight = w;
    }
    Ok(f)
}

/// Every face in a font file's bytes.
pub fn faces(b: &[u8]) -> Result<Vec<Face>, String> {
    match b.get(..4) {
        Some(b"ttcf") => {
            let n = u32_at(b, 8).ok_or("truncated collection header")? as usize;
            (0..n.min(256)).map(|i| face_at(b, u32_at(b, 12 + i * 4).ok_or("truncated collection header")? as usize)).collect()
        }
        Some(b"wOFF" | b"wOF2") => Err("WOFF/WOFF2 web fonts are not supported for captions; use the TTF or OTF file".into()),
        _ => face_at(b, 0).map(|f| vec![f]),
    }
}

/// All family names (legacy and typographic) of the faces, sorted and without duplicates.
pub fn all_families(faces: &[Face]) -> Vec<String> {
    let mut v: Vec<String> = faces.iter().flat_map(|f| f.family.iter().chain(&f.typographic).cloned()).collect();
    v.sort();
    v.dedup();
    v
}

/// The legacy family (name ID 1) to write in a script for the family a track asks for, or `None` when no face has
/// it. A legacy name is kept as written (exact case-insensitive match). A typographic name picks the face whose weight
/// is nearest to the one asked for (700 bold, 400 regular), lighter on a tie, then the first declared.
pub fn resolve(faces: &[Face], want: &str, bold: bool) -> Option<String> {
    if faces.iter().any(|f| f.family.iter().any(|n| n.eq_ignore_ascii_case(want))) {
        return Some(want.to_string());
    }
    let target: i32 = if bold { 700 } else { 400 };
    faces
        .iter()
        .filter(|f| f.typographic.iter().any(|n| n.eq_ignore_ascii_case(want)) && !f.family.is_empty())
        .min_by_key(|f| ((i32::from(f.weight) - target).abs(), f.weight))
        .map(|f| f.family[0].clone())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A minimal sfnt with a `name` table (Windows UTF-16BE records for ID 1 and, when given, ID 16; a Mac Roman
    /// copy of ID 1) and an OS/2 table carrying only the weight.
    pub(crate) fn font(family: &str, typographic: Option<&str>, weight: u16) -> Vec<u8> {
        let mut recs: Vec<(u16, u16, u16, Vec<u8>)> =
            vec![(1, 0, 1, family.as_bytes().to_vec()), (3, 1, 1, family.encode_utf16().flat_map(u16::to_be_bytes).collect())];
        if let Some(t) = typographic {
            recs.push((3, 1, 16, t.encode_utf16().flat_map(u16::to_be_bytes).collect()));
        }
        let mut name = vec![];
        name.extend(0u16.to_be_bytes());
        name.extend((recs.len() as u16).to_be_bytes());
        name.extend((6 + 12 * recs.len() as u16).to_be_bytes());
        let mut strings: Vec<u8> = vec![];
        for (p, e, id, s) in &recs {
            for v in [*p, *e, 0x409, *id, s.len() as u16, strings.len() as u16] {
                name.extend(v.to_be_bytes());
            }
            strings.extend(s);
        }
        name.extend(strings);
        let mut os2 = vec![0u8; 6];
        os2[4..6].copy_from_slice(&weight.to_be_bytes());
        let tables: [(&[u8; 4], Vec<u8>); 2] = [(b"OS/2", os2), (b"name", name)];
        let mut out = vec![];
        out.extend(0x0001_0000u32.to_be_bytes());
        out.extend((tables.len() as u16).to_be_bytes());
        out.extend([0u8; 6]);
        let mut off = 12 + 16 * tables.len();
        for (tag, t) in &tables {
            out.extend(*tag);
            out.extend(0u32.to_be_bytes());
            out.extend((off as u32).to_be_bytes());
            out.extend((t.len() as u32).to_be_bytes());
            off += t.len();
        }
        for (_, t) in tables {
            out.extend(t);
        }
        out
    }

    #[test]
    fn reads_the_legacy_and_typographic_family_and_the_weight() {
        let f = faces(&font("Inter ExtraBold", Some("Inter"), 800)).unwrap();
        assert_eq!(f, vec![Face { family: vec!["Inter ExtraBold".into()], typographic: vec!["Inter".into()], weight: 800 }]);
        assert_eq!(all_families(&f), ["Inter", "Inter ExtraBold"]);
        let lilita = faces(&font("Lilita One", None, 400)).unwrap();
        assert_eq!(all_families(&lilita), ["Lilita One"]);
    }

    #[test]
    fn a_collection_lists_every_face() {
        let (a, b) = (font("A Sans", None, 400), font("B Serif", None, 400));
        let mut ttc = b"ttcf".to_vec();
        ttc.extend(0x0001_0000u32.to_be_bytes());
        ttc.extend(2u32.to_be_bytes());
        let base = 12 + 8;
        ttc.extend((base as u32).to_be_bytes());
        ttc.extend(((base + a.len()) as u32).to_be_bytes());
        // table offsets in a collection are from the start of the file
        let shift = |mut f: Vec<u8>, by: usize| {
            for i in 0..2 {
                let r = 12 + i * 16 + 8;
                let o = u32::from_be_bytes(f[r..r + 4].try_into().unwrap()) as usize + by;
                f[r..r + 4].copy_from_slice(&(o as u32).to_be_bytes());
            }
            f
        };
        let (la, lb) = (a.len(), b.len());
        ttc.extend(shift(a, base));
        ttc.extend(shift(b, base + la));
        assert_eq!(ttc.len(), base + la + lb);
        assert_eq!(all_families(&faces(&ttc).unwrap()), ["A Sans", "B Serif"]);
    }

    #[test]
    fn garbage_and_web_fonts_are_refused_with_a_reason() {
        assert!(faces(b"hello world, not a font").is_err());
        assert!(faces(b"").is_err());
        assert!(faces(b"wOF2\0\0\0\0").unwrap_err().contains("TTF or OTF"));
    }

    #[test]
    fn a_typographic_name_resolves_to_the_legacy_family_of_the_nearest_weight() {
        let fs: Vec<Face> = [font("Inter Medium", Some("Inter"), 500), font("Inter ExtraBold", Some("Inter"), 800)]
            .iter()
            .flat_map(|b| faces(b).unwrap())
            .collect();
        assert_eq!(resolve(&fs, "Inter", true).as_deref(), Some("Inter ExtraBold"));
        assert_eq!(resolve(&fs, "inter", false).as_deref(), Some("Inter Medium"));
        assert_eq!(resolve(&fs, "Inter Medium", true).as_deref(), Some("Inter Medium"), "a legacy name is kept");
        assert_eq!(resolve(&fs, "Roboto", true), None);
        let bold = faces(&font("Inter", None, 700)).unwrap();
        assert_eq!(resolve(&bold, "Inter", true).as_deref(), Some("Inter"));
    }

    /// A real font when the host has one (MOSIO_TEST_FONT, default Debian's Inter Bold); skipped otherwise.
    #[test]
    fn reads_a_real_font() {
        let p = std::env::var("MOSIO_TEST_FONT").unwrap_or_else(|_| "/usr/share/fonts/opentype/inter/Inter-Bold.otf".into());
        let Ok(b) = std::fs::read(&p) else {
            eprintln!("SKIPPED reads_a_real_font: no {p}");
            return;
        };
        let f = faces(&b).unwrap();
        assert!(all_families(&f).iter().any(|n| n == "Inter"), "{f:?}");
    }
}
