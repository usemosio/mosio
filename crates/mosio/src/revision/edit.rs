//! Structured edits: an element's text runs, its style and asset swaps, written in place.

use super::*;

// ---------------------------------------------------------------- structured edits

#[derive(Debug, Serialize)]
pub struct EditResult {
    pub file: String,
    pub ids: Vec<String>,
    pub scenes: Vec<String>,
}

pub(super) fn scene_files(dir: &Path) -> Result<Vec<(String, PathBuf)>> {
    let p = crate::project::Project::load(dir)?;
    Ok(p.scenes.iter().map(|s| (s.id.clone(), dir.join(&s.src))).collect())
}

/// (scene, path, html, byte offset of the element's `data-mosio-id` attribute) for a semantic ID.
pub(super) fn find_element(dir: &Path, id: &str) -> Result<(String, PathBuf, String, usize)> {
    let mut hits = Vec::new();
    for (scene, path) in scene_files(dir)? {
        let html = std::fs::read_to_string(&path)?;
        let at: Vec<usize> = crate::compile::ID_ATTR
            .captures_iter(&html)
            .filter(|c| &c[1] == id)
            .map(|c| c.get(1).unwrap().start() - "data-mosio-id=\"".len())
            .collect();
        if at.len() > 1 {
            bail!("E_DUPLICATE_ID: {id} occurs more than once in {}", path.display());
        }
        if let Some(&a) = at.first() {
            hits.push((scene, path, html, a));
        }
    }
    match hits.len() {
        1 => Ok(hits.remove(0)),
        0 => bail!("E_UNKNOWN_ID: no element with data-mosio-id=\"{id}\" (run `mosio ids` to list them)"),
        _ => bail!("E_DUPLICATE_ID: {id} is used in several scenes"),
    }
}

// ---- text runs: an element's direct text nodes and its inline children's text

pub(super) const INLINE_TAGS: &[&str] =
    &["span", "b", "i", "em", "strong", "mark", "u", "s", "small", "sub", "sup", "code", "a", "abbr", "del", "ins", "kbd", "q"];

pub(super) enum Node {
    Text { start: usize, end: usize },
    Child { open_start: usize, inner_start: usize, inner_end: usize, tag: String, attrs: String },
}

pub(super) struct Inner {
    /// byte offset of the `<` of the element's closing tag
    end: usize,
    nodes: Vec<Node>,
}

pub(super) fn structure(id: &str, why: &str) -> anyhow::Error {
    anyhow::anyhow!("E_EDIT_TEXT_STRUCTURE: element {id} {why}; edit it with `mosio edit write-file` instead")
}

/// End of the tag that starts at `lt` (offset of its `>`), quotes respected.
pub(super) fn tag_end(html: &str, lt: usize) -> Option<usize> {
    let mut q: Option<u8> = None;
    for (i, b) in html.bytes().enumerate().skip(lt) {
        match (q, b) {
            (Some(c), b) if b == c => q = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => q = Some(b),
            (None, b'>') => return Some(i),
            _ => {}
        }
    }
    None
}

pub(super) fn parse_inner(html: &str, id: &str, open_end: usize) -> Result<Inner> {
    let mut nodes = Vec::new();
    let mut pos = open_end;
    loop {
        let lt = pos + html[pos..].find('<').with_context(|| format!("E_EDIT_TEXT: element {id} has no closing tag"))?;
        if lt > pos {
            nodes.push(Node::Text { start: pos, end: lt });
        }
        let rest = &html[lt + 1..];
        if rest.starts_with('/') {
            return Ok(Inner { end: lt, nodes });
        }
        let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
        let name = name.to_ascii_lowercase();
        if !INLINE_TAGS.contains(&name.as_str()) {
            return Err(structure(
                id,
                &format!("contains a non-inline child (<{}>) or a comment", if name.is_empty() { "!" } else { &name }),
            ));
        }
        let te = tag_end(html, lt).with_context(|| format!("E_EDIT_TEXT: element {id} has an unterminated child tag"))?;
        if html.as_bytes()[te - 1] == b'/' {
            return Err(structure(id, "contains a self-closing child"));
        }
        let attrs = html[lt + 1 + name.len()..te].trim().to_string();
        let inner_start = te + 1;
        let close =
            inner_start + html[inner_start..].find('<').with_context(|| format!("E_EDIT_TEXT: element {id} has an unclosed child"))?;
        let want = format!("</{name}");
        let closing = html.as_bytes().get(close..close + want.len()).is_some_and(|b| b.eq_ignore_ascii_case(want.as_bytes()));
        if !closing {
            return Err(structure(id, &format!("has nested elements inside its <{name}> child")));
        }
        let ce = tag_end(html, close).context("unterminated closing tag")?;
        nodes.push(Node::Child { open_start: lt, inner_start, inner_end: close, tag: name, attrs });
        pos = ce + 1;
    }
}

