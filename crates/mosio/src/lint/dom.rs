use super::*;

// ---------------------------------------------------------------------------------------------------------------
// HTML: elements (with parents) and the CSS rules that hide them initially.

#[derive(Debug, Clone)]
pub(super) struct El {
    pub(super) tag: String,
    pub(super) id: Option<String>,
    pub(super) classes: Vec<String>,
    pub(super) attrs: BTreeMap<String, String>,
    pub(super) parent: Option<usize>,
    pub(super) hidden_inline: bool,
}

pub(super) static TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<(/?)([A-Za-z][A-Za-z0-9-]*)((?:[^>\x22']|\x22[^\x22]*\x22|'[^']*')*?)(/?)>").unwrap());
pub(super) static ATTR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"([A-Za-z_:][\w:.-]*)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+)))?"#).unwrap());
pub(super) static RAW_BLOCK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<(script|style)\b([^>]*)>(.*?)</(?:script|style)\s*>").unwrap());
pub(super) static COMMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<!--.*?-->").unwrap());
pub(super) static HIDDEN_DECL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[;\s])(?:opacity\s*:\s*0*(?:\.0+)?\s*(?:!important\s*)?(?:;|$)|visibility\s*:\s*hidden)").unwrap()
});
pub(super) const VOID: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr"];

