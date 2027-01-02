//! The results of `querySelectorAll` that are kept from one call to the next.
use blitz_dom::{BaseDocument, NodeId};
use std::collections::HashMap;

/// What `querySelectorAll` gave, by selector and by the node asked, until something in the document changes that can
/// change it. The page's own scripts ask the same few selectors in every frame, and so does media.js.
#[derive(Default)]
pub(crate) struct Queries(HashMap<String, HashMap<u64, String>>);

impl Queries {
    /// Whether a selector's result hangs on the elements, their order and their attributes alone. What text, the state
    /// of a control or a language can change is not kept, nor a selector with escapes (an attribute's name may hide in it).
    fn keeps(selector: &str) -> bool {
        const PURE: [&str; 14] = ["not(", "is(", "where(", "has(", "root", "first-child", "last-child", "only-child", "nth-child(", "nth-last-child(", "first-of-type", "last-of-type", "only-of-type", "nth-of-type("];
        !selector.contains('\\') && selector.split(':').skip(1).all(|r| PURE.iter().any(|p| r.strip_prefix(p).is_some_and(|r| p.ends_with('(') || !r.starts_with(|c: char| c == '-' || c == '_' || c.is_alphanumeric()))))
    }
    /// The numbers of the elements under `scope` that match, as the shim takes them.
    pub(crate) fn all(&mut self, doc: &BaseDocument, scope: NodeId, selector: &str) -> Option<&String> {
        let known = self.0.get(selector).is_some_and(|m| m.contains_key(&scope.as_u64()));
        if !known {
            let found = doc.query_selector_all_in(scope, selector).ok()?;
            let text = found.iter().map(|x| x.as_u64().to_string()).collect::<Vec<_>>().join(",");
            if self.0.len() > 2000 { self.0.clear(); }
            // (one that is not kept is asked again the next time)
            self.0.entry(selector.to_string()).or_default().insert(scope.as_u64(), text);
        }
        self.0.get(selector)?.get(&scope.as_u64())
    }
    /// Forgets the results that are not to be kept.
    pub(crate) fn tidy(&mut self, selector: &str) { if !Self::keeps(selector) { self.0.remove(selector); } }
    /// An element came, went or moved.
    pub(crate) fn moved(&mut self) { self.0.clear(); }
    /// An attribute was set or taken away: it can only change the selectors that name it, and `.a` and `#a`.
    pub(crate) fn attribute(&mut self, name: &str) {
        if name.eq_ignore_ascii_case("class") || name.eq_ignore_ascii_case("id") { return self.0.clear(); }
        if self.0.is_empty() { return; }
        self.0.retain(|s, _| !Self::names(s, name));
    }
    /// Whether the selector asks for attribute `name`, which it can only between a bracket and what follows the name
    /// (`[a]`, `[a=b]`, `[x|a]`). A bracket in a value or a comment may say so of one that does not.
    fn names(selector: &str, name: &str) -> bool {
        if selector.contains("/*") { return true; }
        let local = name.rsplit(':').next().unwrap();
        selector.split('[').skip(1).any(|p| p[..p.find(['=', ']']).unwrap_or(p.len())]
            .split(|c: char| c.is_ascii() && !c.is_ascii_alphanumeric() && c != '-' && c != '_')
            .any(|n| n.eq_ignore_ascii_case(name) || n.eq_ignore_ascii_case(local)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_attribute_is_named_in_brackets_only() {
        for s in ["[d]", "a [ d ]", "[x|d]", "[*|D]", "[d='1']", "[d|=en]", "[d~=x]", "[e][d^=x]", ":not(b, [d])", "a/* [ */[d]"] { assert!(Queries::names(s, "d"), "{s}"); }
        for s in ["video", "div > #d.d", "[data-d]", "[id]", "[src=d]"] { assert!(!Queries::names(s, "d"), "{s}"); }
        assert!(Queries::names("[*|href]", "xlink:href"));
    }
}
