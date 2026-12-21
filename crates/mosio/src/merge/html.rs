//! A lossless HTML reader and the element-level three-way merge of scene files.
//!
//! The reader splits a file into tags, text, comments and the bodies of raw-text elements (`script`, `style`,
//! `textarea`, `title`) and builds the element tree with the usual end-tag rules (an end tag closes the nearest open
//! element of that name; void elements have no children). Every piece keeps its source text, so serialising the tree
//! gives the file back byte for byte, and a merge that changes one attribute leaves every other byte alone. It never
//! fails: what a browser would repair is counted in `issues` instead, and a file with issues is merged by lines.
//!
//! The merge works on *units*: every element carrying `data-mosio-id` is a unit, and the part of the file outside all of
//! them (head, styles, scripts, unkeyed wrappers) is the root unit. A unit has its own tag and attributes (style is
//! split per property), and a body: its text, comments and unkeyed markup as tokens, with each keyed child standing in as
//! a `Slot`. Moving an element is then an edit of two bodies (remove the slot here, insert it there), reordering is an
//! edit of one body, and an edit of the element's own text or attributes never touches its place. Bodies merge with the
//! sequence merge in `seq`; attributes and style properties merge one by one.

use super::seq::{self, Chunk};
use super::{Ctx, Pick, Side};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const VOID: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];
const RAW_TEXT: &[&str] = &["script", "style", "textarea", "title"];
/// Elements whose end tag may be left out: closing them implicitly is not an error.
const OPTIONAL_END: &[&str] = &[
    "html", "head", "body", "p", "li", "dt", "dd", "tr", "td", "th", "thead", "tbody", "tfoot", "option", "optgroup", "colgroup",
    "caption", "rt", "rp",
];

pub const ID_ATTR: &str = "data-mosio-id";

#[derive(Debug, Clone, PartialEq)]
pub struct Attr {
    /// lower-case name
    pub key: String,
    /// the text between the quotes (or the unquoted value); `None` for `<input disabled>`
    pub value: Option<String>,
    /// the source text of the attribute, with the white space before it
    pub seg: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Open {
    /// `<div`, as written
    pub head: String,
    pub attrs: Vec<Attr>,
    /// whatever follows the last attribute, up to and including `>`
    pub tail: String,
}

impl Open {
    pub fn raw(&self) -> String {
        let mut s = self.head.clone();
        for a in &self.attrs {
            s.push_str(&a.seg);
        }
        s.push_str(&self.tail);
        s
    }
    pub fn tag(&self) -> String {
        self.head[1..].to_ascii_lowercase()
    }
    pub fn get(&self, key: &str) -> Option<&Attr> {
        self.attrs.iter().find(|a| a.key == key)
    }
}

#[derive(Debug, Clone)]
pub enum Node {
    Text(String),
    /// a comment, a doctype or an end tag nothing opened
    Raw(String),
    Elem(Elem),
}

#[derive(Debug, Clone)]
pub struct Elem {
    pub open: Open,
    pub close: Option<String>,
    pub children: Vec<Node>,
}

#[derive(Debug, Clone)]
pub struct Doc {
    pub nodes: Vec<Node>,
    /// stray end tags, elements left open that need an end tag, unterminated tags and comments
    pub issues: usize,
}

enum Tok {
    Text(String),
    Raw(String),
    Start(Open),
    End(String, String),
}

fn is_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

/// `<name attr=…>` at `i` (which is a `<`): the tag and the index after it. `None` when the file ends inside it.
fn start_tag(s: &str, i: usize) -> Option<(Open, usize)> {
    let b = s.as_bytes();
    let n = b.len();
    let mut j = i + 1;
    while j < n && !is_ws(b[j]) && b[j] != b'/' && b[j] != b'>' {
        j += 1;
    }
    let head = s[i..j].to_string();
    let mut attrs = Vec::new();
    loop {
        let seg_start = j;
        while j < n && (is_ws(b[j]) || (b[j] == b'/' && !(j + 1 < n && b[j + 1] == b'>'))) {
            j += 1;
        }
        if j >= n {
            return None;
        }
        if b[j] == b'>' {
            return Some((Open { head, attrs, tail: s[seg_start..=j].to_string() }, j + 1));
        }
        if b[j] == b'/' {
            return Some((Open { head, attrs, tail: s[seg_start..j + 2].to_string() }, j + 2));
        }
        let ns = j;
        while j < n && !is_ws(b[j]) && b[j] != b'=' && b[j] != b'>' && b[j] != b'/' {
            j += 1;
        }
        if j == ns {
            j += 1; // a stray `=` or the like: part of the white space as far as we care
            continue;
        }
        let name = s[ns..j].to_ascii_lowercase();
        let mut k = j;
        while k < n && is_ws(b[k]) {
            k += 1;
        }
        let mut value = None;
        if k < n && b[k] == b'=' {
            k += 1;
            while k < n && is_ws(b[k]) {
                k += 1;
            }
            if k < n && (b[k] == b'"' || b[k] == b'\'') {
                let q = b[k];
                let vs = k + 1;
                let e = s[vs..].bytes().position(|c| c == q)? + vs;
                value = Some(s[vs..e].to_string());
                j = e + 1;
            } else {
                let vs = k;
                while k < n && !is_ws(b[k]) && b[k] != b'>' {
                    k += 1;
                }
                value = Some(s[vs..k].to_string());
                j = k;
            }
        }
        attrs.push(Attr { key: name, value, seg: s[seg_start..j].to_string() });
    }
}

fn find_ci(s: &str, from: usize, needle: &str) -> Option<usize> {
    let (h, n) = (s.as_bytes(), needle.as_bytes());
    (from..=h.len().checked_sub(n.len())?).find(|&i| h[i..i + n.len()].eq_ignore_ascii_case(n))
}

fn lex(s: &str, issues: &mut usize) -> Vec<Tok> {
    let b = s.as_bytes();
    let n = b.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        if b[i] != b'<' {
            let mut j = i;
            while j < n {
                match s[j..].find('<') {
                    None => j = n,
                    Some(p) => {
                        j += p;
                        let next = b.get(j + 1).copied().unwrap_or(b' ');
                        if next.is_ascii_alphabetic() || next == b'/' || next == b'!' || next == b'?' {
                            break;
                        }
                        j += 1;
                    }
                }
            }
            out.push(Tok::Text(s[i..j].to_string()));
            i = j;
            continue;
        }
        let next = b.get(i + 1).copied().unwrap_or(b' ');
        if s[i..].starts_with("<!--") {
            match s[i + 4..].find("-->") {
                Some(p) => {
                    out.push(Tok::Raw(s[i..i + 4 + p + 3].to_string()));
                    i += 4 + p + 3;
                }
                None => {
                    *issues += 1;
                    out.push(Tok::Raw(s[i..].to_string()));
                    i = n;
                }
            }
        } else if s[i..].starts_with("<![CDATA[") {
            let e = s[i..].find("]]>").map_or(n, |p| i + p + 3);
            out.push(Tok::Raw(s[i..e].to_string()));
            i = e;
        } else if next == b'!' || next == b'?' {
            let e = s[i..].find('>').map_or(n, |p| i + p + 1);
            out.push(Tok::Raw(s[i..e].to_string()));
            i = e;
        } else if next == b'/' && b.get(i + 2).is_some_and(u8::is_ascii_alphabetic) {
            let mut j = i + 2;
            while j < n && !is_ws(b[j]) && b[j] != b'/' && b[j] != b'>' {
                j += 1;
            }
            let name = s[i + 2..j].to_ascii_lowercase();
            match s[j..].find('>') {
                Some(p) => {
                    out.push(Tok::End(s[i..j + p + 1].to_string(), name));
                    i = j + p + 1;
                }
                None => {
                    *issues += 1;
                    out.push(Tok::Text(s[i..].to_string()));
                    i = n;
                }
            }
        } else if next.is_ascii_alphabetic() {
            match start_tag(s, i) {
                None => {
                    *issues += 1;
                    out.push(Tok::Text(s[i..].to_string()));
                    i = n;
                }
                Some((open, end)) => {
                    let name = open.tag();
                    out.push(Tok::Start(open));
                    i = end;
                    if RAW_TEXT.contains(&name.as_str()) {
                        let close = format!("</{name}");
                        let mut from = i;
                        let stop = loop {
                            match find_ci(s, from, &close) {
                                Some(p) if b.get(p + close.len()).is_none_or(|c| is_ws(*c) || *c == b'/' || *c == b'>') => break Some(p),
                                Some(p) => from = p + 1,
                                None => break None,
                            }
                        };
                        let e = stop.unwrap_or(n);
                        if stop.is_none() {
                            *issues += 1;
                        }
                        if e > i {
                            out.push(Tok::Text(s[i..e].to_string()));
                        }
                        i = e;
                    }
                }
            }
        } else {
            out.push(Tok::Text("<".into()));
            i += 1;
        }
    }
    out
}

