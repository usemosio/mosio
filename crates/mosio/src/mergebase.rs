//! Merge bases over the revision DAG (`parents` of every record).
//!
//! The best common ancestors of two revisions are found by painting down from both tips: every revision carries the
//! sides (A, B) that reach it, a revision reached by both is a candidate and from then on only paints "stale" to its
//! parents, so nothing above a candidate is reported. Revisions are visited newest first by generation (1 + the largest
//! generation of a parent: a property of the graph, so it does not depend on clocks). Candidates that are ancestors of
//! another candidate are then dropped. Two or more survivors mean a criss-cross history; they are all returned.
//!
//! The graph comes from a closure, so the same code serves the store and the fixtures below.

use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

const SIDE_A: u8 = 1;
const SIDE_B: u8 = 2;
const STALE: u8 = 4;
const RESULT: u8 = 8;

/// Every revision reachable from `tips`, with its parents. A revision `parents_of` cannot read has no parents.
pub fn closure(tips: &[&str], parents_of: &dyn Fn(&str) -> Vec<String>) -> BTreeMap<String, Vec<String>> {
    let mut g: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut stack: Vec<String> = tips.iter().map(|s| s.to_string()).collect();
    while let Some(c) = stack.pop() {
        if g.contains_key(&c) {
            continue;
        }
        let p = parents_of(&c);
        stack.extend(p.iter().filter(|x| !g.contains_key(*x)).cloned());
        g.insert(c, p);
    }
    g
}

fn generations(g: &BTreeMap<String, Vec<String>>) -> BTreeMap<String, u64> {
    let mut gens: BTreeMap<String, u64> = BTreeMap::new();
    for start in g.keys() {
        let mut stack = vec![start.clone()];
        while let Some(c) = stack.last().cloned() {
            if gens.contains_key(&c) {
                stack.pop();
                continue;
            }
            let ps = g.get(&c).map(Vec::as_slice).unwrap_or(&[]);
            let pending: Vec<&String> = ps.iter().filter(|p| g.contains_key(*p) && !gens.contains_key(*p)).collect();
            if pending.is_empty() {
                let v = 1 + ps.iter().filter_map(|p| gens.get(p)).max().copied().unwrap_or(0);
                gens.insert(c, v);
                stack.pop();
            } else {
                stack.extend(pending.into_iter().cloned());
            }
        }
    }
    gens
}

/// `id` and everything it descends from.
pub fn ancestors(g: &BTreeMap<String, Vec<String>>, id: &str) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    let mut stack = vec![id.to_string()];
    while let Some(c) = stack.pop() {
        if seen.insert(c.clone()) {
            stack.extend(g.get(&c).into_iter().flatten().cloned());
        }
    }
    seen
}

/// The best common ancestors of `a` and `b` over `g` (which must hold both), sorted by id. Empty when the histories
/// are unrelated; `[a]` when `a == b` or one is an ancestor of the other.
pub fn merge_bases(g: &BTreeMap<String, Vec<String>>, a: &str, b: &str) -> Vec<String> {
    if a == b {
        return vec![a.to_string()];
    }
    let gens = generations(g);
    let gen_of = |c: &str| gens.get(c).copied().unwrap_or(0);
    let mut flags: BTreeMap<String, u8> = BTreeMap::new();
    let mut queue: BinaryHeap<(u64, String)> = BinaryHeap::new();
    *flags.entry(a.to_string()).or_default() |= SIDE_A;
    *flags.entry(b.to_string()).or_default() |= SIDE_B;
    queue.push((gen_of(a), a.to_string()));
    queue.push((gen_of(b), b.to_string()));
    let mut found: Vec<String> = Vec::new();
    while queue.iter().any(|(_, c)| flags[c] & STALE == 0) {
        let Some((_, c)) = queue.pop() else { break };
        let mut f = flags[&c] & (SIDE_A | SIDE_B | STALE);
        if f == SIDE_A | SIDE_B {
            let e = flags.entry(c.clone()).or_default();
            if *e & RESULT == 0 {
                *e |= RESULT;
                found.push(c.clone());
            }
            f |= STALE;
        }
        for p in g.get(&c).into_iter().flatten() {
            let e = flags.entry(p.clone()).or_default();
            if *e & f == f {
                continue;
            }
            *e |= f;
            queue.push((gen_of(p), p.clone()));
        }
    }
    // a candidate that is an ancestor of another candidate is not a best base
    let anc: Vec<(String, BTreeSet<String>)> = found.iter().map(|c| (c.clone(), ancestors(g, c))).collect();
    let mut best: Vec<String> = found.iter().filter(|c| !anc.iter().any(|(o, set)| o != *c && set.contains(*c))).cloned().collect();
    best.sort();
    best.dedup();
    best
}

