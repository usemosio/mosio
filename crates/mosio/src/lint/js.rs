use super::*;

// ---------------------------------------------------------------------------------------------------------------
// JavaScript text: comments blanked (`plain`), and strings blanked too (`skel`), both byte-aligned with the source.

pub(super) struct Js {
    /// index into the scene's file list
    pub(super) file: usize,
    /// byte offset of this script inside its file
    pub(super) base: usize,
    pub(super) src: String,
    pub(super) plain: String,
    pub(super) skel: String,
    /// the matching bracket of every bracket byte (same bracket type), `NONE` when unmatched
    pub(super) pairs: Vec<u32>,
    /// bracket nesting depth at every byte
    pub(super) depth: Vec<u16>,
    /// bytes of code that runs after an asynchronous step (await, then, a timer)
    pub(super) late: Vec<bool>,
}

pub(super) const NONE: u32 = u32::MAX;

impl Js {
    pub(super) fn new(file: usize, base: usize, src: &str) -> Js {
        let (plain, skel) = mask(src);
        let sk = skel.as_bytes();
        let mut pairs = vec![NONE; sk.len()];
        let mut depth = vec![0u16; sk.len()];
        let mut stack: Vec<usize> = Vec::new();
        for (i, &c) in sk.iter().enumerate() {
            match c {
                b'(' | b'[' | b'{' => stack.push(i),
                b')' | b']' | b'}' => {
                    let want = match c {
                        b')' => b'(',
                        b']' => b'[',
                        _ => b'{',
                    };
                    if let Some(&o) = stack.last()
                        && sk[o] == want
                    {
                        stack.pop();
                        pairs[o] = i as u32;
                        pairs[i] = o as u32;
                    }
                }
                _ => {}
            }
            depth[i] = stack.len().min(u16::MAX as usize) as u16;
        }
        let mut js = Js { file, base, src: src.to_string(), plain, skel, pairs, depth, late: Vec::new() };
        js.late = late_code(&js);
        js
    }
}

pub(super) fn mask(src: &str) -> (String, String) {
    let b = src.as_bytes();
    let mut plain = b.to_vec();
    let mut skel = b.to_vec();
    let mut i = 0;
    let mut no_regex_before = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                plain[i] = b' ';
                skel[i] = b' ';
                i += 1;
            }
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            let end = src[i + 2..].find("*/").map_or(b.len(), |e| i + 2 + e + 2);
            for k in i..end {
                if b[k] != b'\n' {
                    plain[k] = b' ';
                    skel[k] = b' ';
                }
            }
            i = end;
        } else if c == b'/' && i >= no_regex_before && regex_allowed(b, i) {
            // a regex literal: blank it so quotes and brackets inside it cannot desync the scan
            let mut k = i + 1;
            let mut class = false;
            while k < b.len() && b[k] != b'\n' {
                match b[k] {
                    b'\\' => k += 1,
                    b'[' => class = true,
                    b']' => class = false,
                    b'/' if !class => break,
                    _ => {}
                }
                k += 1;
            }
            if k < b.len() && b[k] == b'/' {
                for x in &mut skel[i + 1..k] {
                    if *x != b'\n' {
                        *x = b' ';
                    }
                }
                i = k + 1;
            } else {
                // no `/` up to the end of this line closes a regex, so no later `/` on it can either: scanning
                // again from each of them would be quadratic on a line like `/[/[/[...`
                no_regex_before = k;
                i += 1;
            }
        } else if c == b'"' || c == b'\'' || c == b'`' {
            i += 1;
            while i < b.len() && b[i] != c {
                if b[i] == b'\\' {
                    skel[i] = b' ';
                    i += 1;
                    if i >= b.len() {
                        break;
                    }
                }
                if b[i] != b'\n' {
                    skel[i] = b' ';
                }
                i += 1;
            }
            i += 1;
        } else {
            i += 1;
        }
    }
    // only whole characters inside comments/strings were replaced by ASCII spaces, so both stay valid UTF-8
    (String::from_utf8(plain).unwrap_or_default(), String::from_utf8(skel).unwrap_or_default())
}

/// A `/` at `i` starts a regex literal when the previous significant byte cannot end an expression.
pub(super) fn regex_allowed(b: &[u8], i: usize) -> bool {
    let prev = b[..i].iter().rev().find(|c| !c.is_ascii_whitespace());
    match prev {
        None => true,
        Some(&c) => b"(,=:[!&|?{};+-*%<>~^".contains(&c),
    }
}

pub(super) fn close_of(js: &Js, open: usize) -> Option<usize> {
    let c = *js.pairs.get(open)?;
    (c != NONE && c as usize > open).then_some(c as usize)
}

pub(super) fn open_of(js: &Js, close: usize) -> Option<usize> {
    let o = *js.pairs.get(close)?;
    (o != NONE && (o as usize) < close).then_some(o as usize)
}

