//! Markup read into a document of its own, for `DOMParser`: the nodes in the order they are written, as JSON. Nothing
//! of it is in the page. HTML is read by html5ever, which reads the page too, and XML by roxmltree, which stops at the
//! first mistake, as a browser's XML parser does.
use crate::report::note;
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::tree_builder::{ElementFlags, NodeOrText, QuirksMode, TreeBuilderOpts, TreeSink};
use html5ever::{Attribute, ParseOpts, QualName};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::cell::{Ref, RefCell};

/// A document as `[node type, the parent's place in this list, name, namespace, attributes or text]` for each node; the
/// first is the document. XML that is not well formed gives the sentence that says why.
pub(crate) fn read(kind: &str, text: &str) -> String {
    if kind == "html" { return html(text); }
    xml(text).unwrap_or_else(|why| {
        note(format!("DOMParser: XML that is not well formed, so the page got a <parsererror>: {why}"));
        json!(why).to_string()
    })
}

fn xml(text: &str) -> Result<String, String> {
    let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(text, opts).map_err(|e| e.to_string())?;
    let source = doc.input_text();
    let mut place = std::collections::HashMap::new();
    let mut out = vec![json!([9, 0, "", null, ""])];
    place.insert(doc.root().id(), 0);
    let mut kind = doctype(&source[..doc.root_element().range().start]);
    for n in doc.root().descendants().skip(1) {
        if let Some((_, name)) = kind.filter(|k| k.0 < n.range().start) { out.push(json!([10, 0, name, null, ""])); kind = None; }
        let parent = n.parent().map_or(0, |p| place[&p.id()]);
        if n.is_element() {
            // names as they are written, with their prefix; a namespace is declared where the parent did not have it
            let written = source[n.range()].strip_prefix('<').unwrap_or("");
            let name = &written[..written.find(|c: char| c.is_whitespace() || c == '/' || c == '>').unwrap_or(written.len())];
            let above = n.parent_element();
            let mut attrs: Vec<Value> = n.namespaces().filter(|s| s.name() != Some("xml") && above.and_then(|p| p.lookup_namespace_uri(s.name())) != Some(s.uri()))
                .map(|s| json!([s.name().map_or("xmlns".to_string(), |p| format!("xmlns:{p}")), s.uri()])).collect();
            attrs.extend(n.attributes().map(|a| json!([source[a.range_qname()], a.value()])));
            place.insert(n.id(), out.len());
            out.push(json!([1, parent, name, n.tag_name().namespace().filter(|s| !s.is_empty()), attrs]));
        } else if let Some(pi) = n.pi() {
            out.push(json!([7, parent, pi.target, null, pi.value.unwrap_or("")]));
        } else {
            // (text beside a CDATA section is one node with it here, and ones of their own in a browser)
            let kind = if n.is_comment() { 8 } else if source[n.range()].starts_with("<![CDATA[") && source[n.range()].find("]]>").is_some_and(|i| i + 3 == n.range().len()) { 4 } else { 3 };
            out.push(json!([kind, parent, "", null, n.text().unwrap_or("")]));
        }
    }
    Ok(Value::Array(out).to_string())
}

/// Where a `<!DOCTYPE name ...>` is before the root element, and the name.
fn doctype(prolog: &str) -> Option<(usize, &str)> {
    let at = prolog.find("<!DOCTYPE")?;
    let rest = prolog[at + 9..].trim_start();
    Some((at, &rest[..rest.find(|c: char| c.is_whitespace() || c == '>' || c == '[').unwrap_or(rest.len())]))
}

enum Data { Document, Doctype(String), Element(QualName, Vec<Attribute>), Text(String), Comment(String) }
struct Node { parent: Option<usize>, kids: Vec<usize>, data: Data }
/// The tree html5ever builds; a node is known by its place in the list.
struct Tree(RefCell<Vec<Node>>);

impl Tree {
    fn add(&self, data: Data) -> usize { let mut t = self.0.borrow_mut(); t.push(Node { parent: None, kids: vec![], data }); t.len() - 1 }
    fn cut(&self, n: usize) {
        let mut t = self.0.borrow_mut();
        if let Some(p) = t[n].parent.take() { t[p].kids.retain(|k| *k != n); }
    }
    /// Puts a node or text in `parent` at `at`; text joins the text before it.
    fn put(&self, parent: usize, at: usize, what: NodeOrText<usize>) {
        let n = match what {
            NodeOrText::AppendNode(n) => n,
            NodeOrText::AppendText(text) => {
                {
                    let mut t = self.0.borrow_mut();
                    let before = at.checked_sub(1).map(|i| t[parent].kids[i]);
                    if let Some(b) = before { if let Data::Text(old) = &mut t[b].data { old.push_str(&text); return; } }
                }
                self.add(Data::Text(text.to_string()))
            }
        };
        let mut t = self.0.borrow_mut();
        t[n].parent = Some(parent);
        t[parent].kids.insert(at, n);
    }
    fn len(&self, n: usize) -> usize { self.0.borrow()[n].kids.len() }
}

