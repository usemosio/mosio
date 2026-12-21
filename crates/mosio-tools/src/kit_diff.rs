//! The Kit document: per-section diff, three-way merge and section edits.

use super::*;

/// One changed front matter key.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct KeyChange {
    pub key: String,
    pub before: Option<Value>,
    pub after: Option<Value>,
}

/// One line of a section diff: `" "` same, `"-"` removed, `"+"` added.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Line {
    pub tag: &'static str,
    pub text: String,
}

/// How one section changed between two documents.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct SectionChange {
    pub key: String,
    pub heading: String,
    /// `added`, `removed` or `changed`
    pub change: &'static str,
    pub lines: Vec<Line>,
}

/// The difference between two documents: the front matter keys and the sections that changed.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Diff {
    pub front: Vec<KeyChange>,
    pub sections: Vec<SectionChange>,
}

impl Diff {
    /// Nothing changed.
    pub fn is_empty(&self) -> bool {
        self.front.is_empty() && self.sections.is_empty()
    }

    /// One line per change, for logs and the CLI (`colors changed`, `+ Ciri khas`, `~ Gaya bicara`).
    pub fn summary(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .front
            .iter()
            .map(|k| match (&k.before, &k.after) {
                (None, Some(_)) => format!("+ {}", k.key),
                (Some(_), None) => format!("- {}", k.key),
                _ => format!("~ {}", k.key),
            })
            .collect();
        out.extend(self.sections.iter().map(|s| {
            let name = if s.heading.is_empty() { "(pembuka)".to_string() } else { s.heading.clone() };
            match s.change {
                "added" => format!("+ ## {name}"),
                "removed" => format!("- ## {name}"),
                _ => format!("~ ## {name}"),
            }
        }));
        out
    }
}

fn line_diff(a: &str, b: &str) -> Vec<Line> {
    similar::TextDiff::from_lines(a, b)
        .iter_all_changes()
        .map(|c| Line {
            tag: match c.tag() {
                similar::ChangeTag::Equal => " ",
                similar::ChangeTag::Delete => "-",
                similar::ChangeTag::Insert => "+",
            },
            text: c.value().trim_end_matches('\n').to_string(),
        })
        .collect()
}

/// The difference from `a` to `b`, by front matter key and by section.
pub fn diff(a: &KitDoc, b: &KitDoc) -> Diff {
    let mut out = Diff::default();
    let keys: BTreeSet<&String> = a.front.keys().chain(b.front.keys()).collect();
    for k in keys {
        let (x, y) = (a.front.get(k), b.front.get(k));
        if x != y {
            out.front.push(KeyChange { key: k.clone(), before: x.cloned(), after: y.cloned() });
        }
    }
    let am: BTreeMap<&str, &Section> = a.sections.iter().map(|s| (s.key.as_str(), s)).collect();
    let bm: BTreeMap<&str, &Section> = b.sections.iter().map(|s| (s.key.as_str(), s)).collect();
    // in b's order, then what only a had
    for s in &b.sections {
        match am.get(s.key.as_str()) {
            None if s.text.trim().is_empty() => {}
            None => out.sections.push(SectionChange {
                key: s.key.clone(),
                heading: s.heading.clone(),
                change: "added",
                lines: line_diff("", &s.text),
            }),
            // trailing blank lines are layout, not content: adding a section after this one adds one to it
            Some(old) if old.text.trim_end() != s.text.trim_end() => out.sections.push(SectionChange {
                key: s.key.clone(),
                heading: s.heading.clone(),
                change: "changed",
                lines: line_diff(old.text.trim_end(), s.text.trim_end()),
            }),
            Some(_) => {}
        }
    }
    for s in &a.sections {
        if !bm.contains_key(s.key.as_str()) && !s.text.trim().is_empty() {
            out.sections.push(SectionChange {
                key: s.key.clone(),
                heading: s.heading.clone(),
                change: "removed",
                lines: line_diff(&s.text, ""),
            });
        }
    }
    out
}

/// Why a three-way merge could not be done: the keys and sections both sides changed differently.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Conflict {
    pub front: Vec<String>,
    pub sections: Vec<String>,
}

