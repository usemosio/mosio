//! `ctx.filter`: CSS filter functions as Skia image filters.
use super::color;
use skia_safe::{self as sk, Color4f, TileMode};

/// The colour matrices of the CSS filter functions, from the Filter Effects specification.
fn matrix(m: [f32; 9], add: f32) -> [f32; 20] {
    [m[0], m[1], m[2], 0.0, add, m[3], m[4], m[5], 0.0, add, m[6], m[7], m[8], 0.0, add, 0.0, 0.0, 0.0, 1.0, 0.0]
}

/// `ctx.filter`: a list of CSS filter functions, applied to each drawing in the canvas's own pixels (`k` of them to a
/// CSS px). Ok(None) is "none"; Err(true) a string Chromium ignores; Err(false) one that is not drawn here (url()).
pub(super) fn filter(text: &str, k: f32) -> Result<Option<sk::ImageFilter>, bool> {
    let text = text.trim().to_ascii_lowercase();
    if text == "none" { return Ok(None); }
    // the functions, each with what is between its brackets (which may have brackets of its own)
    let (mut list, mut rest) = (vec![], text.as_str());
    while !rest.is_empty() {
        let open = rest.find('(').ok_or(true)?;
        let mut depth = 0;
        let close = rest.char_indices().skip(open).find(|&(_, c)| { if c == '(' { depth += 1 } else if c == ')' { depth -= 1 } depth == 0 }).ok_or(true)?.0;
        list.push((rest[..open].trim(), rest[open + 1..close].trim()));
        rest = rest[close + 1..].trim_start();
    }
    if list.is_empty() { return Err(true); }
    let px = |v: &str| v.strip_suffix("px").or((v == "0").then_some(v)).and_then(|v| v.parse::<f32>().ok()).ok_or(true);
    let amount = |v: &str| if v.is_empty() { Ok(1.0) } else { v.strip_suffix('%').map(|p| p.parse::<f32>().map(|p| p / 100.0)).unwrap_or_else(|| v.parse::<f32>()).ok().filter(|a| *a >= 0.0).ok_or(true) };
    let mut out: Option<sk::ImageFilter> = None;
    for (name, arg) in list {
        let colours = |m: [f32; 20], input| sk::image_filters::color_filter(sk::color_filters::matrix_row_major(&m, None), input, None);
        out = match name {
            "blur" => { let r = if arg.is_empty() { 0.0 } else { px(arg)? }; if r < 0.0 { return Err(true); } if r == 0.0 { out } else { sk::image_filters::blur((r * k, r * k), TileMode::Decal, out, None) } }
            "brightness" => { let a = amount(arg)?; colours(matrix([a, 0.0, 0.0, 0.0, a, 0.0, 0.0, 0.0, a], 0.0), out) }
            "contrast" => { let a = amount(arg)?; colours(matrix([a, 0.0, 0.0, 0.0, a, 0.0, 0.0, 0.0, a], 0.5 - 0.5 * a), out) }
            "invert" => { let a = amount(arg)?.min(1.0); let d = 1.0 - 2.0 * a; colours(matrix([d, 0.0, 0.0, 0.0, d, 0.0, 0.0, 0.0, d], a), out) }
            "opacity" => { let a = amount(arg)?.min(1.0); let mut m = matrix([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], 0.0); m[18] = a; colours(m, out) }
            "grayscale" => { let g = 1.0 - amount(arg)?.min(1.0); colours(matrix([0.2126 + 0.7874 * g, 0.7152 - 0.7152 * g, 0.0722 - 0.0722 * g, 0.2126 - 0.2126 * g, 0.7152 + 0.2848 * g, 0.0722 - 0.0722 * g, 0.2126 - 0.2126 * g, 0.7152 - 0.7152 * g, 0.0722 + 0.9278 * g], 0.0), out) }
            "sepia" => { let g = 1.0 - amount(arg)?.min(1.0); colours(matrix([0.393 + 0.607 * g, 0.769 - 0.769 * g, 0.189 - 0.189 * g, 0.349 - 0.349 * g, 0.686 + 0.314 * g, 0.168 - 0.168 * g, 0.272 - 0.272 * g, 0.534 - 0.534 * g, 0.131 + 0.869 * g], 0.0), out) }
            "saturate" => { let a = amount(arg)?; colours(matrix([0.213 + 0.787 * a, 0.715 - 0.715 * a, 0.072 - 0.072 * a, 0.213 - 0.213 * a, 0.715 + 0.285 * a, 0.072 - 0.072 * a, 0.213 - 0.213 * a, 0.715 - 0.715 * a, 0.072 + 0.928 * a], 0.0), out) }
            "hue-rotate" => {
                let turn = [("deg", std::f32::consts::PI / 180.0), ("grad", std::f32::consts::PI / 200.0), ("rad", 1.0), ("turn", std::f32::consts::TAU)].iter().find_map(|(u, f)| arg.strip_suffix(u).and_then(|v| v.parse::<f32>().ok()).map(|v| v * f));
                let (s, c) = turn.or((arg.is_empty() || arg == "0").then_some(0.0)).ok_or(true)?.sin_cos();
                colours(matrix([0.213 + c * 0.787 - s * 0.213, 0.715 - c * 0.715 - s * 0.715, 0.072 - c * 0.072 + s * 0.928, 0.213 - c * 0.213 + s * 0.143, 0.715 + c * 0.285 + s * 0.140, 0.072 - c * 0.072 - s * 0.283, 0.213 - c * 0.213 - s * 0.787, 0.715 - c * 0.715 + s * 0.715, 0.072 + c * 0.928 + s * 0.072], 0.0), out)
            }
            "drop-shadow" => {
                // two or three lengths, and a colour before or after them
                let (mut lengths, mut shade, mut word, mut depth) = (vec![], String::new(), String::new(), 0);
                for c in arg.chars().chain([' ']) {
                    if c == '(' { depth += 1 } else if c == ')' { depth -= 1 }
                    if c != ' ' || depth > 0 { word.push(c); continue; }
                    if word.is_empty() { continue; }
                    match px(&word) { Ok(v) => lengths.push(v), Err(_) => shade = word.clone() }
                    word.clear();
                }
                if !(2..=3).contains(&lengths.len()) { return Err(true); }
                let shade = if shade.is_empty() { Color4f::new(0.0, 0.0, 0.0, 1.0) } else { color(&shade).ok_or(true)? };
                let sigma = lengths.get(2).copied().unwrap_or(0.0) * k;
                sk::image_filters::drop_shadow((lengths[0] * k, lengths[1] * k), (sigma, sigma), shade, None, out, None)
            }
            "url" => return Err(false),
            _ => return Err(true),
        };
    }
    Ok(out)
}
