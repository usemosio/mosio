//! Pending semantic ops and the diff between two revisions.

use super::*;

/// Note a semantic edit for the next revision's `ops` (informational). Call under the project lock.
pub fn note_op(dir: &Path, op: Value) -> Result<()> {
    let mut text = read_small(dir, PENDING_OPS, MAX_REVISION_BYTES).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    text.push_str(&serde_json::to_string(&op)?);
    text.push('\n');
    // informational and read back only to annotate the next revision: renamed into place, never fsynced, so a crash can at
    // worst drop the annotations of an edit whose revision is itself durable
    crate::safefs::Root::open(dir)?.write_atomic_volatile(Path::new(PENDING_OPS), text.as_bytes())
}

/// Semantic diff (by ID, not by line) between two revisions.
pub fn diff(store: &Store, a: &Revision, b: &Revision) -> Value {
    diff_with(&|d| store.blob_text(d), a, b)
}

/// [`diff`] over any source of blob text (the Hub reads its bare stores this way).
pub fn diff_with(blob_text: &dyn Fn(&str) -> Option<String>, a: &Revision, b: &Revision) -> Value {
    let mut changes = Vec::new();
    let keys: std::collections::BTreeSet<&String> = a.files.keys().chain(b.files.keys()).collect();
    for path in keys {
        let (x, y) = (a.files.get(path), b.files.get(path));
        if x == y {
            continue;
        }
        let is_text = path.ends_with(".html") || path.ends_with(".css") || path.ends_with(".json") || path.ends_with(".js");
        if !is_text || x.is_none() || y.is_none() {
            changes
                .push(json!({ "file": path, "kind": match (x, y) { (None, _) => "added", (_, None) => "removed", _ => "bytes_changed" } }));
            continue;
        }
        let (tx, ty) = (blob_text(x.unwrap()).unwrap_or_default(), blob_text(y.unwrap()).unwrap_or_default());
        if path.ends_with(".html") {
            let (fx, fy) = (crate::merge::html::facts(&tx), crate::merge::html::facts(&ty));
            let mut any = false;
            for id in fx.keys().chain(fy.keys().filter(|k| !fx.contains_key(*k))) {
                let (a, b) = (fx.get(id), fy.get(id));
                let fields = changed_fields(a, b);
                if fields.is_empty() {
                    continue;
                }
                any = true;
                changes.push(json!({
                    "file": path, "id": id, "kind": "element_changed", "before": a.map(describe), "after": b.map(describe), "fields": fields,
                }));
            }
            if !any {
                changes.push(json!({ "file": path, "kind": "code_or_style_changed" }));
            }
        } else if path.ends_with(".json") {
            let (vx, vy): (Value, Value) =
                (serde_json::from_str(&tx).unwrap_or(Value::Null), serde_json::from_str(&ty).unwrap_or(Value::Null));
            let mut ptrs = Vec::new();
            json_diff("", &vx, &vy, &mut ptrs);
            for (ptr, before, after) in ptrs {
                changes.push(json!({ "file": path, "pointer": ptr, "kind": "value_changed", "before": before, "after": after }));
            }
        } else {
            let lines: Vec<String> = ty.lines().filter(|l| !tx.lines().any(|o| o == *l)).map(|l| l.trim().to_string()).collect();
            changes.push(json!({ "file": path, "kind": "text_changed", "added_lines": lines }));
        }
    }
    json!({ "from": a.id, "to": b.id, "changes": changes })
}

pub(super) fn json_diff(ptr: &str, a: &Value, b: &Value, out: &mut Vec<(String, Value, Value)>) {
    if a == b {
        return;
    }
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for k in x.keys().chain(y.keys().filter(|k| !x.contains_key(*k))) {
                json_diff(&format!("{ptr}/{k}"), x.get(k).unwrap_or(&Value::Null), y.get(k).unwrap_or(&Value::Null), out);
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                json_diff(&format!("{ptr}/{i}"), p, q, out);
            }
        }
        _ => out.push((ptr.to_string(), a.clone(), b.clone())),
    }
}

/// An element as `diff` shows it: its own text, then its attributes and style in brackets.
pub(super) fn describe(f: &crate::merge::html::Facts) -> String {
    let mut attrs: Vec<String> = f.attrs.iter().map(|(k, v)| format!("{k}=\"{v}\"")).collect();
    if !f.style.is_empty() {
        attrs.push(format!("style=\"{}\"", f.style.iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join("; ")));
    }
    if attrs.is_empty() { f.text.clone() } else { format!("{} [{}]", f.text, attrs.join(" ")) }
}

/// The fields of an element that differ between two revisions: tag, text, `attr:NAME`, `style:PROP`, parent, order
/// (among the siblings both revisions have). An element that exists on one side only is `exists`.
pub(super) fn changed_fields(a: Option<&crate::merge::html::Facts>, b: Option<&crate::merge::html::Facts>) -> Vec<String> {
    let (Some(a), Some(b)) = (a, b) else { return vec!["exists".into()] };
    let mut out = Vec::new();
    if a.tag != b.tag {
        out.push("tag".to_string());
    }
    if a.text != b.text {
        out.push("text".into());
    }
    for (prefix, x, y) in [("attr", &a.attrs, &b.attrs), ("style", &a.style, &b.style)] {
        let keys: std::collections::BTreeSet<&String> = x.keys().chain(y.keys()).collect();
        out.extend(keys.into_iter().filter(|k| x.get(*k) != y.get(*k)).map(|k| format!("{prefix}:{k}")));
    }
    if a.parent != b.parent {
        out.push("parent".into());
    } else {
        let common: Vec<&String> = a.siblings.iter().filter(|s| b.siblings.contains(s)).collect();
        let rank = |sibs: &[String]| sibs.iter().filter(|s| common.contains(s)).position(|s| *s == a.id);
        if rank(&a.siblings) != rank(&b.siblings) {
            out.push("order".into());
        }
    }
    out
}
