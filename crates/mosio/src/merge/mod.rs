//! Element-level three-way merge of two revisions (`mosio merge`, `take keep` of a diverged take, an agent proposal
//! made on a base that has since moved).
//!
//! The merge is pure: it takes three file maps (base, ours, theirs) and produces the merged map or the list of
//! conflicts, and writes nothing. Per path, a one-sided or identical change takes the change; when both sides changed a
//! file it is merged by what the file is: a scene (`.html`) per element (see `html`), a `.json` file per value (see
//! `jsonm`), any other text file per line, and anything else (media, fonts, models) is a `binary` conflict. A file that
//! cannot be keyed falls back to a line merge and is flagged `fallback: true`; its result must still be well-formed (and
//! the project must still pass `mosio check`) or it becomes a `parse` conflict. Conflict markers are never written.
//!
//! Resolutions (`--resolve FILE#ID.FIELD=ours|theirs|<json>`) answer conflicts by their key. A decision that matches
//! no conflict is an error, so a typo never passes silently.

pub mod html;
pub mod jsonm;
pub mod seq;

use crate::mergebase;
use crate::refs;
use crate::revision::{CommitMeta, Revision, Store};
use anyhow::{Context, Result, bail};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// A text file bigger than this is merged as a binary one.
const MAX_TEXT_BYTES: u64 = 8 * 1024 * 1024;
/// Merge bases merged into a virtual base, at most this deep (criss-cross histories); then a conflict.
pub const MAX_VIRTUAL_DEPTH: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Ours,
    Theirs,
}

#[derive(Clone, Debug)]
pub enum Choice {
    Ours,
    Theirs,
    Value(Value),
}

impl Choice {
    pub fn side(&self) -> Option<Side> {
        match self {
            Choice::Ours => Some(Side::Ours),
            Choice::Theirs => Some(Side::Theirs),
            Choice::Value(_) => None,
        }
    }
}

/// How a scalar merge came out.
pub enum Pick {
    Ours,
    Theirs,
    Val(Option<String>),
}

/// One conflict, as `mosio merge` prints it.
#[derive(Debug, Clone, Serialize)]
pub struct Conflict {
    /// edit_edit | delete_edit | add_add | move_edit | binary | parse
    pub kind: &'static str,
    pub file: String,
    /// the element's `data-mosio-id`, the JSON path, or "" for the file as a whole
    pub id: String,
    /// text | order | parent | exists | element | tag | attr:NAME | style:PROP | value | file | structure
    pub field: String,
    pub base: Value,
    pub ours: Value,
    pub theirs: Value,
    /// the file was merged by lines because it cannot be keyed (or this is the unkeyed part of a scene)
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub fallback: bool,
    /// the `--resolve` key that answers this conflict
    pub key: String,
}

pub type Key = (String, String, String);

pub struct Ctx {
    res: BTreeMap<Key, Choice>,
    used: BTreeSet<Key>,
    bad: Vec<String>,
    /// answer every conflict with "ours" (merging merge bases into a virtual base)
    auto_ours: bool,
    pub conflicts: Vec<Conflict>,
    pub clean: Vec<Value>,
    pub fallback_files: BTreeSet<String>,
    parse_errors: Vec<String>,
}

fn valid_field(s: &str) -> bool {
    ["text", "order", "parent", "exists", "element", "file", "value", "tag"].contains(&s)
        || s.starts_with("attr:")
        || s.starts_with("style:")
}

/// `FILE#ID.FIELD=ours|theirs|<json>`
pub fn parse_resolution(spec: &str) -> Result<(Key, Choice)> {
    let bad = |why: &str| anyhow::anyhow!("E_MERGE_RESOLVE: --resolve {spec:?}: {why} (expected FILE#ID.FIELD=ours|theirs|<json>)");
    let (key, val) = spec.split_once('=').ok_or_else(|| bad("no `=`"))?;
    let (file, rest) = key.split_once('#').ok_or_else(|| bad("no `#`"))?;
    let (id, field) = rest
        .rmatch_indices('.')
        .map(|(i, _)| (&rest[..i], &rest[i + 1..]))
        .find(|(_, f)| valid_field(f))
        .ok_or_else(|| bad("no field (text, order, parent, exists, element, tag, attr:NAME, style:PROP, value, file)"))?;
    let choice = match val {
        "ours" => Choice::Ours,
        "theirs" => Choice::Theirs,
        v => Choice::Value(serde_json::from_str(v).map_err(|e| bad(&format!("the value is neither ours, theirs nor JSON ({e})")))?),
    };
    Ok(((file.to_string(), id.to_string(), field.to_string()), choice))
}

