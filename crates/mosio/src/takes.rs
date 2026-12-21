//! Takes (named lines of work), tags, `undo` and the reflog command, on the v2 revision store.
//!
//! A take is a head: `.mosio/refs/heads/<name>` holds its tip, `.mosio/takes/<name>.json` the story around it. An
//! agent tries two directions as two takes; the user compares them (`take compare`) and keeps one (`take keep`).
//! Every function here runs under the project lock (the CLI calls them through `revision::guarded`), so reading a ref
//! and writing it back are one step. A take that only moved ahead of the one it forked from is kept by fast-forward;
//! one that diverged is merged (see `merge`).

use crate::mergebase;
use crate::refs::{self, Head, ReflogEntry, TAKE_SCHEMA, TakeMeta};
use crate::revision::{self, CommitMeta, Store};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// What `take switch` does with uncommitted changes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dirty {
    Refuse,
    /// commit them on the take being left
    Snapshot,
    /// throw them away
    Discard,
}

fn graph(st: &Store, tips: &[&str]) -> BTreeMap<String, Vec<String>> {
    mergebase::closure(tips, &|id| st.load_record(id).map(|r| r.parents).unwrap_or_default())
}

fn tip_of(st: &Store, name: &str) -> Result<String> {
    refs::check_ref_name(name)?;
    refs::read_ref(st.dir(), "heads", name).with_context(|| format!("E_TAKE_NOT_FOUND: there is no take {name:?} (mosio take list)"))
}

/// Up to ten changed files of the working tree, as `M path`, `+ path`, `- path`.
pub(crate) fn dirty_lines(st: &Store) -> Result<Option<Vec<String>>> {
    let s = st.status()?;
    if s["dirty"] != true {
        return Ok(None);
    }
    let mut lines: Vec<String> = s["changed"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| {
            let mark = match c["kind"].as_str() {
                Some("added") => "+",
                Some("removed") => "-",
                _ => "M",
            };
            format!("{mark} {}", c["file"].as_str().unwrap_or(""))
        })
        .collect();
    if lines.len() > 10 {
        let more = lines.len() - 10;
        lines.truncate(10);
        lines.push(format!("... and {more} more"));
    }
    Ok(Some(lines))
}

pub(crate) fn refuse_dirty(lines: &[String], then: &str) -> anyhow::Error {
    anyhow::anyhow!("E_TAKE_DIRTY: the working tree has uncommitted changes ({}); commit them, or {then}", lines.join("; "))
}

/// `mosio take new NAME`: a take that starts at `from` (a revision, tag or take; default HEAD). It does not become the
/// current take unless `switch`.
pub fn take_new(
    st: &Store,
    name: &str,
    from: Option<&str>,
    title: Option<&str>,
    goal: Option<&str>,
    switch: bool,
    meta: &CommitMeta,
) -> Result<Value> {
    refs::check_ref_name(name)?;
    for (what, v) in [("--title", title), ("--goal", goal)] {
        if let Some(v) = v {
            refs::check_text(what, v, 200)?;
            revision::refuse_secret(what, v)?;
        }
    }
    let dir = st.dir();
    ensure!(
        refs::read_ref(dir, "heads", name).is_none() && refs::read_ref(dir, "tags", name).is_none(),
        "E_TAKE_EXISTS: there is already a take or tag named {name:?}"
    );
    let tip = match from {
        Some(f) => st.resolve(f)?,
        None => st.head().context("E_TAKE_NO_REVISION: the project has no revision yet; commit first (mosio commit)")?,
    };
    st.load_record(&tip)?;
    let base_take = match from {
        Some(f) if refs::read_ref(dir, "heads", f).is_some() => Some(f.to_string()),
        _ => Some(st.current_take()),
    };
    let now = refs::now_secs();
    refs::append_reflog(
        dir,
        &refs::branch_log_rel(name),
        &ReflogEntry {
            old: None,
            new: tip.clone(),
            event: "take-new".into(),
            author: meta.author.clone(),
            at: now,
            msg: format!("take {name} from {tip}"),
        },
    )?;
    refs::update_ref(dir, "heads", name, None, &tip)?;
    refs::write_take(
        dir,
        &TakeMeta {
            schema: TAKE_SCHEMA.into(),
            name: name.into(),
            title: title.map(String::from),
            goal: goal.map(String::from),
            created_unix: now,
            created_by: meta.author.clone(),
            base: Some(tip.clone()),
            base_take,
            state: "open".into(),
            kept_into: None,
        },
    )?;
    let mut out = json!({ "ok": true, "take": name, "tip": tip, "switched": false });
    if switch {
        let r = take_switch(st, name, Dirty::Refuse, meta)?;
        out["switched"] = json!(true);
        out["tree"] = r["tree"].clone();
    }
    Ok(out)
}