struct Frame {
    open: Open,
    children: Vec<Node>,
}

pub fn parse(src: &str) -> Doc {
    let mut issues = 0;
    let toks = lex(src, &mut issues);
    let mut stack: Vec<Frame> = Vec::new();
    let mut root: Vec<Node> = Vec::new();
    let mut foreign = 0usize;
    fn put(stack: &mut [Frame], root: &mut Vec<Node>, n: Node) {
        match stack.last_mut() {
            Some(f) => f.children.push(n),
            None => root.push(n),
        }
    }
    fn close_top(stack: &mut Vec<Frame>, root: &mut Vec<Node>, close: Option<String>, foreign: &mut usize) {
        let f = stack.pop().expect("a frame");
        let name = f.open.tag();
        if name == "svg" || name == "math" {
            *foreign = foreign.saturating_sub(1);
        }
        put(stack, root, Node::Elem(Elem { open: f.open, close, children: f.children }));
    }
    for t in toks {
        match t {
            Tok::Text(x) => put(&mut stack, &mut root, Node::Text(x)),
            Tok::Raw(x) => put(&mut stack, &mut root, Node::Raw(x)),
            Tok::Start(open) => {
                let name = open.tag();
                let self_closing = open.tail.trim_end_matches('>').trim_end().ends_with('/');
                let foreign_here = foreign > 0 || name == "svg" || name == "math";
                if VOID.contains(&name.as_str()) || (self_closing && foreign_here) {
                    put(&mut stack, &mut root, Node::Elem(Elem { open, close: None, children: Vec::new() }));
                } else {
                    if name == "svg" || name == "math" {
                        foreign += 1;
                    }
                    stack.push(Frame { open, children: Vec::new() });
                }
            }
            Tok::End(raw, name) => match stack.iter().rposition(|f| f.open.tag() == name) {
                None => {
                    issues += 1;
                    put(&mut stack, &mut root, Node::Raw(raw));
                }
                Some(p) => {
                    while stack.len() - 1 > p {
                        if !OPTIONAL_END.contains(&stack.last().expect("a frame").open.tag().as_str()) {
                            issues += 1;
                        }
                        close_top(&mut stack, &mut root, None, &mut foreign);
                    }
                    close_top(&mut stack, &mut root, Some(raw), &mut foreign);
                }
            },
        }
    }
    while let Some(f) = stack.last() {
        if !OPTIONAL_END.contains(&f.open.tag().as_str()) {
            issues += 1;
        }
        close_top(&mut stack, &mut root, None, &mut foreign);
    }
    Doc { nodes: root, issues }
}

#[cfg(test)]
pub fn serialize(nodes: &[Node], out: &mut String) {
    for n in nodes {
        match n {
            Node::Text(s) | Node::Raw(s) => out.push_str(s),
            Node::Elem(e) => {
                out.push_str(&e.open.raw());
                serialize(&e.children, out);
                if let Some(c) = &e.close {
                    out.push_str(c);
                }
            }
        }
    }
}

/// `issues` of a parse, for "is this result still HTML we can read".
pub fn issues(src: &str) -> usize {
    parse(src).issues
}

// ---------------------------------------------------------------- units

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Tok2 {
    Slot(String),
    Raw(String),
}

#[derive(Debug, Clone)]
pub struct Unit {
    pub parent: String,
    pub open: Option<Open>,
    pub close: Option<String>,
    pub body: Vec<Tok2>,
}

pub type Units = BTreeMap<String, Unit>;

fn key_of(open: &Open) -> Option<String> {
    open.get(ID_ATTR).and_then(|a| a.value.clone()).filter(|v| !v.is_empty())
}

fn walk(nodes: &[Node], cur: &str, body: &mut Vec<Tok2>, map: &mut Units, dup: &mut Option<String>) {
    for n in nodes {
        match n {
            Node::Text(t) => body.extend(seq::lines(t).into_iter().map(|l| Tok2::Raw(l.to_string()))),
            Node::Raw(r) => body.push(Tok2::Raw(r.clone())),
            Node::Elem(e) => match key_of(&e.open) {
                Some(id) => {
                    body.push(Tok2::Slot(id.clone()));
                    if map.contains_key(&id) {
                        dup.get_or_insert(id.clone());
                    }
                    let mut nb = Vec::new();
                    walk(&e.children, &id, &mut nb, map, dup);
                    map.insert(id, Unit { parent: cur.to_string(), open: Some(e.open.clone()), close: e.close.clone(), body: nb });
                }
                None => {
                    body.push(Tok2::Raw(e.open.raw()));
                    walk(&e.children, cur, body, map, dup);
                    if let Some(c) = &e.close {
                        body.push(Tok2::Raw(c.clone()));
                    }
                }
            },
        }
    }
}