impl Ctx {
    /// `resolutions` that do not parse are reported by [`Ctx::finish`].
    pub fn new(resolutions: Vec<String>) -> Ctx {
        let mut res = BTreeMap::new();
        let mut parse_errors = Vec::new();
        for r in resolutions {
            match parse_resolution(&r) {
                Ok((k, c)) => {
                    res.insert(k, c);
                }
                Err(e) => parse_errors.push(format!("{e:#}")),
            }
        }
        Ctx {
            res,
            used: BTreeSet::new(),
            bad: Vec::new(),
            auto_ours: false,
            conflicts: Vec::new(),
            clean: Vec::new(),
            fallback_files: BTreeSet::new(),
            parse_errors,
        }
    }

    fn virtual_base() -> Ctx {
        let mut c = Ctx::new(Vec::new());
        c.auto_ours = true;
        c
    }

    pub fn decide(&mut self, file: &str, id: &str, field: &str) -> Option<Choice> {
        if self.auto_ours {
            return Some(Choice::Ours);
        }
        let k = (file.to_string(), id.to_string(), field.to_string());
        let c = self.res.get(&k).cloned()?;
        self.used.insert(k);
        Some(c)
    }

    pub fn bad_resolution(&mut self, file: &str, id: &str, field: &str, why: &str) {
        self.bad.push(format!("E_MERGE_RESOLVE: {file}#{id}.{field}: {why}"));
    }

    #[expect(clippy::too_many_arguments, reason = "the conflict record has these fields")]
    pub fn conflict(
        &mut self,
        kind: &'static str,
        file: &str,
        id: &str,
        field: &str,
        base: Value,
        ours: Value,
        theirs: Value,
        fallback: bool,
    ) {
        self.conflicts.push(Conflict {
            kind,
            file: file.into(),
            id: id.into(),
            field: field.into(),
            base,
            ours,
            theirs,
            fallback,
            key: format!("{file}#{id}.{field}"),
        });
    }

    pub fn clean(&mut self, file: &str, id: &str, field: &str, from: &str) {
        self.clean.push(json!({ "file": file, "id": id, "field": field, "from": from }));
    }

    /// One value changed on one or both sides.
    pub fn scalar(&mut self, file: &str, id: &str, field: &str, b: Option<&String>, o: Option<&String>, t: Option<&String>) -> Pick {
        if o == t {
            if o != b {
                self.clean(file, id, field, "both");
            }
            return Pick::Ours;
        }
        if b == o {
            self.clean(file, id, field, "theirs");
            return Pick::Theirs;
        }
        if b == t {
            self.clean(file, id, field, "ours");
            return Pick::Ours;
        }
        match self.decide(file, id, field) {
            Some(Choice::Ours) => Pick::Ours,
            Some(Choice::Theirs) => Pick::Theirs,
            Some(Choice::Value(Value::String(s))) => Pick::Val(Some(s)),
            Some(Choice::Value(Value::Null)) => Pick::Val(None),
            Some(Choice::Value(_)) => {
                self.bad_resolution(file, id, field, "a value here is a JSON string, or null to remove it");
                Pick::Ours
            }
            None => {
                let kind = if b.is_none() {
                    "add_add"
                } else if o.is_none() || t.is_none() {
                    "delete_edit"
                } else {
                    "edit_edit"
                };
                let v = |x: Option<&String>| x.map_or(Value::Null, |s| json!(s));
                self.conflict(kind, file, id, field, v(b), v(o), v(t), false);
                Pick::Ours
            }
        }
    }