/// Top-level comma-separated spans strictly inside `open..close`.
pub(super) fn split_top(skel: &[u8], open: usize, close: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = open + 1;
    for (i, &c) in skel.iter().enumerate().take(close).skip(open + 1) {
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b',' if depth == 0 => {
                out.push((start, i));
                start = i + 1;
            }
            _ => {}
        }
    }
    if skel[start..close].iter().any(|c| !c.is_ascii_whitespace()) {
        out.push((start, close));
    }
    out
}

pub(super) fn trim_span(s: &[u8], (mut a, mut b): (usize, usize)) -> (usize, usize) {
    while a < b && s[a].is_ascii_whitespace() {
        a += 1;
    }
    while b > a && s[b - 1].is_ascii_whitespace() {
        b -= 1;
    }
    (a, b)
}

/// A JS value as written: raw source text.
pub(super) type Obj = BTreeMap<String, String>;

/// Parse an object literal at `span` (top-level keys only, raw values). `None` if it is not a literal object.
pub(super) fn parse_obj(js: &Js, span: (usize, usize)) -> Option<Obj> {
    let sk = js.skel.as_bytes();
    let (a, b) = trim_span(sk, span);
    if a >= b || sk[a] != b'{' || close_of(js, a) != Some(b - 1) {
        return None;
    }
    let mut o = Obj::new();
    for e in split_top(sk, a, b - 1) {
        let (ea, eb) = trim_span(sk, e);
        if ea >= eb {
            continue;
        }
        let mut depth = 0i32;
        let mut colon = None;
        for (i, &c) in sk.iter().enumerate().take(eb).skip(ea) {
            match c {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth -= 1,
                b':' if depth == 0 => {
                    colon = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let src = js.plain.as_str();
        match colon {
            Some(c) => {
                let key = src[ea..c].trim().trim_matches(|ch| ch == '"' || ch == '\'').to_string();
                o.insert(key, src[c + 1..eb].trim().to_string());
            }
            None => {
                let k = src[ea..eb].trim().to_string();
                o.insert(k.clone(), k);
            }
        }
    }
    Some(o)
}

pub(super) fn num(raw: &str) -> Option<f64> {
    let t = raw.trim().trim_matches(|c| c == '"' || c == '\'');
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

pub(super) fn string_lit(raw: &str) -> Option<String> {
    let t = raw.trim();
    let q = t.chars().next()?;
    if (q == '"' || q == '\'' || q == '`') && t.len() >= 2 && t.ends_with(q) {
        let inner = &t[1..t.len() - 1];
        if q == '`' && inner.contains("${") {
            return None;
        }
        return Some(inner.to_string());
    }
    None
}

pub(super) static ARROW: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:async\s+)?(?:\([^()]*\)|[A-Za-z_$][\w$]*)\s*=>").unwrap());

pub(super) fn is_fn(raw: &str) -> bool {
    let t = raw.trim();
    t.starts_with("function") || t.starts_with("async function") || ARROW.is_match(t)
}

/// Keys of a GSAP vars object that configure the tween instead of naming an animated property.
pub(super) fn is_setting(k: &str) -> bool {
    k.starts_with("on")
        || matches!(
            k,
            "duration"
                | "ease"
                | "delay"
                | "stagger"
                | "repeat"
                | "yoyo"
                | "repeatDelay"
                | "repeatRefresh"
                | "yoyoEase"
                | "overwrite"
                | "immediateRender"
                | "paused"
                | "id"
                | "data"
                | "lazy"
                | "inherit"
                | "keyframes"
                | "runBackwards"
                | "startAt"
                | "callbackScope"
                | "reversed"
                | "defaults"
                | "smoothChildTiming"
                | "autoRemoveChildren"
        )
}

pub(super) const MOTION_PROPS: &[&str] = &[
    "x",
    "y",
    "z",
    "xPercent",
    "yPercent",
    "left",
    "top",
    "right",
    "bottom",
    "scale",
    "scaleX",
    "scaleY",
    "rotation",
    "rotate",
    "rotationX",
    "rotationY",
    "rotateX",
    "rotateY",
    "skewX",
    "skewY",
    "width",
    "height",
    "translateX",
    "translateY",
];

pub(super) fn is_linear(ease: &str) -> bool {
    let e = ease.trim().trim_matches(|c| c == '"' || c == '\'').to_ascii_lowercase();
    matches!(
        e.as_str(),
        "none" | "linear" | "linear.none" | "linear.easenone" | "power0" | "power0.none" | "power0.in" | "power0.out" | "power0.inout"
    )
}

pub(super) fn fmt_s(v: f64) -> String {
    let r = (v * 100.0).round() / 100.0;
    let s = format!("{r:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" { "0".into() } else { s.into() }
}