/// Applies the change from `base` to `theirs` onto `ours`, by front matter key and by section: a key or section only
/// `theirs` changed takes their value; one only `ours` changed keeps ours; one both changed the same way is fine; one
/// both changed differently is a conflict. Used to accept a suggestion made on an older revision.
pub fn merge3(base: &KitDoc, ours: &KitDoc, theirs: &KitDoc) -> Result<String, Conflict> {
    let mut conflict = Conflict { front: Vec::new(), sections: Vec::new() };
    let mut front = ours.front.clone();
    let keys: BTreeSet<&String> = base.front.keys().chain(ours.front.keys()).chain(theirs.front.keys()).collect();
    for k in keys {
        let (b, o, t) = (base.front.get(k), ours.front.get(k), theirs.front.get(k));
        if t == b || t == o {
            continue;
        }
        if o != b {
            conflict.front.push(k.clone());
            continue;
        }
        match t {
            Some(v) => {
                front.insert(k.clone(), v.clone());
            }
            None => {
                front.remove(k);
            }
        }
    }
    let find = |d: &KitDoc, k: &str| d.sections.iter().find(|s| s.key == k).map(|s| s.text.clone());
    // sections are equal when they differ only in trailing blank lines (layout, see `diff`)
    let same = |x: &Option<String>, y: &Option<String>| x.as_deref().map(str::trim_end) == y.as_deref().map(str::trim_end);
    let mut out: Vec<Section> = ours.sections.clone();
    let keys: Vec<String> = {
        let mut ks: Vec<String> = base.sections.iter().map(|s| s.key.clone()).collect();
        for s in ours.sections.iter().chain(theirs.sections.iter()) {
            if !ks.contains(&s.key) {
                ks.push(s.key.clone());
            }
        }
        ks
    };
    for k in keys {
        let (b, o, t) = (find(base, &k), find(ours, &k), find(theirs, &k));
        if same(&t, &b) || same(&t, &o) {
            continue;
        }
        if !same(&o, &b) {
            conflict.sections.push(k);
            continue;
        }
        match (t, out.iter().position(|s| s.key == k)) {
            (Some(text), Some(i)) => {
                if let Some(s) = out.get_mut(i) {
                    s.text = text;
                }
            }
            (Some(text), None) => {
                let heading = theirs.sections.iter().find(|s| s.key == k).map(|s| s.heading.clone()).unwrap_or_default();
                let mut text = text;
                if out.last().is_some_and(|l| !l.text.ends_with("\n\n"))
                    && !text.starts_with('\n')
                    && let Some(l) = out.last_mut()
                {
                    l.text.push('\n');
                }
                if !text.ends_with('\n') {
                    text.push('\n');
                }
                out.push(Section { key: k, heading, text });
            }
            (None, Some(i)) => {
                out.remove(i);
            }
            (None, None) => {}
        }
    }
    if !conflict.front.is_empty() || !conflict.sections.is_empty() {
        return Err(conflict);
    }
    Ok(write(&front, &join_sections(&out)))
}

/// Replaces (or adds) one section by canonical key with `text` (a body without the heading line; the heading is kept, or
/// `heading` when the section is new). Empty `text` removes the section.
pub fn set_section(doc: &KitDoc, key: &str, heading: &str, text: &str) -> String {
    let mut secs = doc.sections.clone();
    let body = text.trim();
    let pos = secs
        .iter()
        .position(|s| s.key == key || (key != PREAMBLE && section_key(&s.heading) == section_key(heading) && !heading.is_empty()));
    if body.is_empty() {
        if let Some(i) = pos {
            secs.remove(i);
        }
    } else {
        let make = |h: &str| if key == PREAMBLE { format!("{body}\n\n") } else { format!("## {h}\n{body}\n\n") };
        match pos {
            Some(i) => {
                if let Some(s) = secs.get_mut(i) {
                    let h = if s.heading.is_empty() { heading.to_string() } else { s.heading.clone() };
                    s.text = make(&h);
                }
            }
            None => {
                if let Some(l) = secs.last_mut()
                    && !l.text.is_empty()
                    && !l.text.ends_with("\n\n")
                {
                    l.text.push('\n');
                }
                secs.push(Section { key: key.into(), heading: heading.into(), text: make(heading) });
            }
        }
    }
    let joined = join_sections(&secs);
    write(&doc.front, joined.trim_end_matches('\n').to_string().as_str()) + "\n"
}