/// The units of a document; `Err(id)` when an id is used twice (the file cannot be keyed).
pub fn units(doc: &Doc) -> Result<Units, String> {
    let mut map = Units::new();
    let mut body = Vec::new();
    let mut dup = None;
    walk(&doc.nodes, "", &mut body, &mut map, &mut dup);
    if let Some(d) = dup {
        return Err(d);
    }
    map.insert(String::new(), Unit { parent: String::new(), open: None, close: None, body });
    Ok(map)
}

fn render(units: &Units, id: &str, out: &mut String, seen: &mut BTreeSet<String>, depth: usize) -> Result<(), String> {
    if depth > 400 {
        return Err("nested too deep".into());
    }
    let Some(u) = units.get(id) else { return Err(format!("{id} has no element")) };
    if let Some(o) = &u.open {
        out.push_str(&o.raw());
    }
    for t in &u.body {
        match t {
            Tok2::Raw(r) => out.push_str(r),
            Tok2::Slot(c) => {
                if !seen.insert(c.clone()) {
                    return Err(format!("{c} is placed twice"));
                }
                render(units, c, out, seen, depth + 1)?;
            }
        }
    }
    if let Some(c) = &u.close {
        out.push_str(c);
    }
    Ok(())
}

fn tok_str(t: &Tok2) -> String {
    match t {
        Tok2::Raw(r) => r.clone(),
        Tok2::Slot(id) => format!("[[{id}]]"),
    }
}

/// The text an element holds itself: its text runs and unkeyed markup's text, tags dropped, white space collapsed.
pub fn text_of(body: &[Tok2]) -> String {
    let mut s = String::new();
    for t in body {
        if let Tok2::Raw(r) = t
            && !r.starts_with('<')
        {
            s.push_str(r);
            s.push(' ');
        }
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn attr_map(open: &Open) -> BTreeMap<String, String> {
    open.attrs.iter().filter(|a| a.key != ID_ATTR).map(|a| (a.key.clone(), a.value.clone().unwrap_or_default())).collect()
}

pub fn unit_json(u: Option<&Unit>) -> Value {
    match u {
        None => Value::Null,
        Some(u) => {
            let o = u.open.as_ref();
            json!({ "tag": o.map(Open::tag), "attrs": o.map(attr_map), "text": text_of(&u.body), "parent": parent_json(&u.parent) })
        }
    }
}

fn parent_json(p: &str) -> Value {
    if p.is_empty() { Value::Null } else { json!(p) }
}

/// Everything the diff wants to know about an element: its text and attributes as one line, and its place.
pub struct Facts {
    pub text: String,
    pub attrs: BTreeMap<String, String>,
    pub style: BTreeMap<String, String>,
    pub parent: String,
    pub tag: String,
    pub id: String,
    /// the keyed elements of the parent, in order, this one included
    pub siblings: Vec<String>,
}

pub fn facts(html: &str) -> BTreeMap<String, Facts> {
    let doc = parse(html);
    let Ok(us) = units(&doc) else { return BTreeMap::new() };
    let mut out = BTreeMap::new();
    for (id, u) in &us {
        let Some(open) = &u.open else { continue };
        let mut attrs = attr_map(open);
        let style = attrs.remove("style").and_then(|s| parse_style(&s)).map(|v| v.into_iter().collect()).unwrap_or_default();
        let siblings = us[&u.parent].body.iter().filter_map(|t| if let Tok2::Slot(s) = t { Some(s.clone()) } else { None }).collect();
        out.insert(
            id.clone(),
            Facts { text: text_of(&u.body), attrs, style, parent: u.parent.clone(), tag: open.tag(), id: id.clone(), siblings },
        );
    }
    out
}

// ---------------------------------------------------------------- style

/// `a: b; c: d` as (property, value) pairs; `None` when it is not plain declarations (then it is merged as one attribute).
pub fn parse_style(s: &str) -> Option<Vec<(String, String)>> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut cur = String::new();
    let mut parts = Vec::new();
    for c in s.chars() {
        match quote {
            Some(q) => {
                cur.push(c);
                if c == q {
                    quote = None;
                }
            }
            None => match c {
                '"' | '\'' => {
                    quote = Some(c);
                    cur.push(c);
                }
                '(' => {
                    depth += 1;
                    cur.push(c);
                }
                ')' => {
                    depth -= 1;
                    cur.push(c);
                }
                ';' if depth == 0 => parts.push(std::mem::take(&mut cur)),
                _ => cur.push(c),
            },
        }
    }
    if quote.is_some() || depth != 0 {
        return None;
    }
    parts.push(cur);
    for p in parts {
        if p.trim().is_empty() {
            continue;
        }
        let (k, v) = p.split_once(':')?;
        let k = k.trim().to_ascii_lowercase();
        if k.is_empty() || k.contains(char::is_whitespace) || out.iter().any(|(x, _)| *x == k) {
            return None;
        }
        out.push((k, v.trim().to_string()));
    }
    Some(out)
}

fn style_text(decls: &[(String, String)], sample: &str) -> String {
    let colon = if sample.contains(": ") { ": " } else { ":" };
    let sep = if sample.contains("; ") { "; " } else { ";" };
    let mut s = decls.iter().map(|(k, v)| format!("{k}{colon}{v}")).collect::<Vec<_>>().join(sep);
    if !decls.is_empty() && sample.trim_end().ends_with(';') {
        s.push(';');
    }
    s
}

// ---------------------------------------------------------------- merging one element's own tag

fn quote_value(v: &str, like: &str) -> String {
    let q = if like.contains('\'') && !like.contains('"') { '\'' } else { '"' };
    if v.contains(q) {
        let other = if q == '"' { '\'' } else { '"' };
        if !v.contains(other) {
            return format!("{other}{v}{other}");
        }
        return format!("{q}{}{q}", v.replace('"', "&quot;"));
    }
    format!("{q}{v}{q}")
}

fn make_seg(raw_name: &str, value: &str, like: &str) -> String {
    format!(" {raw_name}={}", quote_value(value, like))
}

fn raw_name(seg: &str) -> String {
    let t = seg.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
    t.split(|c: char| c.is_ascii_whitespace() || c == '=' || c == '/' || c == '>').next().unwrap_or("").to_string()
}

fn state(a: Option<&Attr>) -> Option<String> {
    a.map(|a| a.value.clone().unwrap_or_default())
}

fn same_attrs(a: &[Attr], b: &[Attr]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.key == y.key && x.value == y.value && x.seg == y.seg)
}