/// `mosio take list`.
pub fn take_list(st: &Store) -> Result<Value> {
    let dir = st.dir();
    let heads = refs::list_refs(dir, "heads");
    let current = match st.current_head() {
        Head::Branch(n) => Some(n),
        _ => None,
    };
    let tips: Vec<&str> = heads.iter().map(|(_, t)| t.as_str()).collect();
    let g = graph(st, &tips);
    let tip_by_name: BTreeMap<&str, &str> = heads.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
    let mut rows = Vec::new();
    for (name, tip) in &heads {
        let meta = refs::read_take(dir, name);
        let base_name = meta.as_ref().and_then(|m| m.base_take.clone()).filter(|b| b != name && tip_by_name.contains_key(b.as_str()));
        let (ahead, behind) = match base_name.as_deref().and_then(|b| tip_by_name.get(b)) {
            Some(b) => {
                let (a, bh) = mergebase::ahead_behind(&g, tip, b);
                (a.len(), bh.len())
            }
            None => (0, 0),
        };
        let updated = st.load_record(tip).map(|r| r.created_unix).unwrap_or(0);
        rows.push(json!({
            "name": name, "state": meta.as_ref().map_or("open", |m| m.state.as_str()), "tip": tip,
            "base": meta.as_ref().and_then(|m| m.base.clone()), "base_take": base_name, "ahead": ahead, "behind": behind,
            "updated_unix": updated, "current": current.as_deref() == Some(name.as_str()),
            "title": meta.as_ref().and_then(|m| m.title.clone()), "goal": meta.as_ref().and_then(|m| m.goal.clone()),
        }));
    }
    Ok(json!({ "ok": true, "current": current, "takes": rows }))
}

/// `mosio take switch NAME`: make `name` the current take and its tip the working tree. Uncommitted changes are never
/// lost silently: the default refuses and lists them.
pub fn take_switch(st: &Store, name: &str, dirty: Dirty, meta: &CommitMeta) -> Result<Value> {
    let dir = st.dir();
    let tip = tip_of(st, name)?;
    if st.current_head() == Head::Branch(name.to_string()) {
        return Ok(json!({ "ok": true, "take": name, "tip": tip, "switched": false, "tree": st.head_tree() }));
    }
    let snapshot = match dirty_lines(st)? {
        Some(lines) if dirty == Dirty::Refuse => {
            return Err(refuse_dirty(&lines, "pass --snapshot to commit them on the current take first, or --discard to drop them"));
        }
        Some(_) => dirty == Dirty::Snapshot,
        None => false,
    };
    let rev = st.load(&tip)?;
    let msg = format!("snapshot before switching to take {name}");
    let snap = st.restore_files(&rev.files, snapshot.then_some((msg.as_str(), meta)))?;
    refs::write_head_branch(dir, name)?;
    Ok(json!({ "ok": true, "take": name, "tip": tip, "switched": true, "tree": rev.token, "snapshot": snap }))
}

fn resolve_side(st: &Store, s: &str) -> Result<(Option<String>, String)> {
    let id = st.resolve(s)?;
    let name = refs::read_ref(st.dir(), "heads", s).map(|_| s.to_string());
    Ok((name, id))
}

/// `mosio take compare A B`: where the two diverged, and what differs. A and B are takes, tags or revisions.
pub fn take_compare(st: &Store, a: &str, b: &str) -> Result<Value> {
    let ((an, aid), (bn, bid)) = (resolve_side(st, a)?, resolve_side(st, b)?);
    let g = graph(st, &[&aid, &bid]);
    let bases = mergebase::merge_bases(&g, &aid, &bid);
    let (a_only, b_only) = mergebase::ahead_behind(&g, &aid, &bid);
    let merge = if aid == bid {
        "same"
    } else if mergebase::is_ancestor(&g, &aid, &bid) || mergebase::is_ancestor(&g, &bid, &aid) {
        "ff"
    } else if bases.is_empty() {
        "unrelated"
    } else {
        "merge"
    };
    let (la, lb) = (st.load(&aid)?, st.load(&bid)?);
    let d = revision::diff(st, &la, &lb);
    let cap = |v: &[String]| -> Vec<String> { v.iter().take(100).cloned().collect() };
    Ok(json!({
        "ok": true,
        "a": { "name": an, "tip": aid }, "b": { "name": bn, "tip": bid },
        "base": bases, "a_only": cap(&a_only), "b_only": cap(&b_only), "a_only_count": a_only.len(), "b_only_count": b_only.len(),
        "merge": merge, "diff": d,
    }))
}