    /// Errors for resolutions that do not parse, were not valid for their conflict, or answered nothing.
    pub fn finish(&self) -> Result<()> {
        let mut errs: Vec<String> = self.parse_errors.clone();
        errs.extend(self.bad.iter().cloned());
        for k in self.res.keys().filter(|k| !self.used.contains(*k)) {
            errs.push(format!("E_MERGE_RESOLVE: {}#{}.{} answers no conflict (see `mosio merge --dry-run`)", k.0, k.1, k.2));
        }
        match errs.first() {
            Some(first) if errs.len() == 1 => bail!("{first}"),
            Some(first) => bail!("{first} (and {} more resolution problem(s))", errs.len() - 1),
            None => Ok(()),
        }
    }
}

// ---------------------------------------------------------------- files

/// A file of a merge: stored in the blob store, or made by an earlier merge and held in memory.
#[derive(Clone)]
pub struct Entry {
    pub digest: String,
    pub bytes: Option<Arc<Vec<u8>>>,
}

impl Entry {
    pub fn stored(digest: &str) -> Entry {
        Entry { digest: digest.to_string(), bytes: None }
    }
    pub fn mem(bytes: Vec<u8>) -> Entry {
        Entry { digest: blake3::hash(&bytes).to_hex().to_string(), bytes: Some(Arc::new(bytes)) }
    }
}

pub type Files = BTreeMap<String, Entry>;

/// The bytes of an entry when they are at most `limit`; `None` when bigger (or unreadable).
pub type Load<'a> = &'a dyn Fn(&Entry, u64) -> Option<Arc<Vec<u8>>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Html,
    Json,
    Lines,
}

fn kind_of(path: &str) -> Option<Kind> {
    let ext = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase())?;
    Some(match ext.as_str() {
        "html" | "htm" => Kind::Html,
        "json" => Kind::Json,
        "css" | "js" | "mjs" | "txt" | "md" | "svg" | "glsl" | "vert" | "frag" | "yaml" | "yml" | "toml" | "csv" | "vtt" | "srt"
        | "ass" | "xml" => Kind::Lines,
        _ => return None,
    })
}

fn text_of(load: Load, e: Option<&Entry>) -> Option<Option<String>> {
    match e {
        None => Some(None),
        Some(e) => Some(Some(String::from_utf8(load(e, MAX_TEXT_BYTES)?.to_vec()).ok()?)),
    }
}

fn file_json(e: Option<&Entry>, load: Load) -> Value {
    match e {
        None => Value::Null,
        Some(e) => json!({ "digest": e.digest, "bytes": load(e, MAX_TEXT_BYTES).map(|b| b.len()) }),
    }
}

/// Merge one path. `None` = the file does not exist in the result.
fn merge_path(ctx: &mut Ctx, load: Load, path: &str, b: Option<&Entry>, o: Option<&Entry>, t: Option<&Entry>) -> Option<Entry> {
    let same = |x: Option<&Entry>, y: Option<&Entry>| x.map(|e| &e.digest) == y.map(|e| &e.digest);
    if same(o, t) {
        return o.cloned();
    }
    if same(b, o) {
        if t.is_some() || b.is_some() {
            ctx.clean(path, "", "file", "theirs");
        }
        return t.cloned();
    }
    if same(b, t) {
        ctx.clean(path, "", "file", "ours");
        return o.cloned();
    }
    // both sides changed the file, differently
    let whole = |ctx: &mut Ctx, kind: &'static str, field: &str, fallback: bool| -> Option<Entry> {
        match ctx.decide(path, "", field) {
            Some(Choice::Ours) => o.cloned(),
            Some(Choice::Theirs) => t.cloned(),
            Some(Choice::Value(_)) => {
                ctx.bad_resolution(path, "", field, "a whole file takes ours or theirs");
                o.cloned()
            }
            None => {
                ctx.conflict(kind, path, "", field, file_json(b, load), file_json(o, load), file_json(t, load), fallback);
                o.cloned()
            }
        }
    };
    if b.is_some() && (o.is_none() || t.is_none()) {
        return whole(ctx, "delete_edit", "file", false);
    }
    let kind = kind_of(path);
    let texts = (|| Some((text_of(load, b)?, text_of(load, o)?, text_of(load, t)?)))();
    let (Some(kind), Some((Some(tb), Some(to), Some(tt)))) = (kind, texts) else {
        let k = if kind.is_some() && b.is_none() { "add_add" } else { "binary" };
        return whole(ctx, k, "file", false);
    };
    let before = ctx.conflicts.len();
    let mut merged: Option<String> = None;
    let mut lines_used = false;
    match kind {
        Kind::Html => match html::merge(ctx, path, &tb, &to, &tt) {
            html::Merged::Text { text, fallback } => {
                if fallback {
                    ctx.fallback_files.insert(path.to_string());
                }
                html::log_units(ctx, path, &tb, &to, &tt);
                merged = Some(text);
            }
            html::Merged::Conflicts => {}
            html::Merged::Lines => lines_used = true,
        },
        Kind::Json => match jsonm::merge(ctx, path, &tb, &to, &tt) {
            Some(Some(s)) => merged = Some(s),
            Some(None) => {}
            None => lines_used = true,
        },
        Kind::Lines => lines_used = true,
    }
    if lines_used {
        ctx.fallback_files.insert(path.to_string());
        merged = merge_lines(ctx, path, &tb, &to, &tt);
    }
    if ctx.conflicts.len() > before {
        return o.cloned();
    }
    let text = merged?;
    // the result must still be what the file is
    let broken = match kind {
        Kind::Html => {
            let n = html::issues(&text);
            (n > html::issues(&to).max(html::issues(&tt)))
                .then(|| format!("{n} markup problem(s) (an end tag nothing opened, or an element left open)"))
        }
        Kind::Json => (serde_json::from_str::<Value>(&text).is_err()
            && serde_json::from_str::<Value>(&to).is_ok()
            && serde_json::from_str::<Value>(&tt).is_ok())
        .then(|| "the merged text is not JSON".to_string()),
        Kind::Lines => None,
    };
    if let Some(why) = broken {
        ctx.conflict("parse", path, "", "file", Value::Null, json!(why), Value::Null, lines_used);
        return o.cloned();
    }
    Some(Entry::mem(text.into_bytes()))
}