/// Merge the tag, attributes and style of one element present on all three sides.
fn merge_open(ctx: &mut Ctx, file: &str, id: &str, b: &Open, o: &Open, t: &Open) -> Open {
    // tag
    let (tb, to_, tt) = (b.tag(), o.tag(), t.tag());
    let tag = match ctx.scalar(file, id, "tag", Some(&tb), Some(&to_), Some(&tt)) {
        Pick::Ours => Some(o.head.clone()),
        Pick::Theirs => Some(t.head.clone()),
        Pick::Val(Some(v)) => Some(format!("<{v}")),
        Pick::Val(None) => None,
    }
    .unwrap_or_else(|| o.head.clone());
    // style, per property, when every side's style is plain declarations
    let sty = |x: &Open| x.get("style").map(|a| a.value.clone().unwrap_or_default());
    let parsed: Vec<Option<Vec<(String, String)>>> =
        [b, o, t].iter().map(|x| sty(x).map_or(Some(Vec::new()), |s| parse_style(&s))).collect();
    let per_prop = parsed.iter().all(Option::is_some);
    let mut names: Vec<String> = Vec::new();
    for x in [o, t, b] {
        for a in &x.attrs {
            if a.key != ID_ATTR && !names.contains(&a.key) && !(per_prop && a.key == "style") {
                names.push(a.key.clone());
            }
        }
    }
    let mut attrs: Vec<Attr> = Vec::new();
    // the id attribute stays as ours has it
    if let Some(a) = o.get(ID_ATTR) {
        attrs.push(a.clone());
    }
    for name in &names {
        let (ab, ao, at) = (b.get(name), o.get(name), t.get(name));
        let field = format!("attr:{name}");
        let (sb, so, st) = (state(ab), state(ao), state(at));
        let pick = ctx.scalar(file, id, &field, sb.as_ref(), so.as_ref(), st.as_ref());
        let like = ao.or(at).or(ab).map(|a| a.seg.clone()).unwrap_or_default();
        let rn = raw_name(&like);
        let chosen = match pick {
            Pick::Ours => ao.cloned(),
            Pick::Theirs => at.cloned(),
            Pick::Val(None) => None,
            Pick::Val(Some(v)) => Some(Attr { key: name.clone(), value: Some(v.clone()), seg: make_seg(&rn, &v, &like) }),
        };
        attrs.extend(chosen);
    }
    if per_prop {
        let [pb, po, pt] = [0, 1, 2].map(|i| parsed[i].clone().unwrap_or_default());
        let mut props: Vec<String> = Vec::new();
        for l in [&po, &pt, &pb] {
            for (k, _) in l {
                if !props.contains(k) {
                    props.push(k.clone());
                }
            }
        }
        let get = |l: &[(String, String)], k: &str| l.iter().find(|(x, _)| x == k).map(|(_, v)| v.clone());
        let mut merged: Vec<(String, String)> = Vec::new();
        for k in &props {
            let (vb, vo, vt) = (get(&pb, k), get(&po, k), get(&pt, k));
            let pick = ctx.scalar(file, id, &format!("style:{k}"), vb.as_ref(), vo.as_ref(), vt.as_ref());
            let v = match pick {
                Pick::Ours => get(&po, k),
                Pick::Theirs => get(&pt, k),
                Pick::Val(v) => v,
            };
            if let Some(v) = v {
                merged.push((k.clone(), v));
            }
        }
        let as_set = |l: &[(String, String)]| l.iter().cloned().collect::<BTreeSet<_>>();
        let style_attr = if as_set(&merged) == as_set(&po) {
            o.get("style").cloned()
        } else if as_set(&merged) == as_set(&pt) {
            t.get("style").cloned()
        } else if merged.is_empty() {
            None
        } else {
            let like_seg = o.get("style").or(t.get("style")).or(b.get("style")).map(|a| a.seg.clone()).unwrap_or_default();
            let sample = sty(o).or_else(|| sty(t)).or_else(|| sty(b)).unwrap_or_default();
            // keep the order ours has, then what theirs added
            let mut ordered: Vec<(String, String)> = po.iter().filter_map(|(k, _)| merged.iter().find(|(m, _)| m == k).cloned()).collect();
            ordered.extend(merged.iter().filter(|(k, _)| !po.iter().any(|(p, _)| p == k)).cloned());
            let text = style_text(&ordered, &sample);
            let rn = if like_seg.is_empty() { "style".to_string() } else { raw_name(&like_seg) };
            Some(Attr { key: "style".into(), value: Some(text.clone()), seg: make_seg(&rn, &text, &like_seg) })
        };
        attrs.extend(style_attr);
    }
    // keep the order of ours where nothing was added or removed
    let ours_order: Vec<&str> = o.attrs.iter().map(|a| a.key.as_str()).collect();
    attrs.sort_by_key(|a| ours_order.iter().position(|k| *k == a.key).unwrap_or(usize::MAX));
    let cand = Open { head: tag, attrs, tail: o.tail.clone() };
    if cand.head == o.head && same_attrs(&cand.attrs, &o.attrs) {
        return o.clone();
    }
    if cand.head == t.head && same_attrs(&cand.attrs, &t.attrs) {
        return t.clone();
    }
    cand
}

fn merged_close(o: &Unit, t: &Unit, tag: &str) -> Option<String> {
    let ot = o.open.as_ref().map(Open::tag);
    if ot.as_deref() == Some(tag) {
        return o.close.clone();
    }
    if t.open.as_ref().map(Open::tag).as_deref() == Some(tag) {
        return t.close.clone();
    }
    o.close.as_ref().map(|_| format!("</{tag}>"))
}

fn sig_equal(a: &Unit, b: &Unit) -> bool {
    a.parent == b.parent
        && a.body == b.body
        && a.open.as_ref().map(|o| (o.tag(), attr_map(o))) == b.open.as_ref().map(|o| (o.tag(), attr_map(o)))
}

fn content_equal(a: &Unit, b: &Unit) -> bool {
    a.body == b.body && a.open.as_ref().map(|o| (o.tag(), attr_map(o))) == b.open.as_ref().map(|o| (o.tag(), attr_map(o)))
}