/// `mosio take keep NAME [--into BASE]`: move BASE (default: the take NAME forked from, else `main`) up to NAME's tip.
/// A BASE that has not moved is fast-forwarded. A BASE that has moved on is merged with NAME (`mosio merge`'s rules):
/// the result is a revision with both tips as parents, or `E_MERGE_CONFLICT` and nothing is written. The other takes
/// are left alone.
pub fn take_keep(st: &Store, name: &str, into: Option<&str>, resolve: Vec<String>, meta: &CommitMeta) -> Result<Value> {
    let dir = st.dir();
    let tip = tip_of(st, name)?;
    let mut tm = refs::read_take(dir, name);
    let into =
        into.map(String::from).or_else(|| tm.as_ref().and_then(|m| m.base_take.clone())).unwrap_or_else(|| refs::DEFAULT_TAKE.to_string());
    ensure!(into != name, "E_TAKE_EXISTS: {name:?} cannot be kept into itself; pass --into with another take");
    let into_tip = tip_of(st, &into)?;
    let g = graph(st, &[&tip, &into_tip]);
    if !mergebase::is_ancestor(&g, &into_tip, &tip) {
        if mergebase::is_ancestor(&g, &tip, &into_tip) {
            // already part of BASE: nothing to move
            let moved = false;
            mark_kept(dir, &mut tm, name, &into)?;
            return Ok(json!({ "ok": true, "take": name, "kept_into": into, "tip": into_tip, "moved": moved, "merged": false }));
        }
        let r = crate::merge::keep_merge(st, name, &into, &tip, &into_tip, resolve, meta)?;
        mark_kept(dir, &mut tm, name, &into)?;
        return Ok(json!({ "ok": true, "take": name, "kept_into": into, "tip": r["revision"], "moved": true, "merged": true,
            "parents": r["parents"], "clean": r["clean"], "fallback": r["fallback"] }));
    }
    let moved = into_tip != tip;
    if moved {
        let on_into = st.current_head() == Head::Branch(into.clone());
        if on_into {
            if let Some(lines) = dirty_lines(st)? {
                return Err(refuse_dirty(&lines, "keep the take from another take"));
            }
            st.restore_files(&st.load(&tip)?.files, None)?;
        }
        refs::append_reflog(
            dir,
            &refs::branch_log_rel(&into),
            &ReflogEntry {
                old: Some(into_tip.clone()),
                new: tip.clone(),
                event: "take-keep".into(),
                author: meta.author.clone(),
                at: refs::now_secs(),
                msg: format!("keep take {name}"),
            },
        )?;
        refs::update_ref(dir, "heads", &into, Some(&into_tip), &tip)?;
    }
    mark_kept(dir, &mut tm, name, &into)?;
    Ok(json!({ "ok": true, "take": name, "kept_into": into, "tip": tip, "moved": moved, "merged": false }))
}

fn mark_kept(dir: &std::path::Path, tm: &mut Option<TakeMeta>, name: &str, into: &str) -> Result<()> {
    let m = tm.get_or_insert_with(|| TakeMeta {
        schema: TAKE_SCHEMA.into(),
        name: name.into(),
        title: None,
        goal: None,
        created_unix: refs::now_secs(),
        created_by: None,
        base: None,
        base_take: None,
        state: "open".into(),
        kept_into: None,
    });
    m.state = "kept".into();
    m.kept_into = Some(into.to_string());
    refs::write_take(dir, m)
}

/// `mosio take drop NAME`: remove the take's ref. Its record and reflog move aside (`takes/dropped/`,
/// `logs/dropped/`), and the reflog keeps its revisions alive until it expires. The current take cannot be dropped.
pub fn take_drop(st: &Store, name: &str) -> Result<Value> {
    let dir = st.dir();
    let tip = tip_of(st, name)?;
    ensure!(
        st.current_head() != Head::Branch(name.to_string()),
        "E_TAKE_CURRENT: {name} is the current take; switch to another one first (mosio take switch)"
    );
    let unix = refs::now_secs();
    refs::delete_ref(dir, "heads", name)?;
    if let Some(mut m) = refs::read_take(dir, name) {
        m.state = "dropped".into();
        refs::write_take(dir, &m)?;
    }
    refs::move_state(dir, &refs::take_rel(name), &format!(".mosio/takes/dropped/{name}-{unix}.json"))?;
    refs::move_state(dir, &refs::branch_log_rel(name), &format!(".mosio/logs/dropped/{name}-{unix}.jsonl"))?;
    Ok(
        json!({ "ok": true, "dropped": name, "tip": tip, "next": "the revisions stay in the store until `mosio gc --prune-revisions` and the reflog expiry" }),
    )
}

/// `mosio tag add NAME [REV]`: a name for an approved revision. Tags never move and keep their revision from gc.
pub fn tag_add(st: &Store, name: &str, rev: Option<&str>) -> Result<Value> {
    let dir = st.dir();
    refs::check_ref_name(name)?;
    ensure!(
        refs::read_ref(dir, "tags", name).is_none() && refs::read_ref(dir, "heads", name).is_none(),
        "E_TAG_EXISTS: there is already a tag or take named {name:?}; a tag is never moved (delete it first to reuse the name)"
    );
    let id = match rev {
        Some(r) => st.resolve(r)?,
        None => st.head().context("E_REVISION: the project has no revision yet")?,
    };
    st.load_record(&id)?;
    refs::update_ref(dir, "tags", name, None, &id)?;
    Ok(json!({ "ok": true, "tag": name, "revision": id }))
}

