//! Three-way merge of JSON by position: objects key by key, arrays of objects by their `id`, everything else as one
//! value. The path of a value is a JSON pointer in which an array element with an id is named `[id=<id>]`, so the same
//! element has the same path on every side however the array was reordered.

use super::seq::{self, Chunk};
use super::{Choice, Ctx};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

fn esc(k: &str) -> String {
    k.replace('~', "~0").replace('/', "~1")
}

/// Ids of an array whose elements are all objects with a distinct string `id`.
fn ids_of(v: &Value) -> Option<Vec<String>> {
    let a = v.as_array()?;
    let mut ids = Vec::new();
    for x in a {
        let id = x.as_object()?.get("id")?.as_str()?.to_string();
        if ids.contains(&id) {
            return None;
        }
        ids.push(id);
    }
    Some(ids)
}

fn element<'a>(v: Option<&'a Value>, id: &str) -> Option<&'a Value> {
    v?.as_array()?.iter().find(|x| x.get("id").and_then(Value::as_str) == Some(id))
}

enum R {
    Val(Option<Value>),
    Conflict,
}

fn kind(b: Option<&Value>, o: Option<&Value>, t: Option<&Value>) -> &'static str {
    if b.is_none() {
        "add_add"
    } else if o.is_none() || t.is_none() {
        "delete_edit"
    } else {
        "edit_edit"
    }
}

fn mv(ctx: &mut Ctx, file: &str, path: &str, b: Option<&Value>, o: Option<&Value>, t: Option<&Value>) -> R {
    if o == t {
        if o != b {
            ctx.clean(file, path, "value", "both");
        }
        return R::Val(o.cloned());
    }
    if b == o {
        ctx.clean(file, path, "value", "theirs");
        return R::Val(t.cloned());
    }
    if b == t {
        ctx.clean(file, path, "value", "ours");
        return R::Val(o.cloned());
    }
    // both changed, differently
    if let (Some(Value::Object(po)), Some(Value::Object(pt))) = (o, t)
        && b.is_none_or(Value::is_object)
    {
        let empty = Map::new();
        let pb = b.and_then(Value::as_object).unwrap_or(&empty);
        let keys: BTreeSet<&String> = pb.keys().chain(po.keys()).chain(pt.keys()).collect();
        let mut out = Map::new();
        let mut bad = false;
        for k in keys {
            match mv(ctx, file, &format!("{path}/{}", esc(k)), pb.get(k), po.get(k), pt.get(k)) {
                R::Val(Some(v)) => {
                    out.insert(k.clone(), v);
                }
                R::Val(None) => {}
                R::Conflict => bad = true,
            }
        }
        return if bad { R::Conflict } else { R::Val(Some(Value::Object(out))) };
    }
    if let (Some(co), Some(ct)) = (o, t) {
        let empty = json!([]);
        let bb = b.unwrap_or(&empty);
        if let (Some(ib), Some(io), Some(it)) = (ids_of(bb), ids_of(co), ids_of(ct)) {
            return merge_array(ctx, file, path, (b, bb), (o, co), (t, ct), (ib, io, it));
        }
    }
    match ctx.decide(file, path, "value") {
        Some(Choice::Ours) => R::Val(o.cloned()),
        Some(Choice::Theirs) => R::Val(t.cloned()),
        Some(Choice::Value(v)) => R::Val(Some(v)),
        None => {
            ctx.conflict(
                kind(b, o, t),
                file,
                path,
                "value",
                b.cloned().unwrap_or(Value::Null),
                o.cloned().unwrap_or(Value::Null),
                t.cloned().unwrap_or(Value::Null),
                false,
            );
            R::Conflict
        }
    }
}

type Ids = (Vec<String>, Vec<String>, Vec<String>);
type Pair<'a> = (Option<&'a Value>, &'a Value);