fn merge_lines(ctx: &mut Ctx, path: &str, b: &str, o: &str, t: &str) -> Option<String> {
    let chunks = seq::merge3(&seq::lines(b), &seq::lines(o), &seq::lines(t));
    let any = chunks.iter().any(|c| matches!(c, seq::Chunk::Conflict { .. }));
    let decision = if any { ctx.decide(path, "", "text") } else { None };
    if any && decision.is_none() {
        let mut parts = (Vec::new(), Vec::new(), Vec::new());
        for c in &chunks {
            if let seq::Chunk::Conflict { base, ours, theirs } = c {
                parts.0.push(base.concat());
                parts.1.push(ours.concat());
                parts.2.push(theirs.concat());
            }
        }
        ctx.conflict(
            "edit_edit",
            path,
            "",
            "text",
            json!(parts.0.join("\n…\n")),
            json!(parts.1.join("\n…\n")),
            json!(parts.2.join("\n…\n")),
            true,
        );
        return None;
    }
    let mut out = String::new();
    let n_conflicts = chunks.iter().filter(|c| matches!(c, seq::Chunk::Conflict { .. })).count();
    for c in chunks {
        match c {
            seq::Chunk::Clean(v) => out.extend(v),
            seq::Chunk::Conflict { ours, theirs, .. } => match &decision {
                Some(Choice::Theirs) => out.extend(theirs),
                Some(Choice::Value(Value::String(s))) if n_conflicts == 1 => out.push_str(s),
                Some(Choice::Value(_)) => {
                    ctx.bad_resolution(path, "", "text", "a line conflict with one hunk takes a JSON string; otherwise use ours or theirs");
                    out.extend(ours);
                }
                _ => out.extend(ours),
            },
        }
    }
    Some(out)
}

/// Merge three file maps. The result has every path that exists after the merge.
pub fn merge_trees(ctx: &mut Ctx, load: Load, base: &Files, ours: &Files, theirs: &Files) -> Files {
    let paths: BTreeSet<&String> = base.keys().chain(ours.keys()).chain(theirs.keys()).collect();
    let mut out = Files::new();
    for p in paths {
        if let Some(e) = merge_path(ctx, load, p, base.get(p), ours.get(p), theirs.get(p)) {
            out.insert(p.clone(), e);
        }
    }
    out
}

// ---------------------------------------------------------------- revisions