pub fn tag_list(st: &Store) -> Value {
    let tags: Vec<Value> = refs::list_refs(st.dir(), "tags").into_iter().map(|(n, r)| json!({ "name": n, "revision": r })).collect();
    json!({ "ok": true, "tags": tags })
}

pub fn tag_delete(st: &Store, name: &str) -> Result<Value> {
    let rev =
        refs::read_ref(st.dir(), "tags", name).with_context(|| format!("E_TAG_NOT_FOUND: there is no tag {name:?} (mosio tag list)"))?;
    refs::delete_ref(st.dir(), "tags", name)?;
    Ok(json!({ "ok": true, "deleted": name, "revision": rev }))
}

/// Indices of the entries an `undo` entry has already reverted: an undo pairs with the newest earlier entry that
/// moved the ref to the value the undo moved it away from.
fn undone(entries: &[ReflogEntry]) -> BTreeSet<usize> {
    let mut out = BTreeSet::new();
    for (j, e) in entries.iter().enumerate() {
        if e.event != "undo" {
            continue;
        }
        if let Some(k) =
            (0..j).rev().find(|k| entries[*k].new == e.old.clone().unwrap_or_default() && entries[*k].event != "undo" && !out.contains(k))
        {
            out.insert(k);
        }
    }
    out
}

/// The revision the next `undo` of `name` goes back to, and the reflog entry it reverts.
pub fn undo_target(st: &Store, name: &str) -> Result<(String, ReflogEntry)> {
    let tip = refs::read_ref(st.dir(), "heads", name).with_context(|| format!("E_UNDO_NOTHING: take {name:?} has no revision"))?;
    let entries = refs::effective(&refs::read_reflog(st.dir(), &refs::branch_log_rel(name)), Some(&tip));
    let done = undone(&entries);
    let i = (0..entries.len())
        .rev()
        .find(|i| entries[*i].new == tip && entries[*i].event != "undo" && !done.contains(i))
        .with_context(|| format!("E_UNDO_NOTHING: the reflog of {name} has no move to this revision to undo"))?;
    let old = entries[i].old.clone().with_context(|| format!("E_UNDO_NOTHING: {tip} is where {name} began; there is nothing before it"))?;
    st.load_record(&old).with_context(|| format!("E_UNDO_NOTHING: the revision {old} before it has no record any more"))?;
    Ok((old, entries[i].clone()))
}

/// `mosio undo [--take T]`: move the take back to where it was before its latest move (a commit, a rollback, a keep),
/// restoring the working tree for the current take. Repeating it steps further back; a move that was undone is not
/// undone again.
pub fn undo(st: &Store, take: Option<&str>, meta: &CommitMeta) -> Result<Value> {
    let dir = st.dir();
    let current = match st.current_head() {
        Head::Branch(n) => Some(n),
        _ => None,
    };
    let name = match (take, &current) {
        (Some(t), _) => t.to_string(),
        (None, Some(c)) => c.clone(),
        (None, None) => bail!("E_UNDO_NOTHING: HEAD is detached; pass --take NAME"),
    };
    refs::check_ref_name(&name)?;
    let (target, reverted) = undo_target(st, &name)?;
    let msg = format!("undo {} {}", reverted.event, reverted.new);
    let mut snapshot = None;
    if current.as_deref() == Some(name.as_str()) {
        let rev = st.load(&target)?;
        snapshot = st.restore_files(&rev.files, Some(("pre-undo snapshot", meta)))?;
        let cur = st.head();
        st.move_head(cur.as_deref(), &target, "undo", &msg, meta.author.as_ref())?;
    } else {
        let cur = refs::read_ref(dir, "heads", &name);
        refs::append_reflog(
            dir,
            &refs::branch_log_rel(&name),
            &ReflogEntry {
                old: cur.clone(),
                new: target.clone(),
                event: "undo".into(),
                author: meta.author.clone(),
                at: refs::now_secs(),
                msg,
            },
        )?;
        refs::update_ref(dir, "heads", &name, cur.as_deref(), &target)?;
    }
    Ok(json!({
        "ok": true, "take": name, "undone": reverted.event, "from": reverted.new, "to": target, "head": st.head(),
        "tree": st.head_tree(), "snapshot": snapshot,
    }))
}

