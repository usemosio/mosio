//! Three-way merge of sequences: a diff3 over two `similar` diffs against the common base. Generic over the item, so
//! the same code merges lines of text, the tokens of an element's body and the ids of a JSON array.
//!
//! Two hunks that overlap or touch (they share a base position) are one region: identical replacements merge, anything
//! else is a conflict. That is the conservative rule line merges use everywhere; a clean result never depends on which
//! side is "ours".

use similar::{Algorithm, DiffTag, capture_diff_slices};
use std::hash::Hash;
use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Chunk<T> {
    Clean(Vec<T>),
    Conflict { base: Vec<T>, ours: Vec<T>, theirs: Vec<T> },
}

struct Hunk {
    base: Range<usize>,
    side: Range<usize>,
}

fn hunks<T: Eq + Hash + Ord>(base: &[T], side: &[T]) -> Vec<Hunk> {
    capture_diff_slices(Algorithm::Myers, base, side)
        .iter()
        .map(|op| op.as_tag_tuple())
        .filter(|(tag, ..)| *tag != DiffTag::Equal)
        .map(|(_, base, side)| Hunk { base, side })
        .collect()
}

/// One side's version of base[lo..hi]: its hunks inside the region applied to the base.
fn version<T: Clone>(base: &[T], side: &[T], hs: &[&Hunk], lo: usize, hi: usize) -> Vec<T> {
    let mut out = Vec::new();
    let mut cur = lo;
    for h in hs {
        out.extend_from_slice(&base[cur..h.base.start]);
        out.extend_from_slice(&side[h.side.clone()]);
        cur = h.base.end;
    }
    out.extend_from_slice(&base[cur..hi]);
    out
}

pub fn merge3<T: Clone + Eq + Hash + Ord>(base: &[T], ours: &[T], theirs: &[T]) -> Vec<Chunk<T>> {
    let (ho, ht) = (hunks(base, ours), hunks(base, theirs));
    let (mut i, mut j, mut pos) = (0, 0, 0);
    let mut out: Vec<Chunk<T>> = Vec::new();
    let push_clean = |out: &mut Vec<Chunk<T>>, v: Vec<T>| {
        if v.is_empty() {
            return;
        }
        match out.last_mut() {
            Some(Chunk::Clean(prev)) => prev.extend(v),
            _ => out.push(Chunk::Clean(v)),
        }
    };
    while i < ho.len() || j < ht.len() {
        let from_ours = j >= ht.len() || (i < ho.len() && ho[i].base.start <= ht[j].base.start);
        let first = if from_ours { &ho[i] } else { &ht[j] };
        let (lo, mut hi) = (first.base.start, first.base.end);
        push_clean(&mut out, base[pos..lo].to_vec());
        let (mut mine, mut theirs_h): (Vec<&Hunk>, Vec<&Hunk>) = (Vec::new(), Vec::new());
        loop {
            if i < ho.len() && ho[i].base.start <= hi {
                hi = hi.max(ho[i].base.end);
                mine.push(&ho[i]);
                i += 1;
            } else if j < ht.len() && ht[j].base.start <= hi {
                hi = hi.max(ht[j].base.end);
                theirs_h.push(&ht[j]);
                j += 1;
            } else {
                break;
            }
        }
        pos = hi;
        let (vo, vt) = (version(base, ours, &mine, lo, hi), version(base, theirs, &theirs_h, lo, hi));
        if mine.is_empty() {
            push_clean(&mut out, vt);
        } else if theirs_h.is_empty() || vo == vt {
            push_clean(&mut out, vo);
        } else {
            out.push(Chunk::Conflict { base: base[lo..hi].to_vec(), ours: vo, theirs: vt });
        }
    }
    push_clean(&mut out, base[pos..].to_vec());
    out
}

/// Split text into lines that keep their terminator, so joining them gives the text back.
pub fn lines(s: &str) -> Vec<&str> {
    s.split_inclusive('\n').collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(c: &[Chunk<char>]) -> Option<String> {
        let mut s = String::new();
        for x in c {
            match x {
                Chunk::Clean(v) => s.extend(v),
                Chunk::Conflict { .. } => return None,
            }
        }
        Some(s)
    }
    fn m(b: &str, o: &str, t: &str) -> Option<String> {
        let (b, o, t): (Vec<char>, Vec<char>, Vec<char>) = (b.chars().collect(), o.chars().collect(), t.chars().collect());
        flat(&merge3(&b, &o, &t))
    }

    #[test]
    fn distant_edits_combine_and_adjacent_ones_conflict() {
        assert_eq!(m("abcdefg", "aBcdefg", "abcdeFg").as_deref(), Some("aBcdeFg"));
        assert_eq!(m("abcdefg", "aBcdefg", "abCdefg"), None);
        assert_eq!(m("abc", "abc", "aXc").as_deref(), Some("aXc"));
        assert_eq!(m("abc", "aXc", "aXc").as_deref(), Some("aXc"));
    }

    #[test]
    fn insert_and_delete_are_symmetric() {
        let (b, o, t) = ("abcdef", "abcdef!", "bcdef");
        assert_eq!(m(b, o, t), m(b, t, o));
        assert_eq!(m(b, o, t).as_deref(), Some("bcdef!"));
    }

    #[test]
    fn same_insert_on_both_sides_is_one_insert() {
        assert_eq!(m("ab", "aXb", "aXb").as_deref(), Some("aXb"));
        assert_eq!(m("ab", "aXb", "aYb"), None);
    }
}