pub fn escape_text(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

// ---------------------------------------------------------------- the merge

pub enum Merged {
    Text {
        text: String,
        fallback: bool,
    },
    /// conflicts were recorded on the context
    Conflicts,
    /// the file cannot be keyed (no ids, an id used twice, markup a browser would repair): merge it by lines
    Lines,
}

pub fn merge(ctx: &mut Ctx, file: &str, b: &str, o: &str, t: &str) -> Merged {
    let (db, do_, dt) = (parse(b), parse(o), parse(t));
    if db.issues + do_.issues + dt.issues > 0 {
        return Merged::Lines;
    }
    let (Ok(ub), Ok(uo), Ok(ut)) = (units(&db), units(&do_), units(&dt)) else { return Merged::Lines };
    if ub.len() + uo.len() + ut.len() == 3 {
        return Merged::Lines; // no keyed element anywhere
    }
    let before = ctx.conflicts.len();
    let ids: BTreeSet<&String> = ub.keys().chain(uo.keys()).chain(ut.keys()).filter(|k| !k.is_empty()).collect();
    let mut merged: Units = Units::new();
    let mut gone: BTreeSet<String> = BTreeSet::new();
    let mut keep: BTreeSet<String> = BTreeSet::new();
    let mut prefer: BTreeMap<String, Side> = BTreeMap::new();
    let mut full: BTreeSet<String> = BTreeSet::new(); // present on all three sides: bodies are merged
    for id in ids {
        let (b1, o1, t1) = (ub.get(id), uo.get(id), ut.get(id));
        match (b1, o1, t1) {
            (Some(bu), Some(ou), Some(tu)) => {
                let (bo, oo, to) = (bu.open.as_ref().expect("keyed"), ou.open.as_ref().expect("keyed"), tu.open.as_ref().expect("keyed"));
                let open = merge_open(ctx, file, id, bo, oo, to);
                let close = merged_close(ou, tu, &open.tag());
                if ou.parent != bu.parent && tu.parent != bu.parent && ou.parent != tu.parent {
                    match ctx.decide(file, id, "parent") {
                        Some(c) => {
                            if let Some(s) = c.side() {
                                prefer.insert(id.clone(), s);
                            }
                        }
                        None => ctx.conflict(
                            "edit_edit",
                            file,
                            id,
                            "parent",
                            parent_json(&bu.parent),
                            parent_json(&ou.parent),
                            parent_json(&tu.parent),
                            false,
                        ),
                    }
                }
                let parent = if ou.parent == bu.parent { tu.parent.clone() } else { ou.parent.clone() };
                merged.insert(id.clone(), Unit { parent, open: Some(open), close, body: Vec::new() });
                full.insert(id.clone());
            }
            (None, Some(u), None) | (None, None, Some(u)) => {
                merged.insert(id.clone(), u.clone());
            }
            (None, Some(ou), Some(tu)) => {
                if sig_equal(ou, tu) {
                    merged.insert(id.clone(), ou.clone());
                } else {
                    match ctx.decide(file, id, "element") {
                        Some(c) => {
                            let s = c.side().unwrap_or(Side::Ours);
                            merged.insert(id.clone(), if s == Side::Ours { ou.clone() } else { tu.clone() });
                            prefer.insert(id.clone(), s);
                        }
                        None => ctx.conflict("add_add", file, id, "element", Value::Null, unit_json(Some(ou)), unit_json(Some(tu)), false),
                    }
                }
            }
            (Some(bu), Some(ou), None) | (Some(bu), None, Some(ou)) => {
                let ours_is_present = o1.is_some();
                if sig_equal(bu, ou) {
                    gone.insert(id.clone());
                    continue;
                }
                let kind = if content_equal(bu, ou) { "move_edit" } else { "delete_edit" };
                let (ours_v, theirs_v) = if ours_is_present { (Some(ou), None) } else { (None, Some(ou)) };
                match ctx.decide(file, id, "exists") {
                    Some(c) => {
                        let s = c.side().unwrap_or(Side::Ours);
                        let kept = (s == Side::Ours) == ours_is_present;
                        if kept {
                            merged.insert(id.clone(), ou.clone());
                            keep.insert(id.clone());
                            prefer.insert(id.clone(), s);
                        } else {
                            gone.insert(id.clone());
                        }
                    }
                    None => ctx.conflict(kind, file, id, "exists", unit_json(Some(bu)), unit_json(ours_v), unit_json(theirs_v), false),
                }
            }
            (Some(_), None, None) => {
                gone.insert(id.clone());
            }
            (None, None, None) => {}
        }
    }
    // bodies of the units present everywhere, and of the root
    struct Pending {
        id: String,
        field: &'static str,
        base: Vec<Tok2>,
        ours: Vec<Tok2>,
        theirs: Vec<Tok2>,
        at: usize,
    }
    let mut bodies: BTreeMap<String, Vec<Chunk<Tok2>>> = BTreeMap::new();
    let mut pending: Vec<Pending> = Vec::new();
    let mut body_ids: Vec<String> = full.iter().cloned().collect();
    body_ids.push(String::new());
    for id in &body_ids {
        let (bu, ou, tu) = (&ub[id], &uo[id], &ut[id]);
        let chunks = seq::merge3(&bu.body, &ou.body, &tu.body);
        for (at, c) in chunks.iter().enumerate() {
            if let Chunk::Conflict { base, ours, theirs } = c {
                let texty = base.iter().chain(ours).chain(theirs).any(|x| matches!(x, Tok2::Raw(_)));
                pending.push(Pending {
                    id: id.clone(),
                    field: if texty { "text" } else { "order" },
                    base: base.clone(),
                    ours: ours.clone(),
                    theirs: theirs.clone(),
                    at,
                });
            }
        }
        if !id.is_empty() {
            log_body(ctx, file, id, bu, ou, tu);
        }
        bodies.insert(id.clone(), chunks);
    }
    // one decision (or one conflict) per (unit, field), however many hunks it covers
    let mut groups: BTreeMap<(String, &'static str), Vec<usize>> = BTreeMap::new();
    for (i, p) in pending.iter().enumerate() {
        groups.entry((p.id.clone(), p.field)).or_default().push(i);
    }
    let mut chosen: BTreeMap<(String, usize), Vec<Tok2>> = BTreeMap::new();
    for ((id, field), idx) in &groups {
        match ctx.decide(file, id, field) {
            Some(c) => {
                for &i in idx {
                    let p = &pending[i];
                    let toks = match &c {
                        super::Choice::Ours => p.ours.clone(),
                        super::Choice::Theirs => p.theirs.clone(),
                        super::Choice::Value(Value::String(s)) if *field == "text" && idx.len() == 1 => vec![Tok2::Raw(escape_text(s))],
                        super::Choice::Value(_) => {
                            ctx.bad_resolution(
                                file,
                                id,
                                field,
                                "a text conflict with one hunk takes a JSON string; otherwise use ours or theirs",
                            );
                            p.ours.clone()
                        }
                    };
                    chosen.insert((p.id.clone(), p.at), toks);
                }
            }
            None => {
                let join = |f: fn(&Pending) -> &Vec<Tok2>| -> Value {
                    if *field == "text" {
                        json!(idx.iter().map(|&i| f(&pending[i]).iter().map(tok_str).collect::<String>()).collect::<Vec<_>>().join("\n…\n"))
                    } else {
                        json!(idx.iter().flat_map(|&i| f(&pending[i]).iter().map(tok_str)).collect::<Vec<_>>())
                    }
                };
                ctx.conflict("edit_edit", file, id, field, join(|p| &p.base), join(|p| &p.ours), join(|p| &p.theirs), id.is_empty());
            }
        }
    }
    if ctx.conflicts.len() > before {
        return Merged::Conflicts;
    }
    for (id, chunks) in bodies {
        let mut body = Vec::new();
        for (at, c) in chunks.into_iter().enumerate() {
            match c {
                Chunk::Clean(v) => body.extend(v),
                Chunk::Conflict { .. } => body.extend(chosen.remove(&(id.clone(), at)).unwrap_or_default()),
            }
        }
        if id.is_empty() {
            merged.insert(String::new(), Unit { parent: String::new(), open: None, close: None, body });
        } else if let Some(u) = merged.get_mut(&id) {
            u.body = body;
        }
    }
    // drop what was deleted; place every kept element exactly once
    for u in merged.values_mut() {
        u.body.retain(|t| !matches!(t, Tok2::Slot(s) if gone.contains(s)));
    }
    for id in &gone {
        merged.remove(id);
    }
    let mut at: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (pid, u) in &merged {
        for t in &u.body {
            if let Tok2::Slot(s) = t {
                at.entry(s.clone()).or_default().push(pid.clone());
            }
        }
    }
    let side_units = |s: Side| if s == Side::Ours { &uo } else { &ut };
    let ids: Vec<String> = merged.keys().filter(|k| !k.is_empty()).cloned().collect();
    for id in ids {
        let places = at.get(&id).cloned().unwrap_or_default();
        match places.len() {
            1 => {
                if let Some(u) = merged.get_mut(&id) {
                    u.parent = places[0].clone();
                }
            }
            0 if keep.contains(&id) => {
                let s = prefer.get(&id).copied().unwrap_or(Side::Ours);
                let su = side_units(s);
                let want = su[&id].parent.clone();
                let anchor_body = &su[&want].body;
                let idx = anchor_body.iter().position(|t| matches!(t, Tok2::Slot(x) if *x == id)).unwrap_or(0);
                if let Some(pu) = merged.get_mut(&want) {
                    let pos = (0..idx).rev().find_map(|k| pu.body.iter().position(|t| *t == anchor_body[k]).map(|p| p + 1)).unwrap_or(0);
                    pu.body.insert(pos, Tok2::Slot(id.clone()));
                }
                if let Some(u) = merged.get_mut(&id) {
                    u.parent = want;
                }
            }
            n if n > 1 => {
                let want = prefer.get(&id).map(|s| side_units(*s)[&id].parent.clone());
                match want.filter(|w| places.contains(w)) {
                    Some(w) => {
                        for p in places.iter().filter(|p| **p != w) {
                            if let Some(pu) = merged.get_mut(p) {
                                pu.body.retain(|t| !matches!(t, Tok2::Slot(s) if *s == id));
                            }
                        }
                        if let Some(u) = merged.get_mut(&id) {
                            u.parent = w;
                        }
                    }
                    None => ctx.conflict("parse", file, &id, "structure", Value::Null, json!(places), Value::Null, false),
                }
            }
            _ => {}
        }
    }
    if ctx.conflicts.len() > before {
        return Merged::Conflicts;
    }
    let mut out = String::new();
    let mut seen = BTreeSet::new();
    if let Err(why) = render(&merged, "", &mut out, &mut seen, 0) {
        ctx.conflict("parse", file, "", "structure", Value::Null, json!(why), Value::Null, false);
        return Merged::Conflicts;
    }
    // an element that is neither placed nor deleted would be lost: that is a cycle or a drop, never silent
    for id in merged.keys().filter(|k| !k.is_empty() && !seen.contains(*k)) {
        ctx.conflict("parse", file, id, "structure", Value::Null, json!("the element would be left out of the file"), Value::Null, false);
    }
    if ctx.conflicts.len() > before {
        return Merged::Conflicts;
    }
    let fallback = merged[""].body != uo[""].body && merged[""].body != ut[""].body;
    Merged::Text { text: out, fallback }
}

/// What this merge took from each side in one unit's body, for `clean[]`.
fn log_body(ctx: &mut Ctx, file: &str, id: &str, b: &Unit, o: &Unit, t: &Unit) {
    let slots = |u: &Unit| u.body.iter().filter_map(|x| if let Tok2::Slot(s) = x { Some(s.clone()) } else { None }).collect::<Vec<_>>();
    let raws = |u: &Unit| u.body.iter().filter(|x| matches!(x, Tok2::Raw(_))).cloned().collect::<Vec<_>>();
    let (co, ct) = (raws(o) != raws(b), raws(t) != raws(b));
    if co || ct {
        ctx.clean(file, id, "text", from(co, ct && raws(t) != raws(o)));
    }
    let (so, st) = (slots(o) != slots(b), slots(t) != slots(b));
    let same_set = |x: &[String], y: &[String]| x.iter().collect::<BTreeSet<_>>() == y.iter().collect::<BTreeSet<_>>();
    if (so && same_set(&slots(o), &slots(b))) || (st && same_set(&slots(t), &slots(b))) {
        ctx.clean(file, id, "order", from(so && same_set(&slots(o), &slots(b)), st && same_set(&slots(t), &slots(b))));
    }
}

pub fn from(ours: bool, theirs: bool) -> &'static str {
    match (ours, theirs) {
        (true, true) => "both",
        (true, false) => "ours",
        _ => "theirs",
    }
}

/// Log the moves and additions of units for `clean[]` (called by the merge driver once a file merged).
pub fn log_units(ctx: &mut Ctx, file: &str, b: &str, o: &str, t: &str) {
    let (ub, uo, ut) = (units(&parse(b)), units(&parse(o)), units(&parse(t)));
    let (Ok(ub), Ok(uo), Ok(ut)) = (ub, uo, ut) else { return };
    for (id, u) in &uo {
        if id.is_empty() {
            continue;
        }
        match (ub.get(id), ut.get(id)) {
            (Some(bu), Some(tu)) => {
                let (mo, mt) = (u.parent != bu.parent, tu.parent != bu.parent);
                if mo || mt {
                    ctx.clean(file, id, "parent", from(mo, mt && tu.parent != u.parent));
                }
            }
            (None, None) => ctx.clean(file, id, "exists", "ours"),
            _ => {}
        }
    }
    for id in ut.keys().filter(|k| !k.is_empty() && !uo.contains_key(*k) && !ub.contains_key(*k)) {
        ctx.clean(file, id, "exists", "theirs");
    }
    for id in ub.keys().filter(|k| !k.is_empty()) {
        match (uo.contains_key(id), ut.contains_key(id)) {
            (true, false) => ctx.clean(file, id, "exists", "theirs"),
            (false, true) => ctx.clean(file, id, "exists", "ours"),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::merge::Ctx;

    const BASE: &str = "<!doctype html>\n<html>\n<head>\n<style>\n.a { color: red; }\n.b { color: blue; }\n</style>\n</head>\n<body>\n<div data-mosio-id=\"card\" class=\"c\" style=\"left:1px; top:2px\">\n<h1 data-mosio-id=\"title\">Hello</h1>\n<p data-mosio-id=\"sub\">World</p>\n<img data-mosio-id=\"pic\" src=\"a.png\">\n</div>\n<div data-mosio-id=\"other\"></div>\n</body>\n</html>\n";

    fn run(b: &str, o: &str, t: &str) -> (Option<String>, Ctx) {
        let mut ctx = Ctx::new(Vec::new());
        match merge(&mut ctx, "scenes/s1.html", b, o, t) {
            Merged::Text { text, .. } => (Some(text), ctx),
            _ => (None, ctx),
        }
    }

    #[test]
    fn the_reader_gives_every_file_back_byte_for_byte() {
        for src in [
            BASE,
            "<svg viewBox=\"0 0 1 1\"><circle cx=1 /><path d='M0'/></svg><p>a<br>b</p><!-- c --><script>if (a<b && c>d) { x = '</p>'; }</script>",
            "<ul><li>a<li>b</ul>\n<input disabled value=x>\n</div>stray",
            "text only < not a tag",
        ] {
            let d = parse(src);
            let mut s = String::new();
            serialize(&d.nodes, &mut s);
            assert_eq!(s, src);
        }
        assert_eq!(parse(BASE).issues, 0);
        assert!(parse("<div><b>x</div>").issues > 0);
        assert!(parse("<p>x</div>").issues > 0);
    }

    #[test]
    fn disjoint_element_edits_merge_and_keep_every_other_byte() {
        let o = BASE.replace(">Hello<", ">Hello there<");
        let t = BASE.replace(">World<", ">Everyone<").replace("src=\"a.png\"", "src=\"b.png\"");
        let (m, ctx) = run(BASE, &o, &t);
        assert!(ctx.conflicts.is_empty(), "{:?}", ctx.conflicts);
        assert_eq!(m.unwrap(), BASE.replace(">Hello<", ">Hello there<").replace(">World<", ">Everyone<").replace("a.png", "b.png"));
    }

    #[test]
    fn style_properties_merge_one_by_one() {
        let o = BASE.replace("left:1px", "left:9px");
        let t = BASE.replace("top:2px", "top:8px; opacity: 0.5");
        let (m, ctx) = run(BASE, &o, &t);
        assert!(ctx.conflicts.is_empty(), "{:?}", ctx.conflicts);
        let m = m.unwrap();
        let f = &facts(&m)["card"];
        assert_eq!(f.style["left"], "9px");
        assert_eq!(f.style["top"], "8px");
        assert_eq!(f.style["opacity"], "0.5");
        let (_, ctx) = run(BASE, &BASE.replace("left:1px", "left:9px"), &BASE.replace("left:1px", "left:7px"));
        let c = &ctx.conflicts[0];
        assert_eq!((c.kind, c.id.as_str(), c.field.as_str()), ("edit_edit", "card", "style:left"));
        assert_eq!((c.ours.clone(), c.theirs.clone(), c.base.clone()), (json!("9px"), json!("7px"), json!("1px")));
    }

    #[test]
    fn the_same_text_edited_two_ways_conflicts_with_file_id_and_field() {
        let (m, ctx) = run(BASE, &BASE.replace(">Hello<", ">Hi<"), &BASE.replace(">Hello<", ">Hey<"));
        assert!(m.is_none());
        assert_eq!(ctx.conflicts.len(), 1);
        let c = &ctx.conflicts[0];
        assert_eq!((c.kind, c.file.as_str(), c.id.as_str(), c.field.as_str()), ("edit_edit", "scenes/s1.html", "title", "text"));
        assert_eq!((c.ours.clone(), c.theirs.clone()), (json!("Hi"), json!("Hey")));
    }

    #[test]
    fn a_move_and_an_edit_of_the_same_element_combine() {
        // ours moves `sub` out of the card, theirs edits its text and a style property
        let o = BASE
            .replace("<p data-mosio-id=\"sub\">World</p>\n", "")
            .replace("<div data-mosio-id=\"other\"></div>", "<div data-mosio-id=\"other\"><p data-mosio-id=\"sub\">World</p></div>");
        let t = BASE.replace(">World<", ">Everyone<").replace("<p data-mosio-id=\"sub\"", "<p data-mosio-id=\"sub\" class=\"big\"");
        let (m, ctx) = run(BASE, &o, &t);
        assert!(ctx.conflicts.is_empty(), "{:?}", ctx.conflicts);
        let f = facts(&m.unwrap());
        assert_eq!(f["sub"].parent, "other");
        assert_eq!(f["sub"].text, "Everyone");
        assert_eq!(f["sub"].attrs["class"], "big");
    }

    #[test]
    fn deleting_an_edited_element_conflicts_and_deleting_an_untouched_one_does_not() {
        let o = BASE.replace("<h1 data-mosio-id=\"title\">Hello</h1>\n", "");
        let t = BASE.replace(">Hello<", ">Hey<");
        let (m, ctx) = run(BASE, &o, &t);
        assert!(m.is_none());
        let c = &ctx.conflicts[0];
        assert_eq!((c.kind, c.id.as_str(), c.field.as_str()), ("delete_edit", "title", "exists"));
        assert!(c.ours.is_null() && !c.theirs.is_null());
        let (m, ctx) = run(BASE, &o, &BASE.replace(">World<", ">All<"));
        assert!(ctx.conflicts.is_empty());
        assert!(!m.unwrap().contains("title"));
    }

    #[test]
    fn both_sides_moving_an_element_to_different_parents_conflicts() {
        let take = BASE.replace("<img data-mosio-id=\"pic\" src=\"a.png\">\n", "");
        let o = take
            .replace("<div data-mosio-id=\"other\"></div>", "<div data-mosio-id=\"other\"><img data-mosio-id=\"pic\" src=\"a.png\"></div>");
        let t = take.replace(
            "<h1 data-mosio-id=\"title\">Hello</h1>",
            "<h1 data-mosio-id=\"title\">Hello<img data-mosio-id=\"pic\" src=\"a.png\"></h1>",
        );
        let (m, ctx) = run(BASE, &o, &t);
        assert!(m.is_none());
        let c = &ctx.conflicts[0];
        assert_eq!((c.id.as_str(), c.field.as_str()), ("pic", "parent"));
        assert_eq!((c.ours.clone(), c.theirs.clone(), c.base.clone()), (json!("other"), json!("title"), json!("card")));
    }

    #[test]
    fn a_resolution_picks_a_side_or_a_value() {
        let o = BASE.replace(">Hello<", ">Hi<").replace("a.png", "x.png");
        let t = BASE.replace(">Hello<", ">Hey<");
        let mut ctx = Ctx::new(vec![("scenes/s1.html#title.text=theirs").to_string()]);
        let Merged::Text { text, .. } = merge(&mut ctx, "scenes/s1.html", BASE, &o, &t) else { panic!("conflicts: {:?}", ctx.conflicts) };
        assert!(text.contains(">Hey<") && text.contains("x.png"));
        let mut ctx = Ctx::new(vec![r#"scenes/s1.html#title.text="Yo & co""#.to_string()]);
        let Merged::Text { text, .. } = merge(&mut ctx, "scenes/s1.html", BASE, &o, &t) else { panic!() };
        assert!(text.contains(">Yo &amp; co<"));
    }

    #[test]
    fn files_without_ids_or_with_repaired_markup_are_left_to_the_line_merge() {
        let mut ctx = Ctx::new(Vec::new());
        assert!(matches!(merge(&mut ctx, "a.html", "<p>a</p>\n", "<p>b</p>\n", "<p>a</p>\n"), Merged::Lines));
        let bad = "<div data-mosio-id=\"a\"><b>x</div>\n";
        assert!(matches!(merge(&mut ctx, "a.html", bad, bad, bad), Merged::Lines));
    }

    // ---- property: a clean merge does not depend on which side is "ours"

    struct Rng(u64);
    impl Rng {
        fn next(&mut self, n: usize) -> usize {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 33) as usize) % n
        }
    }

    #[derive(Clone)]
    struct El {
        id: String,
        parent: usize,
        text: String,
        class: String,
        top: usize,
        left: usize,
    }

    /// Three containers (`c0`..`c2`) holding up to a dozen paragraphs, rendered one per line.
    fn render_model(els: &[El]) -> String {
        let mut s = String::from("<!doctype html>\n<html>\n<body>\n");
        for c in 0..3 {
            s.push_str(&format!("<div data-mosio-id=\"c{c}\">\n"));
            for e in els.iter().filter(|e| e.parent == c) {
                s.push_str(&format!(
                    "<p data-mosio-id=\"{}\" class=\"{}\" style=\"top:{}px; left:{}px\">{}</p>\n",
                    e.id, e.class, e.top, e.left, e.text
                ));
            }
            s.push_str("</div>\n");
        }
        s.push_str("</body>\n</html>\n");
        s
    }

    fn mutate(r: &mut Rng, els: &mut Vec<El>, tag: &str) {
        for _ in 0..1 + r.next(3) {
            match r.next(6) {
                _ if els.is_empty() => {}
                0 => {
                    let i = r.next(els.len());
                    els[i].text = format!("{tag}{}", r.next(3));
                }
                1 => {
                    let i = r.next(els.len());
                    els[i].class = format!("k{}", r.next(3));
                }
                2 => {
                    let i = r.next(els.len());
                    els[i].top = 10 * (1 + r.next(3));
                }
                3 => {
                    let i = r.next(els.len());
                    let e = els.remove(i);
                    let at = r.next(els.len() + 1);
                    els.insert(at, El { parent: r.next(3), ..e });
                }
                4 => {
                    let i = r.next(els.len());
                    els.remove(i);
                }
                _ => {
                    let at = r.next(els.len() + 1);
                    els.insert(
                        at,
                        El {
                            id: format!("{tag}{}", r.next(1000)),
                            parent: r.next(3),
                            text: "new".into(),
                            class: "n".into(),
                            top: 1,
                            left: 1,
                        },
                    );
                }
            }
        }
        // ids stay unique
        let mut seen = BTreeSet::new();
        els.retain(|e| seen.insert(e.id.clone()));
    }

    /// What a merge result means, independent of attribute and declaration order.
    fn meaning(html: &str) -> Vec<String> {
        facts(html).into_values().map(|f| format!("{:?}", (f.id, f.parent, f.text, f.attrs, f.style, f.siblings))).collect()
    }

    #[test]
    fn merging_does_not_depend_on_which_side_is_ours() {
        let mut r = Rng(0x5eed);
        let (mut clean, mut conflicted) = (0, 0);
        for _ in 0..400 {
            let base: Vec<El> = (0..2 + r.next(8))
                .map(|i| El { id: format!("e{i}"), parent: r.next(3), text: "t".into(), class: "k0".into(), top: 10, left: 5 })
                .collect();
            let (mut a, mut b) = (base.clone(), base.clone());
            mutate(&mut r, &mut a, "a");
            mutate(&mut r, &mut b, "b");
            let (hb, ha, hbb) = (render_model(&base), render_model(&a), render_model(&b));
            let (ab, ctx_ab) = run(&hb, &ha, &hbb);
            let (ba, ctx_ba) = run(&hb, &hbb, &ha);
            let key = |c: &Ctx| c.conflicts.iter().map(|x| (x.kind, x.id.clone(), x.field.clone())).collect::<BTreeSet<_>>();
            assert_eq!(
                ab.is_some(),
                ba.is_some(),
                "one order conflicts, the other does not:\nbase {hb}\nours {ha}\ntheirs {hbb}\n{:?}\n{:?}",
                ctx_ab.conflicts,
                ctx_ba.conflicts
            );
            match (ab, ba) {
                (Some(x), Some(y)) => {
                    clean += 1;
                    assert_eq!(issues(&x), 0, "{x}");
                    assert_eq!(meaning(&x), meaning(&y), "base {hb}\nours {ha}\ntheirs {hbb}");
                }
                _ => {
                    conflicted += 1;
                    assert_eq!(key(&ctx_ab), key(&ctx_ba), "base {hb}\nours {ha}\ntheirs {hbb}");
                }
            }
        }
        assert!(clean > 60 && conflicted > 20, "the generator should exercise both: {clean} clean, {conflicted} conflicting");
    }
}