/// `(selector list, declarations)` of the plain style rules at the top level of a style sheet. Rules inside an
/// at-rule (`@media`, `@supports`, ...) apply only conditionally and are left out.
pub(super) fn top_level_rules(css: &str) -> Vec<(&str, &str)> {
    let b = css.as_bytes();
    let mut out = Vec::new();
    let (mut i, mut start) = (0, 0);
    while i < b.len() {
        match b[i] {
            b'{' => {
                // the block's end, nested braces included
                let mut depth = 0usize;
                let mut j = i;
                while j < b.len() {
                    match b[j] {
                        b'{' => depth += 1,
                        b'}' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                let sel = css[start..i].trim();
                if !sel.starts_with('@') && j < b.len() && !css[i + 1..j].contains('{') {
                    out.push((sel, &css[i + 1..j]));
                }
                i = j + 1;
                start = i;
            }
            b';' | b'}' => {
                i += 1;
                start = i;
            }
            _ => i += 1,
        }
    }
    out
}

pub(super) struct Dom {
    /// the document is too complex to model (see the limits above)
    pub(super) too_complex: Option<String>,
    pub(super) els: Vec<El>,
    /// elements hidden at load by a CSS rule or an inline style (opacity 0 / visibility hidden)
    pub(super) hidden: Vec<bool>,
}

impl Dom {
    pub(super) fn parse(html: &str) -> Dom {
        let commented = COMMENT.replace_all(html, |c: &regex::Captures| " ".repeat(c[0].len()));
        let mut hiding: BTreeSet<String> = BTreeSet::new();
        // script and style bodies blanked in one pass (byte-aligned with `html`)
        let mut text = String::with_capacity(commented.len());
        let mut at = 0;
        for c in RAW_BLOCK.captures_iter(&commented) {
            if c[1].eq_ignore_ascii_case("style") {
                for (sel, decls) in top_level_rules(&c[3]) {
                    if HIDDEN_DECL.is_match(decls) {
                        hiding.extend(sel.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()));
                    }
                }
            }
            let m = c.get(3).unwrap();
            text.push_str(&commented[at..m.start()]);
            text.extend(std::iter::repeat_n(' ', m.len()));
            at = m.end();
        }
        text.push_str(&commented[at..]);
        let mut els: Vec<El> = Vec::new();
        let mut stack: Vec<usize> = Vec::new();
        for c in TAG.captures_iter(&text) {
            if els.len() > MAX_ELEMENTS {
                break;
            }
            let tag = c[2].to_ascii_lowercase();
            if &c[1] == "/" {
                if let Some(k) = stack.iter().rposition(|&i| els[i].tag == tag) {
                    stack.truncate(k);
                }
                continue;
            }
            let mut attrs = BTreeMap::new();
            for a in ATTR.captures_iter(&c[3]) {
                let v = a.get(2).or(a.get(3)).or(a.get(4)).map_or("", |m| m.as_str());
                attrs.insert(a[1].to_ascii_lowercase(), v.to_string());
            }
            let el = El {
                id: attrs.get("id").cloned(),
                classes: attrs.get("class").map(|c| c.split_whitespace().map(String::from).collect()).unwrap_or_default(),
                hidden_inline: attrs.get("style").is_some_and(|s| HIDDEN_DECL.is_match(s)),
                attrs,
                parent: stack.last().copied(),
                tag: tag.clone(),
            };
            els.push(el);
            if &c[4] != "/" && !VOID.contains(&tag.as_str()) && stack.len() < MAX_DOM_DEPTH {
                stack.push(els.len() - 1);
            }
        }
        let mut dom = Dom { hidden: els.iter().map(|e| e.hidden_inline).collect(), els, too_complex: None };
        if hiding.len() > MAX_HIDING_SELECTORS {
            dom.too_complex = Some(format!("the scene's styles hide elements with more than {MAX_HIDING_SELECTORS} selectors"));
        } else if dom.els.len() <= MAX_ELEMENTS {
            for sel in &hiding {
                for i in dom.select(sel).unwrap_or_default() {
                    dom.hidden[i] = true;
                }
            }
        }
        dom
    }

    /// Elements matched by a CSS selector list. `None` when the selector uses syntax this scan does not model.
    pub(super) fn select(&self, sel: &str) -> Option<Vec<usize>> {
        let mut out = BTreeSet::new();
        for part in sel.split(',') {
            let chain = parse_complex(part.trim())?;
            for (i, _) in self.els.iter().enumerate() {
                if self.matches_chain(i, &chain) {
                    out.insert(i);
                }
            }
        }
        Some(out.into_iter().collect())
    }

    pub(super) fn matches_chain(&self, i: usize, chain: &[Compound]) -> bool {
        let Some((last, rest)) = chain.split_last() else { return false };
        if !last.matches(&self.els[i]) {
            return false;
        }
        let mut cur = self.els[i].parent;
        let mut need = rest.len();
        while need > 0 {
            let Some(p) = cur else { return false };
            if rest[need - 1].matches(&self.els[p]) {
                need -= 1;
            }
            cur = self.els[p].parent;
        }
        true
    }

    pub(super) fn hidden(&self, i: usize) -> bool {
        self.hidden[i]
    }

    pub(super) fn is_title(&self, i: usize) -> bool {
        let e = &self.els[i];
        let named = |s: &str| {
            let s = s.to_ascii_lowercase();
            s.contains("title") || s.contains("headline")
        };
        matches!(e.tag.as_str(), "h1" | "h2")
            || e.id.as_deref().is_some_and(named)
            || e.classes.iter().any(|c| named(c))
            || e.attrs.get("data-mosio-id").is_some_and(|v| named(v))
    }

    pub(super) fn is_text(&self, i: usize) -> bool {
        let e = &self.els[i];
        matches!(e.tag.as_str(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "span" | "li" | "a" | "strong" | "em" | "b" | "label")
            || self.is_title(i)
    }

    pub(super) fn role(&self, i: usize) -> String {
        let e = &self.els[i];
        let mut c = e.classes.clone();
        c.sort();
        if c.is_empty() { e.tag.clone() } else { format!("{}.{}", e.tag, c.join(".")) }
    }
}

#[derive(Debug, Default)]
pub(super) struct Compound {
    pub(super) tag: Option<String>,
    pub(super) ids: Vec<String>,
    pub(super) classes: Vec<String>,
    pub(super) attrs: Vec<(String, Option<String>)>,
}

impl Compound {
    pub(super) fn matches(&self, e: &El) -> bool {
        self.tag.as_ref().is_none_or(|t| *t == e.tag)
            && self.ids.iter().all(|i| e.id.as_deref() == Some(i))
            && self.classes.iter().all(|c| e.classes.contains(c))
            && self.attrs.iter().all(|(k, v)| match (e.attrs.get(k), v) {
                (Some(_), None) => true,
                (Some(have), Some(want)) => have == want,
                _ => false,
            })
    }
}

pub(super) static COMPOUND_PART: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^(?:(\*)|([A-Za-z][A-Za-z0-9-]*)|#([\w-]+)|\.([\w-]+)|\[\s*([\w:-]+)\s*(?:=\s*(?:"([^"]*)"|'([^']*)'|([\w-]+))\s*)?\])"#)
        .unwrap()
});

/// `a b`, `a > b` (child is treated as descendant: a superset, fine for this lint) of simple compounds.
pub(super) fn parse_complex(sel: &str) -> Option<Vec<Compound>> {
    let mut out = Vec::new();
    let norm = sel.replace('>', " ");
    // split on whitespace outside attribute brackets
    let mut parts = Vec::new();
    let mut depth = 0;
    let mut cur = String::new();
    for ch in norm.chars() {
        match ch {
            '[' => depth += 1,
            ']' => depth -= 1,
            _ => {}
        }
        if ch.is_whitespace() && depth == 0 {
            if !cur.is_empty() {
                parts.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    for p in parts {
        let mut c = Compound::default();
        let mut rest = p.as_str();
        while !rest.is_empty() {
            let m = COMPOUND_PART.captures(rest)?;
            if let Some(t) = m.get(2) {
                c.tag = Some(t.as_str().to_ascii_lowercase());
            } else if let Some(i) = m.get(3) {
                c.ids.push(i.as_str().into());
            } else if let Some(k) = m.get(4) {
                c.classes.push(k.as_str().into());
            } else if let Some(a) = m.get(5) {
                let v = m.get(6).or(m.get(7)).or(m.get(8)).map(|v| v.as_str().to_string());
                c.attrs.push((a.as_str().to_ascii_lowercase(), v));
            }
            rest = &rest[m.get(0).unwrap().end()..];
        }
        out.push(c);
    }
    (!out.is_empty()).then_some(out)
}