/// Whether `anc` is `of` or one of its ancestors.
pub fn is_ancestor(g: &BTreeMap<String, Vec<String>>, anc: &str, of: &str) -> bool {
    ancestors(g, of).contains(anc)
}

/// Revisions that `a` has and `b` lacks, and the other way round: how far two takes have diverged. Newest first by
/// generation.
pub fn ahead_behind(g: &BTreeMap<String, Vec<String>>, a: &str, b: &str) -> (Vec<String>, Vec<String>) {
    let (aa, bb) = (ancestors(g, a), ancestors(g, b));
    let gens = generations(g);
    let order = |mut v: Vec<String>| {
        v.sort_by(|x, y| gens.get(y).cmp(&gens.get(x)).then(x.cmp(y)));
        v
    };
    (order(aa.difference(&bb).cloned().collect()), order(bb.difference(&aa).cloned().collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A graph from `child: parents` lines. Fixtures re-derive the standard cases (linear, fork, diamond, criss-cross).
    fn graph(spec: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
        spec.iter().map(|(c, p)| (c.to_string(), p.iter().map(|s| s.to_string()).collect())).collect()
    }

    fn bases(g: &BTreeMap<String, Vec<String>>, a: &str, b: &str) -> Vec<String> {
        let ab = merge_bases(g, a, b);
        assert_eq!(ab, merge_bases(g, b, a), "merge-base is symmetric");
        ab
    }

    #[test]
    fn linear_history() {
        let g = graph(&[("a", &[]), ("b", &["a"]), ("c", &["b"]), ("d", &["c"])]);
        assert_eq!(bases(&g, "d", "b"), ["b"], "an ancestor is its own base");
        assert_eq!(bases(&g, "a", "d"), ["a"]);
        assert_eq!(bases(&g, "c", "c"), ["c"]);
        assert!(is_ancestor(&g, "b", "d") && !is_ancestor(&g, "d", "b"));
    }

    #[test]
    fn fork() {
        //   a - b - c
        //        \- d - e
        let g = graph(&[("a", &[]), ("b", &["a"]), ("c", &["b"]), ("d", &["b"]), ("e", &["d"])]);
        assert_eq!(bases(&g, "c", "e"), ["b"]);
        let (ahead, behind) = ahead_behind(&g, "c", "e");
        assert_eq!((ahead, behind), (vec!["c".to_string()], vec!["e".to_string(), "d".to_string()]));
    }

    #[test]
    fn diamond() {
        //     a
        //    / \
        //   b   c
        //    \ /
        //     d - e      and a branch f off c
        let g = graph(&[("a", &[]), ("b", &["a"]), ("c", &["a"]), ("d", &["b", "c"]), ("e", &["d"]), ("f", &["c"])]);
        assert_eq!(bases(&g, "e", "f"), ["c"], "c, not a: c is a descendant of a");
        assert_eq!(bases(&g, "b", "c"), ["a"]);
        assert_eq!(bases(&g, "d", "b"), ["b"]);
    }

    #[test]
    fn criss_cross_has_two_best_bases() {
        //     a
        //    / \
        //   b   c
        //   |\ /|
        //   | X |
        //   |/ \|
        //   d   e      d = merge(b, c), e = merge(c, b)
        let g = graph(&[("a", &[]), ("b", &["a"]), ("c", &["a"]), ("d", &["b", "c"]), ("e", &["c", "b"])]);
        assert_eq!(bases(&g, "d", "e"), ["b", "c"]);
        // and a revision on top of each side still sees both
        let g2 = {
            let mut g2 = g;
            g2.insert("f".into(), vec!["d".into()]);
            g2.insert("h".into(), vec!["e".into()]);
            g2
        };
        assert_eq!(bases(&g2, "f", "h"), ["b", "c"]);
    }

    #[test]
    fn unrelated_histories_have_no_base() {
        let g = graph(&[("a", &[]), ("b", &["a"]), ("x", &[]), ("y", &["x"])]);
        assert!(bases(&g, "b", "y").is_empty());
    }

    #[test]
    fn a_long_shared_history_with_a_late_fork() {
        let mut spec: Vec<(String, Vec<String>)> = vec![("r0".into(), vec![])];
        for i in 1..200 {
            spec.push((format!("r{i}"), vec![format!("r{}", i - 1)]));
        }
        spec.push(("l".into(), vec!["r150".into()]));
        spec.push(("m".into(), vec!["r199".into()]));
        let g: BTreeMap<String, Vec<String>> = spec.into_iter().collect();
        assert_eq!(bases(&g, "l", "m"), ["r150"]);
    }

    #[test]
    fn closure_reads_only_what_the_tips_reach() {
        let g = graph(&[("a", &[]), ("b", &["a"]), ("z", &[])]);
        let c = closure(&["b"], &|id| g.get(id).cloned().unwrap_or_default());
        assert_eq!(c.keys().cloned().collect::<Vec<_>>(), ["a", "b"]);
    }
}