fn merge_array(ctx: &mut Ctx, file: &str, path: &str, b: Pair, o: Pair, t: Pair, ids: (Vec<String>, Vec<String>, Vec<String>)) -> R {
    let (ib, io, it) = ids;
    let mut order: Vec<String> = Vec::new();
    let mut bad = false;
    let chunks = seq::merge3(&ib, &io, &it);
    let mut conflicts: Vec<Ids> = Vec::new();
    let mut slots: Vec<Result<Vec<String>, usize>> = Vec::new();
    for c in chunks {
        match c {
            Chunk::Clean(v) => slots.push(Ok(v)),
            Chunk::Conflict { base, ours, theirs } => {
                conflicts.push((base, ours, theirs));
                slots.push(Err(conflicts.len() - 1));
            }
        }
    }
    let decision = if conflicts.is_empty() { None } else { ctx.decide(file, path, "order") };
    if !conflicts.is_empty() && decision.is_none() {
        let join = |f: fn(&Ids) -> &Vec<String>| json!(conflicts.iter().flat_map(|c| f(c).clone()).collect::<Vec<_>>());
        ctx.conflict("edit_edit", file, path, "order", join(|c| &c.0), join(|c| &c.1), join(|c| &c.2), false);
        bad = true;
    }
    for s in slots {
        match s {
            Ok(v) => order.extend(v),
            Err(i) => match &decision {
                Some(Choice::Theirs) => order.extend(conflicts[i].2.clone()),
                _ => order.extend(conflicts[i].1.clone()),
            },
        }
    }
    let all: BTreeSet<&String> = ib.iter().chain(&io).chain(&it).collect();
    let mut out: Vec<(String, Value)> = Vec::new();
    let mut resolved: Vec<(String, Option<Value>)> = Vec::new();
    for id in all {
        let p = format!("{path}/[id={id}]");
        match mv(ctx, file, &p, element(b.0, id), element(Some(o.1), id), element(Some(t.1), id)) {
            R::Val(v) => resolved.push((id.clone(), v)),
            R::Conflict => bad = true,
        }
    }
    if bad {
        return R::Conflict;
    }
    for (id, v) in &resolved {
        if v.is_some() && !order.contains(id) {
            order.push(id.clone());
        }
    }
    for id in &order {
        if let Some((_, Some(v))) = resolved.iter().find(|(i, _)| i == id) {
            out.push((id.clone(), v.clone()));
        }
    }
    R::Val(Some(Value::Array(out.into_iter().map(|(_, v)| v).collect())))
}

/// Merge three JSON texts. `None` when one of them does not parse (then the file is merged by lines).
pub fn merge(ctx: &mut Ctx, file: &str, b: &str, o: &str, t: &str) -> Option<Option<String>> {
    let (vb, vo, vt): (Value, Value, Value) = (serde_json::from_str(b).ok()?, serde_json::from_str(o).ok()?, serde_json::from_str(t).ok()?);
    match mv(ctx, file, "", Some(&vb), Some(&vo), Some(&vt)) {
        R::Conflict => Some(None),
        R::Val(v) => {
            let v = v.unwrap_or(Value::Null);
            let mut s =
                if o.trim_start().contains('\n') { serde_json::to_string_pretty(&v).ok()? } else { serde_json::to_string(&v).ok()? };
            if o.ends_with('\n') {
                s.push('\n');
            }
            Some(Some(s))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(b: &str, o: &str, t: &str) -> (Option<String>, Ctx) {
        let mut ctx = Ctx::new(Vec::new());
        let r = merge(&mut ctx, "mosio.json", b, o, t);
        (r.flatten(), ctx)
    }

    #[test]
    fn keys_and_array_elements_with_ids_merge_independently() {
        let b = r#"{"name":"a","fps":30,"scenes":[{"id":"s1","frames":60},{"id":"s2","frames":90}]}"#;
        let o = r#"{"name":"b","fps":30,"scenes":[{"id":"s1","frames":75},{"id":"s2","frames":90}]}"#;
        let t = r#"{"name":"a","fps":30,"scenes":[{"id":"s2","frames":90,"x":1},{"id":"s1","frames":60},{"id":"s3","frames":10}]}"#;
        let (m, ctx) = run(b, o, t);
        assert!(ctx.conflicts.is_empty(), "{:?}", ctx.conflicts);
        let v: Value = serde_json::from_str(&m.unwrap()).unwrap();
        assert_eq!(v["name"], "b");
        let ids: Vec<&str> = v["scenes"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["s2", "s1", "s3"]);
        assert_eq!(v["scenes"][1]["frames"], 75);
        assert_eq!(v["scenes"][0]["x"], 1);
    }

    #[test]
    fn the_same_value_changed_two_ways_conflicts_with_its_path() {
        let (m, ctx) = run(r#"{"a":{"b":1}}"#, r#"{"a":{"b":2}}"#, r#"{"a":{"b":3}}"#);
        assert!(m.is_none());
        let c = &ctx.conflicts[0];
        assert_eq!((c.kind, c.id.as_str(), c.field.as_str()), ("edit_edit", "/a/b", "value"));
        assert_eq!((c.base.clone(), c.ours.clone(), c.theirs.clone()), (json!(1), json!(2), json!(3)));
    }

    #[test]
    fn arrays_without_ids_are_one_value() {
        let (m, ctx) = run(r#"{"l":[1,2]}"#, r#"{"l":[1,2,3]}"#, r#"{"l":[0,1,2]}"#);
        assert!(m.is_none());
        assert_eq!(ctx.conflicts[0].id, "/l");
    }
}