/// What `mosio merge` stops with when conflicts remain: nothing was written.
#[derive(Debug)]
pub struct MergeConflict(pub Value);

impl std::fmt::Display for MergeConflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let n = self.0["conflicts"].as_array().map_or(0, Vec::len);
        write!(f, "E_MERGE_CONFLICT: {n} conflict(s) between {} and {}; nothing was written", self.0["ours"], self.0["theirs"])
    }
}

impl std::error::Error for MergeConflict {}

pub enum Plan {
    UpToDate,
    FastForward,
    Merged { files: Files, conflicts: Vec<Conflict>, clean: Vec<Value>, fallback: Vec<String> },
}

fn files_of(st: &Store, id: &str) -> Result<Files> {
    Ok(st.load(id)?.files.iter().map(|(p, d)| (p.clone(), Entry::stored(d))).collect())
}

fn loader(st: &Store) -> impl Fn(&Entry, u64) -> Option<Arc<Vec<u8>>> + '_ {
    move |e, limit| match &e.bytes {
        Some(b) => (b.len() as u64 <= limit).then(|| b.clone()),
        None => {
            // through the store API: a blob may be zstd-compressed or chunked, so never read its file directly
            let blobs = st.cache().blobs();
            if blobs.size(&e.digest).ok()? > limit {
                return None;
            }
            blobs.get(&e.digest).ok().map(Arc::new)
        }
    }
}

/// The tree both sides are merged against: the one merge base, or for several (a criss-cross history) the bases merged
/// into a virtual base first, at most `MAX_VIRTUAL_DEPTH` deep.
fn base_files(st: &Store, g: &BTreeMap<String, Vec<String>>, a: &str, b: &str, depth: usize, load: Load) -> Result<Files> {
    let bases = mergebase::merge_bases(g, a, b);
    match bases.len() {
        0 => bail!("E_MERGE_UNRELATED: {a} and {b} have no common ancestor, so there is nothing to merge against"),
        1 => files_of(st, &bases[0]),
        _ if depth >= MAX_VIRTUAL_DEPTH => Err(MergeConflict(json!({
            "ok": false, "ours": a, "theirs": b, "base": bases, "clean": [],
            "conflicts": [{ "kind": "parse", "file": "", "id": "", "field": "base", "base": null, "ours": null, "theirs": null, "key": "#.base",
                "why": format!("the histories cross more than {MAX_VIRTUAL_DEPTH} times; merge one of the takes into the other in steps") }],
        }))
        .into()),
        _ => {
            let mut acc = files_of(st, &bases[0])?;
            for next in &bases[1..] {
                let mut base = base_files(st, g, &bases[0], next, depth + 1, load)?;
                // a virtual base is only a starting point: where its bases disagree the first one wins
                let mut ctx = Ctx::virtual_base();
                let theirs = files_of(st, next)?;
                acc = merge_trees(&mut ctx, load, &std::mem::take(&mut base), &acc, &theirs);
            }
            Ok(acc)
        }
    }
}

/// Compare what `mosio check` reports for a merged tree with what it reports for ours: only errors that are new count.
fn new_check_errors(files: &Files, ours: &Files, load: Load) -> Vec<String> {
    fn errors(files: &Files, load: Load) -> Option<BTreeSet<String>> {
        let dir = tempfile::tempdir().ok()?;
        for (p, e) in files {
            if kind_of(p).is_none() || p.contains("..") || p.starts_with('/') {
                continue;
            }
            let b = load(e, 2 * 1024 * 1024)?;
            let dst = dir.path().join(p);
            std::fs::create_dir_all(dst.parent()?).ok()?;
            std::fs::write(dst, b.as_slice()).ok()?;
        }
        let proj = crate::project::Project::load(dir.path()).ok()?;
        Some(proj.check(dir.path(), false).errors.iter().map(|i| format!("{}: {}", i.code, i.message)).collect())
    }
    let (Some(now), Some(before)) = (errors(files, load), errors(ours, load)) else { return Vec::new() };
    now.difference(&before).cloned().collect()
}