impl TreeSink for Tree {
    type Handle = usize;
    type Output = Self;
    type ElemName<'a> = Ref<'a, QualName>;
    fn finish(self) -> Self { self }
    fn parse_error(&self, _: Cow<'static, str>) {}
    fn get_document(&self) -> usize { 0 }
    fn elem_name<'a>(&'a self, n: &'a usize) -> Ref<'a, QualName> {
        Ref::map(self.0.borrow(), |t| match &t[*n].data { Data::Element(name, _) => name, _ => unreachable!("html5ever asks the name of elements only") })
    }
    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, _: ElementFlags) -> usize { self.add(Data::Element(name, attrs)) }
    fn create_comment(&self, text: StrTendril) -> usize { self.add(Data::Comment(text.to_string())) }
    fn create_pi(&self, _: StrTendril, data: StrTendril) -> usize { self.add(Data::Comment(data.to_string())) }
    fn append(&self, parent: &usize, child: NodeOrText<usize>) {
        if let NodeOrText::AppendNode(n) = &child { self.cut(*n); }
        self.put(*parent, self.len(*parent), child);
    }
    fn append_based_on_parent_node(&self, element: &usize, before: &usize, child: NodeOrText<usize>) {
        let inside = self.0.borrow()[*element].parent.is_some();
        if inside { self.append_before_sibling(element, child) } else { self.append(before, child) }
    }
    fn append_before_sibling(&self, sibling: &usize, child: NodeOrText<usize>) {
        if let NodeOrText::AppendNode(n) = &child { self.cut(*n); }
        let (parent, at) = { let t = self.0.borrow(); let p = t[*sibling].parent.expect("a sibling has a parent"); (p, t[p].kids.iter().position(|k| k == sibling).unwrap()) };
        self.put(parent, at, child);
    }
    fn append_doctype_to_document(&self, name: StrTendril, _: StrTendril, _: StrTendril) {
        let n = self.add(Data::Doctype(name.to_string()));
        self.put(0, self.len(0), NodeOrText::AppendNode(n));
    }
    // what a <template> holds is kept in it, as in one a script makes
    fn get_template_contents(&self, n: &usize) -> usize { *n }
    fn same_node(&self, a: &usize, b: &usize) -> bool { a == b }
    fn set_quirks_mode(&self, _: QuirksMode) {}
    fn add_attrs_if_missing(&self, n: &usize, more: Vec<Attribute>) {
        if let Data::Element(_, attrs) = &mut self.0.borrow_mut()[*n].data {
            for a in more { if !attrs.iter().any(|b| b.name == a.name) { attrs.push(a); } }
        }
    }
    fn remove_from_parent(&self, n: &usize) { self.cut(*n); }
    fn reparent_children(&self, from: &usize, to: &usize) {
        let mut t = self.0.borrow_mut();
        let kids = std::mem::take(&mut t[*from].kids);
        for k in &kids { t[*k].parent = Some(*to); }
        t[*to].kids.extend(kids);
    }
}

fn html(text: &str) -> String {
    let opts = ParseOpts { tree_builder: TreeBuilderOpts { scripting_enabled: false, ..Default::default() }, ..Default::default() };
    let tree = Tree(RefCell::new(vec![Node { parent: None, kids: vec![], data: Data::Document }]));
    let tree = html5ever::parse_document(tree, opts).one(StrTendril::from(text)).0.into_inner();
    let mut out: Vec<Value> = vec![];
    let mut open = vec![(0usize, 0usize)];
    while let Some((n, parent)) = open.pop() {
        let place = out.len();
        out.push(match &tree[n].data {
            Data::Document => json!([9, 0, "", null, ""]),
            Data::Doctype(name) => json!([10, parent, name, null, ""]),
            Data::Text(t) => json!([3, parent, "", null, t]),
            Data::Comment(t) => json!([8, parent, "", null, t]),
            Data::Element(name, attrs) => {
                let attrs: Vec<Value> = attrs.iter().map(|a| json!([a.name.prefix.as_ref().filter(|p| !p.is_empty()).map_or(a.name.local.to_string(), |p| format!("{p}:{}", a.name.local)), &*a.value])).collect();
                json!([1, parent, &*name.local, &*name.ns, attrs])
            }
        });
        open.extend(tree[n].kids.iter().rev().map(|k| (*k, place)));
    }
    Value::Array(out).to_string()
}