/// `mosio reflog [REF] [-n N]`: the moves of a take, newest first. `n` is the number `NAME@{n}` resolves with.
pub fn reflog(st: &Store, name: Option<&str>, limit: Option<usize>) -> Result<Value> {
    let (shown, rel, tip) = match name {
        None | Some("HEAD") => (st.current_take(), refs::log_rel(&st.current_head()), st.head()),
        Some(n) => {
            refs::check_ref_name(n)?;
            (n.to_string(), refs::branch_log_rel(n), refs::read_ref(st.dir(), "heads", n))
        }
    };
    let all = refs::read_reflog(st.dir(), &rel);
    let entries = refs::effective(&all, tip.as_deref());
    let unapplied = all.len() - entries.len();
    let rows: Vec<Value> = entries
        .iter()
        .rev()
        .enumerate()
        .take(limit.unwrap_or(usize::MAX))
        .map(|(n, e)| json!({ "n": n, "old": e.old, "new": e.new, "event": e.event, "author": e.author, "at": e.at, "msg": e.msg }))
        .collect();
    Ok(json!({ "ok": true, "ref": shown, "tip": tip, "entries": rows, "unapplied": unapplied }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::revision::{Base, Revision};
    use std::path::{Path, PathBuf};

    fn project(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mosio-takes-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("scenes")).unwrap();
        std::fs::write(d.join("mosio.json"), "{\"mosio\":1}").unwrap();
        std::fs::write(d.join("scenes/a.html"), "<h1 data-mosio-id=\"a/t\">one</h1>").unwrap();
        d
    }

    fn g<T>(d: &Path, f: impl FnOnce(&Store) -> Result<T>) -> Result<T> {
        revision::guarded(d, &Base::default(), f)
    }

    fn write(d: &Path, text: &str) {
        std::fs::write(d.join("scenes/a.html"), format!("<h1 data-mosio-id=\"a/t\">{text}</h1>")).unwrap();
    }

    fn commit(d: &Path, text: &str) -> Revision {
        write(d, text);
        g(d, |st| Ok(st.commit(text)?.0)).unwrap()
    }

    fn page(d: &Path) -> String {
        std::fs::read_to_string(d.join("scenes/a.html")).unwrap()
    }

    fn err<T: std::fmt::Debug>(r: Result<T>) -> String {
        format!("{:#}", r.unwrap_err())
    }

    #[test]
    fn revision_id_ignores_message_time_prompt_model_and_take() {
        let (d1, d2) = (project("id1"), project("id2"));
        let m1 = CommitMeta { prompt: vec!["make it warmer".into()], model: Some("model-x".into()), ..Default::default() };
        let a = g(&d1, |st| Ok(st.commit_with("first words", &m1)?.0)).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let b = g(&d2, |st| Ok(st.commit("other words")?.0)).unwrap();
        assert_eq!(a.id, b.id, "same tree, same parents");
        assert_eq!(a.tree, b.tree);
        assert_ne!((a.message.as_str(), a.created_unix), (b.message.as_str(), b.created_unix));
        assert_eq!(a.prompt, vec!["make it warmer".to_string()]);
        assert_eq!(a.model.as_deref(), Some("model-x"));
        // the same files on another take: the id still does not depend on the take
        g(&d2, |st| take_new(st, "other", None, None, None, true, &CommitMeta::default())).unwrap();
        write(&d2, "two");
        let c = g(&d2, |st| Ok(st.commit("two")?.0)).unwrap();
        assert_eq!(c.take.as_deref(), Some("other"));
        assert_eq!(c.id, revision::revision_id(&c.tree, &c.parents));
        // and the record on disk has the v2 shape, without a file list
        let rec: Value = serde_json::from_slice(&std::fs::read(d2.join(format!(".mosio/revs/{}.json", c.id))).unwrap()).unwrap();
        assert_eq!(rec["schema"], "mosio.revision/2");
        assert!(rec.get("files").is_none() && rec["tree"].as_str().unwrap().len() == 64 && rec["tree_token"].as_str().unwrap().len() == 16);
        std::fs::remove_dir_all(d1).ok();
        std::fs::remove_dir_all(d2).ok();
    }

    #[test]
    fn two_takes_diverge_and_compare_and_keep_is_a_fast_forward() {
        let d = project("compare");
        let cm = CommitMeta::default();
        let base = commit(&d, "base");
        assert!(err(g(&d, |st| take_new(st, "Bad Name", None, None, None, false, &cm))).starts_with("E_REF_NAME"));
        let r = g(&d, |st| take_new(st, "warm", None, Some("Warmer"), Some("try a warm grade"), false, &cm)).unwrap();
        assert_eq!((r["tip"].as_str(), r["switched"].as_bool()), (Some(base.id.as_str()), Some(false)));
        assert!(err(g(&d, |st| take_new(st, "warm", None, None, None, false, &cm))).starts_with("E_TAKE_EXISTS"));
        // main moves on, the take moves on: they diverge
        let m1 = commit(&d, "main work");
        g(&d, |st| take_switch(st, "warm", Dirty::Refuse, &cm)).unwrap();
        assert_eq!(page(&d), "<h1 data-mosio-id=\"a/t\">base</h1>", "the take's tree is in the working tree");
        let w1 = commit(&d, "warm work");
        assert_eq!(st_head(&d), w1.id);
        let l = g(&d, take_list).unwrap();
        let warm = l["takes"].as_array().unwrap().iter().find(|t| t["name"] == "warm").unwrap().clone();
        assert_eq!((warm["ahead"].as_u64(), warm["behind"].as_u64(), warm["current"].as_bool()), (Some(1), Some(1), Some(true)));
        assert_eq!(warm["title"], "Warmer");
        let c = g(&d, |st| take_compare(st, "main", "warm")).unwrap();
        assert_eq!(c["base"], json!([base.id]));
        assert_eq!((c["a_only"].clone(), c["b_only"].clone()), (json!([m1.id]), json!([w1.id])));
        assert_eq!(c["merge"], "merge");
        let changes = c["diff"]["changes"].as_array().unwrap();
        assert!(changes.iter().any(|x| x["id"] == "a/t" && x["before"] == "main work" && x["after"] == "warm work"), "{c:#}");
        // diverged takes are merged when kept; both changed the same text, so it conflicts and nothing moves
        let e = err(g(&d, |st| take_keep(st, "warm", Some("main"), Vec::new(), &cm)));
        assert!(e.starts_with("E_MERGE_CONFLICT"), "{e}");
        assert_eq!(g(&d, |st| Ok(refs::read_ref(st.dir(), "heads", "main"))).unwrap().as_deref(), Some(m1.id.as_str()));
        // a take that is only ahead is kept by moving the base up to it
        g(&d, |st| take_new(st, "ahead", Some("main"), None, None, true, &cm)).unwrap();
        let a1 = commit(&d, "ahead work");
        g(&d, |st| take_switch(st, "main", Dirty::Refuse, &cm)).unwrap();
        let k = g(&d, |st| take_keep(st, "ahead", None, Vec::new(), &cm)).unwrap();
        assert_eq!((k["kept_into"].as_str(), k["moved"].as_bool()), (Some("main"), Some(true)));
        assert_eq!(st_head(&d), a1.id, "main is the current take, so its tip and the working tree moved");
        assert_eq!(page(&d), "<h1 data-mosio-id=\"a/t\">ahead work</h1>");
        assert_eq!(refs::read_take(&d, "ahead").unwrap().state, "kept");
        assert_eq!(g(&d, |st| take_compare(st, "main", "ahead")).unwrap()["merge"], "same");
        // drop: the current take cannot go, another can, and its name is free again
        assert!(err(g(&d, |st| take_drop(st, "main"))).starts_with("E_TAKE_CURRENT"));
        g(&d, |st| take_drop(st, "warm")).unwrap();
        assert!(err(g(&d, |st| take_switch(st, "warm", Dirty::Refuse, &cm))).starts_with("E_TAKE_NOT_FOUND"));
        assert!(d.join(".mosio/takes/dropped").is_dir() && d.join(".mosio/logs/dropped").is_dir());
        g(&d, |st| take_new(st, "warm", None, None, None, false, &cm)).unwrap();
        assert_eq!(crate::fsck::fsck(&d, false).unwrap()["ok"], true);
        std::fs::remove_dir_all(d).ok();
    }

    fn st_head(d: &Path) -> String {
        Store::open(d).unwrap().head().unwrap()
    }

    #[test]
    fn switching_refuses_uncommitted_changes_unless_told() {
        let d = project("switch");
        let cm = CommitMeta::default();
        let base = commit(&d, "base");
        g(&d, |st| take_new(st, "b", None, None, None, false, &cm)).unwrap();
        write(&d, "unsaved");
        std::fs::write(d.join("extra.txt"), "x").unwrap();
        let e = err(g(&d, |st| take_switch(st, "b", Dirty::Refuse, &cm)));
        assert!(e.starts_with("E_TAKE_DIRTY") && e.contains("M scenes/a.html") && e.contains("+ extra.txt"), "{e}");
        assert_eq!(page(&d), "<h1 data-mosio-id=\"a/t\">unsaved</h1>", "nothing was touched");
        // --snapshot commits it on the take being left
        let r = g(&d, |st| take_switch(st, "b", Dirty::Snapshot, &cm)).unwrap();
        let snap = r["snapshot"].as_str().unwrap().to_string();
        assert_eq!(page(&d), "<h1 data-mosio-id=\"a/t\">base</h1>");
        assert!(!d.join("extra.txt").exists());
        assert_eq!(refs::read_ref(&d, "heads", "main").as_deref(), Some(snap.as_str()));
        assert_eq!(st_head(&d), base.id, "now on b, which is still at base");
        // --discard drops it
        write(&d, "throwaway");
        g(&d, |st| take_switch(st, "main", Dirty::Discard, &cm)).unwrap();
        assert_eq!(page(&d), "<h1 data-mosio-id=\"a/t\">unsaved</h1>");
        assert_eq!(st_head(&d), snap);
        // a missing blob stops the switch before anything is written
        g(&d, |st| take_switch(st, "b", Dirty::Refuse, &cm)).unwrap();
        let missing = Store::open(&d).unwrap().load(&snap).unwrap().files["scenes/a.html"].clone();
        std::fs::remove_file(d.join(format!(".mosio/cache/cas/{}/{missing}", &missing[..2]))).unwrap();
        let e = err(g(&d, |st| take_switch(st, "main", Dirty::Refuse, &cm)));
        assert!(e.starts_with("E_RESTORE_BLOB_MISSING"), "{e}");
        assert_eq!(page(&d), "<h1 data-mosio-id=\"a/t\">base</h1>");
        assert_eq!(Store::open(&d).unwrap().current_take(), "b", "HEAD did not move");
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn undo_after_a_bad_rollback_restores_the_tree_and_steps_back_further() {
        let d = project("undo");
        let cm = CommitMeta::default();
        let a = commit(&d, "A");
        let b = commit(&d, "B");
        let c = commit(&d, "C");
        // a bad rollback to A, with unsaved work in the tree
        write(&d, "precious");
        let (r, snap) = g(&d, |st| st.rollback(&a.id, &cm)).unwrap();
        let snap = snap.unwrap();
        assert_eq!(page(&d), "<h1 data-mosio-id=\"a/t\">A</h1>");
        assert_eq!(st_head(&d), r.id);
        // the first undo reverts the rollback (back to the snapshot of the unsaved work) ...
        let u = g(&d, |st| undo(st, None, &cm)).unwrap();
        assert_eq!((u["undone"].as_str(), u["to"].as_str()), (Some("rollback"), Some(snap.as_str())));
        assert_eq!(page(&d), "<h1 data-mosio-id=\"a/t\">precious</h1>", "the working tree is back");
        assert_eq!(u["tree"], json!(revision::tree_token(&d).unwrap()));
        // ... the second reverts the snapshot: C as committed
        let u = g(&d, |st| undo(st, None, &cm)).unwrap();
        assert_eq!((u["undone"].as_str(), u["to"].as_str()), (Some("snapshot"), Some(c.id.as_str())));
        assert_eq!(page(&d), "<h1 data-mosio-id=\"a/t\">C</h1>");
        // then the commits go one by one; an undone move is not undone twice
        assert_eq!(g(&d, |st| undo(st, None, &cm)).unwrap()["to"], json!(b.id));
        assert_eq!(page(&d), "<h1 data-mosio-id=\"a/t\">B</h1>");
        assert_eq!(g(&d, |st| undo(st, None, &cm)).unwrap()["to"], json!(a.id));
        let e = err(g(&d, |st| undo(st, None, &cm)));
        assert!(e.starts_with("E_UNDO_NOTHING"), "{e}");
        assert_eq!(page(&d), "<h1 data-mosio-id=\"a/t\">A</h1>");
        // the reflog tells the story and selectors name its entries
        let st = Store::open(&d).unwrap();
        let rl = reflog(&st, None, Some(3)).unwrap();
        assert_eq!(rl["entries"][0]["event"], "undo");
        assert_eq!(st.resolve("main@{0}").unwrap(), a.id);
        assert_eq!(st.resolve("HEAD@{1}").unwrap(), b.id);
        assert!(st.resolve("main@{99}").unwrap_err().to_string().starts_with("E_REFLOG_SELECTOR"));
        assert!(st.resolve("main@{x}").unwrap_err().to_string().starts_with("E_REFLOG_SELECTOR"));
        assert_eq!(crate::fsck::fsck(&d, false).unwrap()["ok"], true);
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn tags_are_names_that_never_move() {
        let d = project("tags");
        let a = commit(&d, "A");
        let b = commit(&d, "B");
        g(&d, |st| tag_add(st, "approved", Some(&a.id))).unwrap();
        assert!(err(g(&d, |st| tag_add(st, "approved", Some(&b.id)))).starts_with("E_TAG_EXISTS"));
        assert!(err(g(&d, |st| tag_add(st, "main", None))).starts_with("E_TAG_EXISTS"), "a take of that name exists");
        assert!(err(g(&d, |st| tag_add(st, "Bad", None))).starts_with("E_REF_NAME"));
        let st = Store::open(&d).unwrap();
        assert_eq!(st.resolve("approved").unwrap(), a.id, "a tag is a revision name for rollback, show and diff");
        assert_eq!(st.resolve("main").unwrap(), b.id);
        assert_eq!(tag_list(&st)["tags"], json!([{ "name": "approved", "revision": a.id }]));
        g(&d, |st| st.rollback("approved", &CommitMeta::default())).unwrap();
        assert_eq!(page(&d), "<h1 data-mosio-id=\"a/t\">A</h1>");
        assert!(err(g(&d, |st| tag_delete(st, "nope"))).starts_with("E_TAG_NOT_FOUND"));
        g(&d, |st| tag_delete(st, "approved")).unwrap();
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn merge_bases_over_a_real_store() {
        let d = project("mb");
        let cm = CommitMeta::default();
        let a = commit(&d, "A");
        g(&d, |st| take_new(st, "x", None, None, None, true, &cm)).unwrap();
        let x1 = commit(&d, "X1");
        g(&d, |st| take_switch(st, "main", Dirty::Refuse, &cm)).unwrap();
        let m1 = commit(&d, "M1");
        let ids = |s: &Store, a: &str, b: &str| -> Vec<String> {
            let g = graph(s, &[a, b]);
            mergebase::merge_bases(&g, a, b)
        };
        let st = Store::open(&d).unwrap();
        assert_eq!(ids(&st, &x1.id, &m1.id), vec![a.id.clone()]);
        assert_eq!(ids(&st, &a.id, &m1.id), vec![a.id.clone()]);
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn a_v1_store_migrates_keeping_every_digest_and_resolving_old_ids() {
        use crate::revision::{ID_MAP, REVISION_SCHEMA_V1};
        let d = project("mig");
        // build history with the current engine, then rewrite it as a v1 store (flat `files`, v1 ids, log, bare HEAD)
        let revs = [commit(&d, "one"), commit(&d, "two"), commit(&d, "three")];
        let tip = revs[2].id.clone();
        let mut old_ids = Vec::new();
        let mut parent: Option<String> = None;
        let mut log = String::new();
        for r in &revs {
            let id = revision::revision_id_v1(&r.token, &parent.iter().cloned().collect::<Vec<_>>());
            let rec = json!({ "schema": REVISION_SCHEMA_V1, "id": id, "parents": parent.iter().collect::<Vec<_>>(), "tree": r.token,
                "message": r.message, "created_unix": r.created_unix, "files": r.files });
            std::fs::write(d.join(format!(".mosio/revs/{id}.json")), serde_json::to_vec(&rec).unwrap()).unwrap();
            log.push_str(&format!(
                "{}\n",
                json!({ "id": id, "parents": parent.iter().collect::<Vec<_>>(), "tree": r.token, "message": r.message,
                "created_unix": r.created_unix, "event": "commit", "head_before": parent })
            ));
            old_ids.push(id.clone());
            parent = Some(id);
        }
        for r in &revs {
            std::fs::remove_file(d.join(format!(".mosio/revs/{}.json", r.id))).unwrap();
        }
        std::fs::write(d.join(".mosio/log.jsonl"), log).unwrap();
        std::fs::write(d.join(".mosio/HEAD"), old_ids.last().unwrap()).unwrap();
        std::fs::remove_dir_all(d.join(".mosio/refs")).unwrap();
        std::fs::remove_dir_all(d.join(".mosio/logs")).unwrap();
        std::fs::write(d.join(".mosio/revs/FORMAT"), REVISION_SCHEMA_V1).unwrap();
        let digests: Vec<BTreeMap<String, String>> = revs.iter().map(|r| r.files.clone()).collect();

        let st = Store::open(&d).unwrap();
        assert_eq!(st.head().as_deref(), Some(tip.as_str()), "the same tree on the same parents gets the same v2 id");
        assert_eq!(std::fs::read_to_string(d.join(".mosio/HEAD")).unwrap(), "ref: refs/heads/main\n");
        for (i, old) in old_ids.iter().enumerate() {
            let by_old = st.load(old).unwrap();
            assert_eq!(by_old.id, revs[i].id, "the old id resolves to the migrated revision");
            assert_eq!(by_old.files, digests[i], "every digest is kept");
            assert_eq!(by_old.schema, "mosio.revision/2");
        }
        let map: BTreeMap<String, String> = serde_json::from_slice(&std::fs::read(d.join(ID_MAP)).unwrap()).unwrap();
        assert_eq!(map[&old_ids[1]], revs[1].id);
        st.check(&Base { tree: None, rev: Some(old_ids[2].clone()) }).unwrap();
        let log = st.log();
        assert_eq!(log.iter().map(|l| l["message"].as_str().unwrap()).collect::<Vec<_>>(), ["one", "two", "three"]);
        assert_eq!(
            log.iter().map(|l| l["id"].as_str().unwrap()).collect::<Vec<_>>(),
            revs.iter().map(|r| r.id.as_str()).collect::<Vec<_>>()
        );
        assert_eq!(st.status().unwrap()["dirty"], false);
        assert_eq!(crate::fsck::fsck(&d, false).unwrap()["ok"], true);
        // running it again changes nothing, and work continues on the migrated store
        revision::migrate_all(&d).unwrap();
        assert_eq!(st_head(&d), tip);
        commit(&d, "four");
        assert_eq!(Store::open(&d).unwrap().log().len(), 4);
        std::fs::remove_dir_all(d).ok();
    }
}