pub fn plan(st: &Store, ours: &str, theirs: &str, resolutions: Vec<String>) -> Result<Plan> {
    let g = mergebase::closure(&[ours, theirs], &|id| st.load_record(id).map(|r| r.parents).unwrap_or_default());
    if mergebase::is_ancestor(&g, theirs, ours) {
        return Ok(Plan::UpToDate);
    }
    if mergebase::is_ancestor(&g, ours, theirs) {
        return Ok(Plan::FastForward);
    }
    let load = loader(st);
    let base = base_files(st, &g, ours, theirs, 0, &load)?;
    let (fo, ft) = (files_of(st, ours)?, files_of(st, theirs)?);
    let mut ctx = Ctx::new(resolutions);
    let files = merge_trees(&mut ctx, &load, &base, &fo, &ft);
    if ctx.conflicts.is_empty() && !ctx.fallback_files.is_empty() {
        for e in new_check_errors(&files, &fo, &load) {
            ctx.conflict("parse", "", "", "file", Value::Null, json!(e), Value::Null, true);
        }
    }
    ctx.finish()?;
    ctx.conflicts.sort_by(|a, b| (&a.file, &a.id, &a.field).cmp(&(&b.file, &b.id, &b.field)));
    Ok(Plan::Merged { files, conflicts: ctx.conflicts, clean: ctx.clean, fallback: ctx.fallback_files.into_iter().collect() })
}

/// The outcome of [`merge_file`]: the merged bytes (`None`: deleted), or the conflicts and the clean entries.
pub type FileMerge = std::result::Result<Option<Vec<u8>>, (Vec<Conflict>, Vec<Value>)>;

/// Merge three byte strings of one file (an agent proposal's file against the project's current one). `Ok(Err)`:
/// the conflicts. Missing sides are `None`.
pub fn merge_file(path: &str, b: Option<Vec<u8>>, o: Option<Vec<u8>>, t: Option<Vec<u8>>, resolutions: Vec<String>) -> Result<FileMerge> {
    let load = |e: &Entry, limit: u64| e.bytes.clone().filter(|b| b.len() as u64 <= limit);
    let mut ctx = Ctx::new(resolutions);
    let (eb, eo, et) = (b.map(Entry::mem), o.map(Entry::mem), t.map(Entry::mem));
    let r = merge_path(&mut ctx, &load, path, eb.as_ref(), eo.as_ref(), et.as_ref());
    ctx.finish()?;
    if ctx.conflicts.is_empty() { Ok(Ok(r.and_then(|e| e.bytes).map(|b| b.to_vec()))) } else { Ok(Err((ctx.conflicts, ctx.clean))) }
}

fn report(ours: &str, theirs: &str, base: &[String], conflicts: &[Conflict], clean: &[Value], fallback: &[String]) -> Value {
    json!({ "ours": ours, "theirs": theirs, "base": base, "conflicts": conflicts, "clean": clean, "fallback": fallback })
}

fn put_all(st: &Store, files: &Files) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for (p, e) in files {
        if let Some(b) = &e.bytes {
            st.cache().put_bytes(b)?;
        }
        out.insert(p.clone(), e.digest.clone());
    }
    Ok(out)
}