/// Decode character references: numeric (`&#233;`, `&#xE9;`) and the common named set; unknown names stay as written.
pub(super) fn decode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.find(';').filter(|e| *e <= 10);
        let ch = end.and_then(|e| {
            let name = &rest[1..e];
            if let Some(num) = name.strip_prefix('#') {
                let n = match num.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16).ok(),
                    None => num.parse().ok(),
                };
                return n.and_then(char::from_u32);
            }
            Some(match name {
                "lt" => '<',
                "gt" => '>',
                "amp" => '&',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => '\u{a0}',
                "copy" => '\u{a9}',
                "reg" => '\u{ae}',
                "trade" => '\u{2122}',
                "hellip" => '\u{2026}',
                "ndash" => '\u{2013}',
                "mdash" => '\u{2014}',
                "lsquo" => '\u{2018}',
                "rsquo" => '\u{2019}',
                "ldquo" => '\u{201c}',
                "rdquo" => '\u{201d}',
                "laquo" => '\u{ab}',
                "raquo" => '\u{bb}',
                "bull" => '\u{2022}',
                "middot" => '\u{b7}',
                "times" => '\u{d7}',
                "euro" => '\u{20ac}',
                _ => return None,
            })
        });
        match (ch, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

pub(super) fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub(super) fn attr_of(attrs: &str, name: &str) -> Option<String> {
    Regex::new(&format!(r#"(?:^|\s){name}\s*=\s*"([^"]*)""#)).unwrap().captures(attrs).map(|c| c[1].to_string())
}

pub(super) fn runs_of(html: &str, inner: &Inner) -> Vec<Value> {
    inner
        .nodes
        .iter()
        .map(|n| match n {
            Node::Text { start, end } => json!({ "kind": "text", "text": decode(&html[*start..*end]) }),
            Node::Child { inner_start, inner_end, tag, attrs, .. } => json!({
                "kind": "child", "tag": tag, "id": attr_of(attrs, "data-mosio-id"), "class": attr_of(attrs, "class"),
                "text": decode(&html[*inner_start..*inner_end]),
            }),
        })
        .collect()
}

/// What `edit.text` can do with an element: its text runs (direct text nodes and inline children's text, in order).
pub fn text_runs(dir: &Path, id: &str) -> Result<Value> {
    let (_, _, html, at) = find_element(dir, id)?;
    let open_end = at + html[at..].find('>').context("unterminated tag")? + 1;
    match parse_inner(&html, id, open_end) {
        Ok(inner) => {
            let runs = runs_of(&html, &inner);
            let has_children = inner.nodes.iter().any(|n| matches!(n, Node::Child { .. }));
            let text: String = runs.iter().filter_map(|r| r["text"].as_str()).collect();
            Ok(json!({ "ok": true, "element_id": id, "has_children": has_children, "editable": true, "runs": runs, "text": text }))
        }
        Err(e) if e.to_string().starts_with("E_EDIT_TEXT_STRUCTURE") => Ok(
            json!({ "ok": true, "element_id": id, "has_children": true, "editable": false, "runs": [], "text": null, "reason": e.to_string() }),
        ),
        Err(e) => Err(e),
    }
}

/// Map one plain string onto the runs: children whose text is unchanged must each occur once, in order.
pub(super) fn map_plain(id: &str, old: &[Value], text: &str) -> Result<Vec<String>> {
    let fail = || {
        let listed: Vec<String> = old
            .iter()
            .map(|r| match r["kind"].as_str() {
                Some("child") => format!(
                    "<{}{}>{:?}",
                    r["tag"].as_str().unwrap_or(""),
                    r["class"].as_str().map(|c| format!(".{c}")).unwrap_or_default(),
                    r["text"].as_str().unwrap_or("")
                ),
                _ => format!("{:?}", r["text"].as_str().unwrap_or("")),
            })
            .collect();
        anyhow::anyhow!(
            "E_EDIT_TEXT: cannot map the new text onto the runs of {id} unambiguously; send one string per run (--runs): [{}]",
            listed.join(", ")
        )
    };
    let mut out = Vec::new();
    let mut at = 0;
    for (i, r) in old.iter().enumerate() {
        if r["kind"] == "child" {
            let t = r["text"].as_str().unwrap_or("");
            if t.is_empty() {
                return Err(fail());
            }
            let found: Vec<usize> = text[at..].match_indices(t).map(|(p, _)| at + p).collect();
            if found.len() != 1 {
                return Err(fail());
            }
            // the text before the child fills the preceding text run (or is lost if there is none)
            let before = &text[at..found[0]];
            let prev_is_text = i > 0 && old[i - 1]["kind"] == "text";
            if prev_is_text {
                out.push(before.to_string());
            } else if !before.is_empty() {
                return Err(fail());
            }
            out.push(t.to_string());
            at = found[0] + t.len();
        }
    }
    let tail = &text[at..];
    if old.last().is_some_and(|r| r["kind"] == "text") {
        out.push(tail.to_string());
    } else if !tail.is_empty() {
        return Err(fail());
    }
    Ok(out)
}

/// Replace the text of the element. With inline children (`<h1>Make <span class="hl">videos</span> faster</h1>`) the
/// children are kept exactly: `runs` gives one string per run (see [`text_runs`]), or a plain `text` that maps onto
/// them unambiguously.
#[cfg(test)]
pub fn edit_text(dir: &Path, id: &str, text: &str) -> Result<EditResult> {
    edit_text_with(dir, id, Some(text), None)
}

pub fn edit_text_with(dir: &Path, id: &str, text: Option<&str>, runs: Option<&[String]>) -> Result<EditResult> {
    let (scene, path, html, at) = find_element(dir, id)?;
    let open_end = at + html[at..].find('>').context("unterminated tag")? + 1;
    let inner = parse_inner(&html, id, open_end)?;
    let old = runs_of(&html, &inner);
    let has_children = inner.nodes.iter().any(|n| matches!(n, Node::Child { .. }));
    let empty_runs: Option<String> = match runs {
        // an element with no children has one run: its text (also when empty)
        Some([only]) if !has_children => Some(only.clone()),
        Some(r) if !has_children => {
            bail!("E_EDIT_TEXT_STRUCTURE: {id} has no inline children, so it takes one run; {} were given", r.len())
        }
        _ => None,
    };
    let text = empty_runs.as_deref().or(text);
    let new_inner = if !has_children {
        escape(text.context("E_EDIT_TEXT: give a text or --runs")?)
    } else {
        let new: Vec<String> = match (runs, text) {
            (Some(r), _) => r.to_vec(),
            (None, Some(t)) => map_plain(id, &old, t)?,
            (None, None) => bail!("E_EDIT_TEXT: give a text or --runs"),
        };
        if new.len() != inner.nodes.len() {
            bail!(
                "E_EDIT_TEXT_STRUCTURE: {id} has {} runs but {} were given; the run count is fixed (read it with text-runs)",
                inner.nodes.len(),
                new.len()
            );
        }
        let mut s = String::new();
        for (n, t) in inner.nodes.iter().zip(&new) {
            let (a, b, wrap) = match n {
                Node::Text { start, end } => (*start, *end, None),
                Node::Child { open_start, inner_start, inner_end, .. } => (*inner_start, *inner_end, Some((*open_start, *inner_start))),
            };
            // an unchanged run keeps its source bytes (entities and all)
            let raw = if decode(&html[a..b]) == *t { html[a..b].to_string() } else { escape(t) };
            match wrap {
                Some((o, i)) => s.push_str(&format!("{}{}", &html[o..i], raw)),
                None => s.push_str(&raw),
            }
            if let Node::Child { inner_end, .. } = n {
                let ce = tag_end(&html, *inner_end).context("unterminated closing tag")?;
                s.push_str(&html[*inner_end..=ce]);
            }
        }
        s
    };
    let new = format!("{}{}{}", &html[..open_end], new_inner, &html[inner.end..]);
    atomic_write(dir, &path, new.as_bytes())?;
    Ok(EditResult { file: rel(dir, &path), ids: vec![id.into()], scenes: vec![scene] })
}

/// Set one inline style property on the element (added to or replaced in its style attribute).
pub fn edit_style(dir: &Path, id: &str, prop: &str, value: &str) -> Result<EditResult> {
    if !prop.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') || value.contains(['"', ';', '<', '>']) {
        bail!("E_EDIT_STYLE: invalid property or value");
    }
    let (scene, path, html, at) = find_element(dir, id)?;
    let tag_start = html[..at].rfind('<').context("E_EDIT_STYLE: element has no opening '<'")?;
    let tag_end = at + html[at..].find('>').context("E_EDIT_STYLE: unterminated tag")?;
    let tag = &html[tag_start..tag_end];
    let style_re = Regex::new(r#"style="([^"]*)""#).unwrap();
    let new_tag = if let Some(c) = style_re.captures(tag) {
        let decls: Vec<String> = c[1]
            .split(';')
            .map(str::trim)
            .filter(|d| !d.is_empty() && d.split(':').next().map(str::trim) != Some(prop))
            .map(String::from)
            .chain(std::iter::once(format!("{prop}: {value}")))
            .collect();
        style_re.replace(tag, format!("style=\"{}\"", decls.join("; "))).into_owned()
    } else {
        format!("{tag} style=\"{prop}: {value}\"")
    };
    atomic_write(dir, &path, format!("{}{}{}", &html[..tag_start], new_tag, &html[tag_end..]).as_bytes())?;
    Ok(EditResult { file: rel(dir, &path), ids: vec![id.into()], scenes: vec![scene] })
}

/// Replace a declared asset's bytes (same path, same manifest).
pub fn edit_asset(dir: &Path, asset: &str, src: &Path) -> Result<EditResult> {
    let p = crate::project::Project::load(dir)?;
    if !p.assets.iter().any(|a| a == asset) {
        bail!("E_UNDECLARED_ASSET: {asset} is not in \"assets\"");
    }
    atomic_copy(dir, src, &dir.join(asset))?;
    let deps = crate::compile::all_deps(&p, dir)?;
    let scenes: Vec<String> = deps.values().filter(|d| d.reads.contains(asset) || d.opaque()).map(|d| d.scene.clone()).collect();
    Ok(EditResult { file: asset.into(), ids: vec![], scenes })
}

pub(super) fn rel(dir: &Path, p: &Path) -> String {
    p.strip_prefix(dir).unwrap_or(p).to_string_lossy().into_owned()
}