/// `mosio merge TARGET [--dry-run] [--resolve ...]`: merge `target` into the current take. Runs under the project lock.
pub fn merge_into_current(
    st: &Store,
    target: &str,
    dry_run: bool,
    resolutions: Vec<String>,
    message: Option<&str>,
    meta: &CommitMeta,
) -> Result<Value> {
    let ours = st.head().context("E_MERGE_NO_REVISION: the project has no revision yet; commit first (mosio commit)")?;
    let theirs = st.resolve(target)?;
    let current = st.current_take();
    let g = mergebase::closure(&[&ours, &theirs], &|id| st.load_record(id).map(|r| r.parents).unwrap_or_default());
    let bases = mergebase::merge_bases(&g, &ours, &theirs);
    let p = plan(st, &ours, &theirs, resolutions.clone())?;
    let head = |v: Value, merge: &str| {
        let mut v = v;
        v["ok"] = json!(true);
        v["merge"] = json!(merge);
        v["dry_run"] = json!(dry_run);
        v["take"] = json!(current);
        v
    };
    let dirty = || -> Result<()> {
        match crate::takes::dirty_lines(st)? {
            Some(lines) => Err(crate::takes::refuse_dirty(&lines, "pass --dry-run to only look at the merge")),
            None => Ok(()),
        }
    };
    match p {
        Plan::UpToDate => Ok(head(report(&ours, &theirs, &bases, &[], &[], &[]), "up_to_date")),
        Plan::FastForward => {
            if dry_run {
                return Ok(head(report(&ours, &theirs, &bases, &[], &[], &[]), "fast_forward"));
            }
            dirty()?;
            st.restore_files(&st.load(&theirs)?.files, None)?;
            st.move_head(Some(&ours), &theirs, "merge", &format!("fast-forward to {target}"), meta.author.as_ref())?;
            let mut v = head(report(&ours, &theirs, &bases, &[], &[], &[]), "fast_forward");
            v["revision"] = json!(theirs);
            v["tree"] = json!(st.head_tree());
            Ok(v)
        }
        Plan::Merged { files, conflicts, clean, fallback } => {
            let mut v = report(&ours, &theirs, &bases, &conflicts, &clean, &fallback);
            if !conflicts.is_empty() {
                if dry_run {
                    return Ok(head(v, "conflict"));
                }
                v["ok"] = json!(false);
                return Err(MergeConflict(v).into());
            }
            if dry_run {
                return Ok(head(v, "clean"));
            }
            dirty()?;
            let msg = message.map(String::from).unwrap_or_else(|| format!("merge {target} into {current}"));
            let digests = put_all(st, &files)?;
            let merge_meta = json!({ "base": bases, "resolved": resolutions, "fallback": fallback });
            let rev = st.write_merge_revision(&digests, &[ours.clone(), theirs], &msg, meta, merge_meta)?;
            st.restore_files(&digests, None)?;
            st.move_head(Some(&ours), &rev.id, "merge", &msg, meta.author.as_ref())?;
            v = head(v, "clean");
            v["revision"] = json!(rev.id);
            v["parents"] = json!(rev.parents);
            v["tree"] = json!(rev.token);
            v["files"] = json!(rev.files.len());
            Ok(v)
        }
    }
}

/// `take keep` of a take that diverged from `into`: merge `tip` into `into`. Returns the new tip of `into`, or the
/// conflicts. The working tree is updated when `into` is the current take. Runs under the project lock.
pub fn keep_merge(
    st: &Store,
    name: &str,
    into: &str,
    tip: &str,
    into_tip: &str,
    resolutions: Vec<String>,
    meta: &CommitMeta,
) -> Result<Value> {
    let p = plan(st, into_tip, tip, resolutions.clone())?;
    let Plan::Merged { files, conflicts, clean, fallback } = p else { bail!("E_INTERNAL: take keep merged a take that is not diverged") };
    let g = mergebase::closure(&[into_tip, tip], &|id| st.load_record(id).map(|r| r.parents).unwrap_or_default());
    let bases = mergebase::merge_bases(&g, into_tip, tip);
    if !conflicts.is_empty() {
        let mut v = report(into_tip, tip, &bases, &conflicts, &clean, &fallback);
        v["ok"] = json!(false);
        return Err(MergeConflict(v).into());
    }
    let on_into = st.current_head() == refs::Head::Branch(into.to_string());
    if on_into && let Some(lines) = crate::takes::dirty_lines(st)? {
        return Err(crate::takes::refuse_dirty(&lines, "keep the take from another take"));
    }
    let msg = format!("merge take {name} into {into}");
    let digests = put_all(st, &files)?;
    let merge_meta = json!({ "base": bases, "resolved": resolutions, "fallback": fallback });
    let rev: Revision = st.write_merge_revision(&digests, &[into_tip.to_string(), tip.to_string()], &msg, meta, merge_meta)?;
    if on_into {
        st.restore_files(&digests, None)?;
    }
    refs::append_reflog(
        st.dir(),
        &refs::branch_log_rel(into),
        &refs::ReflogEntry {
            old: Some(into_tip.to_string()),
            new: rev.id.clone(),
            event: "take-keep".into(),
            author: meta.author.clone(),
            at: refs::now_secs(),
            msg,
        },
    )?;
    refs::update_ref(st.dir(), "heads", into, Some(into_tip), &rev.id)?;
    Ok(json!({ "revision": rev.id, "parents": rev.parents, "clean": clean, "fallback": fallback }))
}
