//! `mosio edit P scene-move ID --index N` and `mosio edit P scene-retime ID --duration D`: reorder and retime the
//! HTML scenes of the scene program, so a timeline can let the owner drag scene blocks.
//!
//! The model is the format's own (docs/PROJECT-FORMAT.md): a scene has no absolute start. The program is the scenes in
//! array order, each starting where the previous one ends minus the transition between them, so a scene's start is
//! derived from the order and the durations before it. "Moving" a block is therefore a reorder (`scene-move`) and
//! "resizing" it is a duration change (`scene-retime`); everything after it ripples. Media clips and captions sit at
//! absolute frames on their own tracks; captions do not move, but audio clips ripple with the scene they start in (see
//! `ripple_audio`): `moved_clips` lists them and `unmoved_clips` the ones that span scenes and so stay put.
//!
//! Transition rule (a transition is an entry): a transition belongs to the scene it leads into. When a scene moves,
//! its entry transition travels with it and is re-attached to its new predecessor; each other scene keeps its entry
//! transition against whichever scene now precedes it. A scene that becomes the first has nothing to lead in from, so
//! its entry transition is dropped (reported as `dropped_transitions`); a scene whose predecessor changed to one it had no
//! transition with gets whatever entry transition it already had, or a hard cut. A retime never touches transitions;
//! the format's own limits apply (`E_TRANSITION_FRAMES`, `E_SCENE_FRAMES`) and a result the format refuses is not
//! written. Scene documents are not edited, so only the manifest changes; scene keys do not contain the scene's
//! position, so a pure reorder re-renders only the units whose transition seams changed (see `mosio plan`).
//!
//! The write is one transaction under the project lock (`revision::guarded`): verify the base, rewrite `mosio.json`
//! atomically, record the op and commit a revision. A base (`--base-tree` or `--base-rev`) is required, because an
//! index is only meaningful against the timeline the caller saw.

use crate::media::Rational;
use crate::notes;
use crate::project::{Project, Transition};
use crate::revision::{self, Base, CommitMeta};
use anyhow::{Result, anyhow, bail, ensure};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::Path;

/// Longest scene the op will write, in frames (a sanity bound; the manifest holds a `u32`).
pub const MAX_FRAMES: u32 = 1_000_000;

#[derive(Debug, Clone)]
pub enum Op {
    /// put the scene at zero-based position `index` of the new order
    Move { scene: String, index: usize },
    /// set the scene's length; `duration` is frames (`90`, `90f`) or seconds (`3s`, `1.5s`, `3/2s`)
    Retime { scene: String, duration: String },
    /// set or clear the scene's label (`title`) and/or `role`; `None` leaves a field as it is, `Some("")` clears it
    Meta { scene: String, title: Option<String>, role: Option<String> },
}

/// Where scene labels live: a namespaced block of `extensions` (format 1), so they are never part of a cache key and an
/// engine that does not know them ignores them. Shape: `{"schema": "mosio.scene-meta/1", "scenes": {ID: {"title", "role"}}}`.
pub const META_KEY: &str = "mosio.scenes";
pub const META_SCHEMA: &str = "mosio.scene-meta/1";
/// Longest title, in characters.
pub const MAX_TITLE_CHARS: usize = 80;
/// Longest role token, in bytes.
pub const MAX_ROLE_LEN: usize = 32;
/// Roles the tools suggest. Only the format of a role is validated; any other lowercase token is accepted.
pub const SUGGESTED_ROLES: [&str; 15] = [
    "intro", "question", "explain", "example", "step", "compare", "recap", "answer", "hook", "problem", "product", "proof", "price", "cta",
    "other",
];

/// A title as stored: trimmed, 1..=80 characters, no control characters.
pub fn check_title(t: &str) -> Result<String> {
    let t = t.trim();
    ensure!(!t.is_empty(), "E_SCENE_TITLE: the title is empty (pass an empty string to clear it)");
    ensure!(t.chars().count() <= MAX_TITLE_CHARS, "E_SCENE_TITLE: the title is longer than {MAX_TITLE_CHARS} characters");
    ensure!(!t.chars().any(char::is_control), "E_SCENE_TITLE: the title has a control character");
    Ok(t.to_string())
}

/// A role token: a lowercase letter, then lowercase letters, digits, `-` or `_`; at most 32 bytes.
pub fn check_role(r: &str) -> Result<String> {
    let ok = r.len() <= MAX_ROLE_LEN
        && r.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && r.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
    ensure!(
        ok,
        "E_SCENE_ROLE: '{r}' is not a role token (a lowercase letter, then lowercase letters, digits, '-' or '_'; at most {MAX_ROLE_LEN} characters; suggested: {})",
        SUGGESTED_ROLES.join(", ")
    );
    Ok(r.to_string())
}

/// `(title, role)` of a scene, if any is set. A malformed block reads as empty (it is tool data).
pub fn meta_of(p: &Project, scene: &str) -> (Option<String>, Option<String>) {
    let m = p.extensions.get(META_KEY).and_then(|b| b["scenes"].get(scene));
    // stored data is re-checked on read: a hand-edited value that would be refused on write is not reported
    let get = |k: &str, ok: fn(&str) -> bool| m.and_then(|m| m[k].as_str()).filter(|s| ok(s)).map(String::from);
    (get("title", |t| check_title(t).is_ok_and(|c| c == t)), get("role", |r| check_role(r).is_ok()))
}

/// A duration as whole frames at the project rate. Frames are an integer count; seconds are exact rationals
/// converted with the format's rule `floor(s * num / den + 1/2)`, so `1s` at 30000/1001 is 30 frames.
pub fn parse_duration(s: &str, fps: crate::project::Fps) -> Result<u32> {
    let t = s;
    let bad = || anyhow!("E_DURATION: '{s}' is not a duration (use frames such as 90 or 90f, or seconds such as 3s, 1.5s, 3/2s)");
    let frames = if let Some(sec) = t.strip_suffix('s') {
        // exactly the protocol's grammar: digits with one '.' or one '/', no sign, no spaces
        ensure!(!sec.is_empty() && sec.bytes().all(|b| b.is_ascii_digit() || b == b'.' || b == b'/'), "{}", bad());
        let secs = Rational::parse(sec).map_err(|_| bad())?;
        ensure!(secs.num >= 0, "E_DURATION: '{s}' is negative");
        secs.mul(Rational::new(fps.num as i128, fps.den as i128)).round()
    } else {
        let n = t.strip_suffix('f').unwrap_or(t);
        ensure!(!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()), "{}", bad());
        n.parse::<i64>().map_err(|_| bad())?
    };
    ensure!(frames >= 1, "E_DURATION: '{s}' is less than one frame at {fps} fps");
    ensure!(frames <= MAX_FRAMES as i64, "E_DURATION: '{s}' is more than {MAX_FRAMES} frames");
    Ok(frames as u32)
}

fn transition_json(t: &Transition) -> Value {
    json!({ "from": t.from, "to": t.to, "kind": t.kind, "frames": t.frames })
}

/// The scene program as a timeline needs it: one entry per scene, in order, with its derived start, its transitions
/// and what it may be asked to do. `min_frames` is the shortest the scene can be made (its transitions plus one frame).
pub fn layout(p: &Project) -> Vec<Value> {
    let n = p.scenes.len();
    let find = |a: usize, b: usize| p.transitions.iter().find(|t| t.from == p.scenes[a].id && t.to == p.scenes[b].id);
    let mut at = 0u64;
    let mut out = Vec::with_capacity(n);
    for (i, s) in p.scenes.iter().enumerate() {
        let t_in = if i > 0 { find(i - 1, i) } else { None };
        let t_out = if i + 1 < n { find(i, i + 1) } else { None };
        let (title, role) = meta_of(p, &s.id);
        out.push(json!({
            "id": s.id, "src": s.src, "index": i, "title": title, "role": role,
            "start": at, "frames": s.frames, "end": at + s.frames as u64,
            "transition_in": t_in.map(transition_json), "transition_out": t_out.map(transition_json),
            "min_frames": (t_in.map_or(0, |t| t.frames) as u64).saturating_add(t_out.map_or(0, |t| t.frames) as u64).saturating_add(1),
            "movable": n > 1, "retimable": true,
        }));
        // a project that already breaks the format (a transition longer than its scene) must not underflow here
        at += (s.frames as u64).saturating_sub(t_out.map_or(0, |t| t.frames) as u64);
    }
    out
}

/// Scene spans `(id, start, end)` in the program, derived like [`layout`] (a scene starts where the previous one ends
/// minus the transition between them).
pub(crate) fn spans(p: &Project) -> Vec<(String, u64, u64)> {
    layout(p)
        .iter()
        .map(|l| (l["id"].as_str().unwrap_or_default().to_string(), l["start"].as_u64().unwrap_or(0), l["end"].as_u64().unwrap_or(0)))
        .collect()
}

/// Ripple the audio clips of the media tracks with the scenes they sit in. `before` is [`spans`] taken before the edit
/// and the project already has the edited scenes. A clip that starts inside a scene (the later scene owns a transition
/// overlap) and ends within it moves by that scene's shift, keeping its offset; a clip that crosses a scene boundary
/// (music, a full-length voiceover) stays put and is reported with the reason. Clips starting outside every scene, or in
/// a scene that did not shift, are left alone silently. Returns `(moved_clips, unmoved_clips)`.
fn ripple_audio(p: &mut Project, before: &[(String, u64, u64)]) -> Result<(Vec<Value>, Vec<Value>)> {
    let after = spans(p);
    let (mut moved, mut unmoved) = (Vec::new(), Vec::new());
    for t in p.tracks.iter_mut().filter(|t| t.kind == "audio") {
        for c in &mut t.clips {
            let at = c.start as u64;
            let Some((id, s0, e0)) = before.iter().rev().find(|(_, s, e)| *s <= at && at < *e) else { continue };
            let Some((_, s1, _)) = after.iter().find(|(i, _, _)| i == id) else { continue };
            if s1 == s0 {
                continue;
            }
            if at + c.frames as u64 > *e0 {
                unmoved.push(json!({ "id": c.id, "track": t.id, "start": c.start, "scene": id,
                    "reason": "spans_scenes" }));
                continue;
            }
            let to = at - s0 + s1;
            c.start = u32::try_from(to).map_err(|_| anyhow!("E_SCENE_FRAMES: clip '{}' would start at frame {to}", c.id))?;
            moved.push(json!({ "id": c.id, "track": t.id, "scene": id, "from": at, "to": to }));
        }
    }
    Ok((moved, unmoved))
}

fn position(p: &Project, scene: &str) -> Result<usize> {
    p.scenes.iter().position(|s| s.id == scene).ok_or_else(|| {
        anyhow!("E_UNKNOWN_SCENE: no scene '{scene}' (scenes: {})", p.scenes.iter().map(|s| s.id.as_str()).collect::<Vec<_>>().join(", "))
    })
}

/// Apply one op in memory. `changed` in the summary says whether the manifest differs afterwards.
pub fn apply(p: &mut Project, op: &Op) -> Result<Value> {
    match op {
        Op::Move { scene, index } => {
            let from = position(p, scene)?;
            let n = p.scenes.len();
            ensure!(*index < n, "E_SCENE_INDEX: index {index} is outside 0..{n} (the project has {n} scenes)");
            if from == *index {
                return Ok(json!({ "op": "scene-move", "scene": scene, "index": [from, from], "changed": false }));
            }
            let before = spans(p);
            // entry transitions by the scene they lead into
            let mut entry: Vec<Transition> = std::mem::take(&mut p.transitions);
            let moved = p.scenes.remove(from);
            p.scenes.insert(*index, moved);
            let mut rebuilt = Vec::new();
            let mut retargeted = Vec::new();
            let mut kept: HashSet<usize> = HashSet::new();
            for i in 1..p.scenes.len() {
                if let Some(k) = entry.iter().position(|t| t.to == p.scenes[i].id) {
                    let mut t = entry[k].clone();
                    kept.insert(k);
                    if t.from != p.scenes[i - 1].id {
                        retargeted.push(json!({ "from": [t.from, p.scenes[i - 1].id], "to": t.to, "kind": t.kind, "frames": t.frames }));
                        t.from = p.scenes[i - 1].id.clone();
                    }
                    rebuilt.push(t);
                }
            }
            let dropped: Vec<Value> =
                entry.drain(..).enumerate().filter(|(k, _)| !kept.contains(k)).map(|(_, t)| transition_json(&t)).collect();
            p.transitions = rebuilt;
            let (moved_clips, unmoved_clips) = ripple_audio(p, &before)?;
            Ok(json!({ "op": "scene-move", "scene": scene, "index": [from, index], "changed": true,
                "retargeted_transitions": retargeted, "dropped_transitions": dropped,
                "moved_clips": moved_clips, "unmoved_clips": unmoved_clips }))
        }
        Op::Meta { scene, title, role } => {
            position(p, scene)?;
            ensure!(title.is_some() || role.is_some(), "E_ARGS: scene-meta needs --title and/or --role");
            let before = meta_of(p, scene);
            let mut now = before.clone();
            if let Some(t) = title {
                now.0 = if t.is_empty() { None } else { Some(check_title(t)?) };
            }
            if let Some(r) = role {
                now.1 = if r.is_empty() { None } else { Some(check_role(r)?) };
            }
            if now != before {
                // rebuild the block: known scenes only (entries of removed scenes are dropped), ours is the only writer
                let mut scenes = serde_json::Map::new();
                for s in &p.scenes {
                    let (t, r) = if s.id == *scene { now.clone() } else { meta_of(p, &s.id) };
                    let mut e = serde_json::Map::new();
                    if let Some(t) = t {
                        e.insert("title".into(), json!(t));
                    }
                    if let Some(r) = r {
                        e.insert("role".into(), json!(r));
                    }
                    if !e.is_empty() {
                        scenes.insert(s.id.clone(), Value::Object(e));
                    }
                }
                if scenes.is_empty() {
                    p.extensions.remove(META_KEY);
                } else {
                    p.extensions.insert(META_KEY.into(), json!({ "schema": META_SCHEMA, "scenes": scenes }));
                }
            }
            Ok(
                json!({ "op": "scene-meta", "scene": scene, "title": [before.0, now.0], "role": [before.1, now.1], "changed": now != before }),
            )
        }
        Op::Retime { scene, duration } => {
            let i = position(p, scene)?;
            let frames = parse_duration(duration, p.fps)?;
            let (old, old_total) = (p.scenes[i].frames, p.scene_program_frames());
            let before = spans(p);
            p.scenes[i].frames = frames;
            let (moved_clips, unmoved_clips) = ripple_audio(p, &before)?;
            Ok(json!({ "op": "scene-retime", "scene": scene, "frames": [old, frames],
                "program_frames": [old_total, p.scene_program_frames()], "changed": old != frames,
                "moved_clips": moved_clips, "unmoved_clips": unmoved_clips }))
        }
    }
}

/// Move the notes anchored to a scene with it (see `notes::reanchor`) and write the notes document when something
/// changed. `moved_notes` and `orphaned_notes` go into the summary. Returns the previous bytes of the notes file so a
/// failure later in the edit can put it back. A notes document that cannot be read does not block the edit; it is
/// reported as `notes_warning`.
fn reanchor_notes(dir: &Path, p: &Project, summary: &mut Value) -> Result<Option<Vec<u8>>> {
    summary["moved_notes"] = json!([]);
    summary["orphaned_notes"] = json!([]);
    let mut doc = match notes::load(dir) {
        Ok(d) => d,
        Err(e) => {
            summary["notes_warning"] = json!(format!("{e:#}"));
            return Ok(None);
        }
    };
    let before = doc.clone();
    let (moved, orphaned) = notes::reanchor(&mut doc, p, true);
    summary["orphaned_notes"] = json!(orphaned);
    summary["moved_notes"] = json!(moved);
    if doc == before {
        return Ok(None);
    }
    let path = dir.join(notes::NOTES_FILE);
    let old = std::fs::read(&path)?;
    let mut bytes = serde_json::to_vec_pretty(&doc)?;
    bytes.push(b'\n');
    revision::atomic_write(dir, &path, &bytes)?;
    Ok(Some(old))
}

fn restore_notes(dir: &Path, old: Option<Vec<u8>>) {
    if let Some(old) = old {
        revision::atomic_write(dir, &dir.join(notes::NOTES_FILE), &old).ok();
    }
}

/// Apply, validate and write `mosio.json` (not committed: [`run`] does that). A result the format refuses is an
/// error and the file is untouched. Only errors the edit introduced count, so a project that already had an
/// unrelated problem (an unrenderable fractional rate, say) can still be reordered.
pub fn edit(dir: &Path, op: &Op) -> Result<Value> {
    let mut p = Project::load_single(dir)?;
    let known: HashSet<(&str, String)> = p.check(dir, false).errors.into_iter().map(|e| (e.code, e.message)).collect();
    let mut summary = apply(&mut p, op)?;
    if summary["changed"] == false {
        return Ok(json!({ "ok": true, "edited": summary, "scenes": layout(&p), "total_frames": p.total_frames() }));
    }
    if let Some(e) = p.check(dir, false).errors.into_iter().find(|e| !known.contains(&(e.code, e.message.clone()))) {
        bail!("{}: scene edit rejected, the project would be invalid: {} (fix: {})", e.code, e.message, e.fix);
    }
    let notes = reanchor_notes(dir, &p, &mut summary)?;
    if let Err(e) = revision::atomic_write(dir, &dir.join("mosio.json"), p.to_manifest()?.as_bytes()) {
        restore_notes(dir, notes);
        return Err(e);
    }
    Ok(json!({ "ok": true, "edited": summary, "scenes": layout(&p), "total_frames": p.total_frames(),
        "next": "mosio plan (only the units whose inputs changed are re-rendered), then mosio render" }))
}

/// The whole operation: require a base, then under the project lock verify it, write and commit. The JSON is the CLI
/// result. If the commit fails, `mosio.json` is put back before the lock is released.
pub fn run(dir: &Path, op: &Op, base: &Base, meta: &CommitMeta) -> Result<Value> {
    ensure!(
        base.tree.is_some() || base.rev.is_some(),
        "E_BASE_REQUIRED: scene edits need --base-tree or --base-rev (an index is only meaningful against the timeline you read)"
    );
    revision::guarded(dir, base, |st| {
        let manifest = dir.join("mosio.json");
        let old = std::fs::read(&manifest)?;
        let old_notes = std::fs::read(dir.join(notes::NOTES_FILE)).ok();
        let mut v = edit(dir, op)?;
        if v["edited"]["changed"] == false {
            v["revision"] = Value::Null;
            v["tree"] = json!(revision::tree_token(dir)?);
            return Ok(v);
        }
        let mut note = v["edited"].clone();
        if let Some(a) = &meta.author {
            note["author"] = json!(a);
        }
        let message = match op {
            Op::Move { scene, index } => format!("scene-move {scene} to {index}"),
            Op::Retime { scene, duration } => format!("scene-retime {scene} to {duration}"),
            Op::Meta { scene, .. } => format!("scene-meta {scene}"),
        };
        // the pending-ops note belongs to this edit's revision; if the commit fails it must not leak into the next one
        let pending = std::fs::read(dir.join(revision::PENDING_OPS)).ok();
        let committed = revision::note_op(dir, note).and_then(|()| st.commit_with(&message, meta));
        match committed {
            Ok((rev, created)) => {
                v["revision"] = json!({ "id": rev.id, "created": created });
                v["tree"] = json!(revision::tree_token(dir)?);
                Ok(v)
            }
            Err(e) => {
                // best effort, under the lock: the commit error is the one the caller needs
                let restored = revision::atomic_write(dir, &manifest, &old);
                restore_notes(dir, old_notes);
                let ops = dir.join(revision::PENDING_OPS);
                match pending {
                    Some(p) => revision::atomic_write(dir, &ops, &p).ok(),
                    None => std::fs::remove_file(&ops).ok(),
                };
                match restored {
                    Ok(()) => Err(e),
                    Err(r) => Err(e.context(format!("and restoring mosio.json failed: {r:#}"))),
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Fps;

    const SCENES: &str = r#"{"mosio":1,"name":"t","width":64,"height":64,"fps":30,"seed":1,
        "scenes":[{"id":"a","src":"scenes/a.html","frames":30},{"id":"b","src":"scenes/b.html","frames":60},
                  {"id":"c","src":"scenes/c.html","frames":45},{"id":"d","src":"scenes/d.html","frames":30}],
        "transitions":[{"from":"a","to":"b","kind":"crossfade","frames":10},{"from":"b","to":"c","kind":"wipe-left","frames":15}]}"#;

    fn project(manifest: &str) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let d = std::env::temp_dir().join(format!("mosio-sceneedit-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("scenes")).unwrap();
        for s in ["a", "b", "c", "d"] {
            std::fs::write(d.join(format!("scenes/{s}.html")), format!("<html><body><h1 data-mosio-id=\"{s}/t\">{s}</h1></body></html>"))
                .unwrap();
        }
        std::fs::write(d.join("mosio.json"), manifest).unwrap();
        revision::guarded(&d, &Base::default(), |st| Ok(st.commit("init")?.0)).unwrap();
        d
    }

    fn order(p: &Project) -> String {
        p.scenes.iter().map(|s| s.id.as_str()).collect::<Vec<_>>().join("")
    }
    fn seams(p: &Project) -> Vec<String> {
        p.transitions.iter().map(|t| format!("{}>{}:{}:{}", t.from, t.to, t.kind, t.frames)).collect()
    }
    fn mv(scene: &str, index: usize) -> Op {
        Op::Move { scene: scene.into(), index }
    }
    fn base(d: &Path) -> Base {
        Base { tree: Some(revision::tree_token(d).unwrap()), rev: None }
    }

    #[test]
    fn titles_and_roles_are_format_checked_and_never_touch_scene_keys() {
        for ok in ["intro", "my-role_2", "x"] {
            assert!(check_role(ok).is_ok(), "{ok}");
        }
        for bad in ["", "Intro", "1x", "-x", "has space", &"x".repeat(33)] {
            assert!(check_role(bad).unwrap_err().to_string().starts_with("E_SCENE_ROLE"), "{bad}");
        }
        assert_eq!(check_title("  Pembuka ").unwrap(), "Pembuka");
        for bad in ["", "   ", "a\nb", &"x".repeat(81)] {
            assert!(check_title(bad).unwrap_err().to_string().starts_with("E_SCENE_TITLE"), "{bad:?}");
        }
        let mut p = Project::parse(SCENES).unwrap();
        let meta = |t: Option<&str>, r: Option<&str>| Op::Meta { scene: "b".into(), title: t.map(Into::into), role: r.map(Into::into) };
        assert_eq!(apply(&mut p, &meta(Some("Produk"), Some("product"))).unwrap()["changed"], true);
        assert_eq!(meta_of(&p, "b"), (Some("Produk".into()), Some("product".into())));
        assert_eq!(apply(&mut p, &meta(Some("Produk"), None)).unwrap()["changed"], false);
        assert!(apply(&mut p, &meta(None, None)).is_err());
        assert!(apply(&mut p, &Op::Meta { scene: "zz".into(), title: Some("x".into()), role: None }).is_err());
        assert_eq!(layout(&p)[1]["title"], "Produk");
        assert_eq!(layout(&p)[0]["role"], Value::Null);
        // clearing the last field removes the block: the manifest is the original again
        apply(&mut p, &meta(Some(""), Some(""))).unwrap();
        assert!(p.extensions.is_empty());
    }

    #[test]
    fn durations_are_frame_exact() {
        let f30 = Fps::int(30);
        let ntsc = Fps::new(30000, 1001).unwrap();
        for (s, fps, want) in [
            ("90", f30, 90),
            ("90f", f30, 90),
            ("3s", f30, 90),
            ("1.5s", f30, 45),
            ("3/2s", f30, 45),
            ("0.5s", Fps::int(24), 12),
            ("1s", ntsc, 30),
            ("10s", ntsc, 300),
            ("0.017s", f30, 1),
        ] {
            assert_eq!(parse_duration(s, fps).unwrap(), want, "{s} at {fps}");
        }
        for s in [
            "",
            "s",
            "-3s",
            "0",
            "0s",
            "0.01s",
            "1.5",
            "1.5f",
            "abc",
            "1e3",
            "99999999",
            "99999999s",
            "3/0s",
            "99999999999s",
            "NaNs",
            "infs",
            "+3s",
            "1 s",
            "3 / 2s",
            " 2s ",
            "1/2/3s",
            "1.2.3s",
            "1000001",
        ] {
            assert!(parse_duration(s, f30).unwrap_err().to_string().starts_with("E_DURATION"), "{s:?}");
        }
    }

    #[test]
    fn a_move_the_format_refuses_writes_nothing() {
        // b leads in from a with 20 frames; after the move it would lead in from c, which has only 15
        let d = project(
            &SCENES
                .replace(r#""frames":10}"#, r#""frames":20}"#)
                .replace(r#""frames":45}"#, r#""frames":15}"#)
                .replace(r#""frames":15}]"#, r#""frames":10}]"#),
        );
        let text = std::fs::read(d.join("mosio.json")).unwrap();
        let revs = revision::Store::open(&d).unwrap().log().len();
        let r = run(&d, &mv("b", 2), &base(&d), &CommitMeta::default());
        let e = r.unwrap_err();
        assert!(e.to_string().starts_with("E_TRANSITION_FRAMES"), "{e:#}");
        assert_eq!(std::fs::read(d.join("mosio.json")).unwrap(), text);
        assert_eq!(revision::Store::open(&d).unwrap().log().len(), revs, "no revision");
        assert!(!d.join(revision::PENDING_OPS).exists());
    }

    #[test]
    fn layout_survives_a_project_that_already_breaks_the_format() {
        let bad = SCENES.replace(r#""frames":30},{"id":"b""#, r#""frames":5},{"id":"b""#);
        let p = Project::parse(&bad).unwrap(); // a: 5 frames with a 10 frame transition
        let l = layout(&p);
        assert_eq!(l[1]["start"], 0, "saturates instead of wrapping");
        let d = project(&bad);
        assert!(edit(&d, &mv("a", 0)).is_ok(), "a no-op on a broken project reports it instead of panicking");
    }

    #[test]
    fn a_failed_commit_restores_the_manifest_and_leaves_no_stray_note() {
        let d = project(SCENES);
        let text = std::fs::read(d.join("mosio.json")).unwrap();
        // make the take's reflog unwritable: a directory where the file must go
        std::fs::remove_file(d.join(".mosio/logs/refs/heads/main.jsonl")).unwrap();
        std::fs::create_dir(d.join(".mosio/logs/refs/heads/main.jsonl")).unwrap();
        let e = run(&d, &mv("d", 0), &base(&d), &CommitMeta::default()).unwrap_err();
        assert!(e.downcast_ref::<revision::Conflict>().is_none(), "the commit failed, not the base: {e:#}");
        assert_eq!(std::fs::read(d.join("mosio.json")).unwrap(), text, "manifest put back");
        assert!(!d.join(revision::PENDING_OPS).exists(), "the failed edit's note does not wait for the next revision");
    }

    #[test]
    fn layout_derives_starts_and_limits() {
        let l = layout(&Project::parse(SCENES).unwrap());
        let starts: Vec<u64> = l.iter().map(|s| s["start"].as_u64().unwrap()).collect();
        assert_eq!(starts, [0, 20, 65, 110]); // b starts 10 early, c 15 after b would end, d at c.end
        assert_eq!(l[1]["transition_in"]["kind"], "crossfade");
        assert_eq!(l[1]["transition_out"]["kind"], "wipe-left");
        assert_eq!(l[1]["min_frames"], 26);
        assert_eq!(l[0]["transition_in"], Value::Null);
        assert_eq!(l[3]["end"], 140);
    }

    #[test]
    fn move_carries_entry_transitions_and_reports_drops() {
        // a-b-c-d with (a>b crossfade 10) and (b>c wipe 15)
        let mut p = Project::parse(SCENES).unwrap();
        let r = apply(&mut p, &mv("d", 0)).unwrap();
        assert_eq!(order(&p), "dabc");
        assert_eq!(seams(&p), ["a>b:crossfade:10", "b>c:wipe-left:15"], "unmoved pairs keep their seams");
        assert!(r["dropped_transitions"].as_array().unwrap().is_empty());

        let mut p = Project::parse(SCENES).unwrap();
        let r = apply(&mut p, &mv("b", 2)).unwrap(); // a c b d
        assert_eq!(order(&p), "acbd");
        // b keeps its entry transition (crossfade) against c; c keeps its entry (wipe) against a
        assert_eq!(seams(&p), ["a>c:wipe-left:15", "c>b:crossfade:10"]);
        assert_eq!(r["retargeted_transitions"].as_array().unwrap().len(), 2);

        let mut p = Project::parse(SCENES).unwrap();
        let r = apply(&mut p, &mv("c", 0)).unwrap(); // c a b d: c was entered by a wipe, which has nothing to lead in from
        assert_eq!(order(&p), "cabd");
        assert_eq!(seams(&p), ["a>b:crossfade:10"]);
        assert_eq!(r["dropped_transitions"][0]["to"], "c");

        let mut p = Project::parse(SCENES).unwrap();
        let r = apply(&mut p, &mv("b", 1)).unwrap();
        assert_eq!(r["changed"], false);
        assert_eq!(seams(&p), ["a>b:crossfade:10", "b>c:wipe-left:15"]);
        assert!(format!("{:#}", apply(&mut p, &mv("b", 4)).unwrap_err()).starts_with("E_SCENE_INDEX"));
        assert!(format!("{:#}", apply(&mut p, &mv("zz", 0)).unwrap_err()).starts_with("E_UNKNOWN_SCENE"));
    }

    const WITH_AUDIO: &str = r#"{"mosio":1,"name":"t","width":64,"height":64,"fps":30,"seed":1,
        "scenes":[{"id":"a","src":"scenes/a.html","frames":100},{"id":"chart","src":"scenes/b.html","frames":200},
                  {"id":"cta","src":"scenes/c.html","frames":100}],
        "tracks":[{"id":"sfx","kind":"audio","clips":[
            {"id":"whoosh-1","src":"w.wav","start":88,"frames":10},{"id":"whoosh-2","src":"w.wav","start":288,"frames":10}]},
          {"id":"vo","kind":"audio","clips":[{"id":"vo-all","src":"v.wav","start":0,"frames":400}]}]}"#;

    fn starts(p: &Project) -> Vec<(String, u32)> {
        p.tracks.iter().flat_map(|t| &t.clips).map(|c| (c.id.clone(), c.start)).collect()
    }

    #[test]
    fn move_ripples_audio_clips_with_their_scene() {
        let mut p = Project::parse(WITH_AUDIO).unwrap();
        let r = apply(&mut p, &mv("cta", 0)).unwrap(); // cta a chart: a +100, chart +100, cta -300
        assert_eq!(p.scenes.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["cta", "a", "chart"]);
        assert_eq!(starts(&p), [("whoosh-1".into(), 188), ("whoosh-2".into(), 388), ("vo-all".into(), 0)]);
        assert_eq!(r["moved_clips"][0]["from"], 88);
        assert_eq!(r["moved_clips"][0]["to"], 188);
        assert_eq!(r["unmoved_clips"][0]["id"], "vo-all");
        assert_eq!(r["unmoved_clips"][0]["reason"], "spans_scenes");
    }

    #[test]
    fn move_keeps_offset_for_a_clip_in_the_moved_scene() {
        let mut p = Project::parse(WITH_AUDIO).unwrap();
        p.tracks[0].clips.push(serde_json::from_str(r#"{"id":"hit","src":"w.wav","start":320,"frames":20}"#).unwrap());
        apply(&mut p, &mv("cta", 0)).unwrap();
        assert_eq!(starts(&p)[2], ("hit".into(), 20), "cta started at 300, hit sat 20 frames in");
    }

    #[test]
    fn retime_ripples_audio_in_later_scenes() {
        let mut p = Project::parse(WITH_AUDIO).unwrap();
        let r = apply(&mut p, &Op::Retime { scene: "a".into(), duration: "150".into() }).unwrap();
        assert_eq!(starts(&p), [("whoosh-1".into(), 88), ("whoosh-2".into(), 338), ("vo-all".into(), 0)]);
        assert_eq!(r["moved_clips"].as_array().unwrap().len(), 1);
        assert!(r["unmoved_clips"].as_array().unwrap().is_empty(), "the clip's scene did not shift");
    }

    fn note(id: &str, scene: &str, sf: u32, frame: u64, end: Option<u64>) -> Value {
        let e = end.map(|e| json!({ "end_frame": e, "end_time_s": e as f64 / 30.0 })).unwrap_or(json!({}));
        let mut time = json!({ "fps": { "num": 30, "den": 1 }, "frame": frame, "time_s": frame as f64 / 30.0 });
        time.as_object_mut().unwrap().extend(e.as_object().unwrap().clone());
        json!({ "id": id, "created": "2026-01-01T00:00:00Z", "updated": "2026-01-01T00:00:00Z",
            "author": { "kind": "human", "id": "t" }, "revision": { "id": null, "tree": "t" }, "time": time,
            "scene": { "id": scene, "frame": sf }, "text": "x", "replies": [], "status": "open" })
    }

    fn with_notes(manifest: &str, list: Vec<Value>) -> std::path::PathBuf {
        let d = project(manifest);
        std::fs::create_dir_all(d.join("review")).unwrap();
        std::fs::write(d.join(notes::NOTES_FILE), json!({ "schema": notes::SCHEMA, "notes": list }).to_string()).unwrap();
        revision::guarded(&d, &Base::default(), |st| Ok(st.commit("notes")?.0)).unwrap();
        d
    }

    fn frames(d: &Path) -> Vec<(String, u64, Option<u64>)> {
        notes::load(d).unwrap().notes.iter().map(|n| (n.id.clone(), n.time.frame, n.time.end_frame)).collect()
    }

    #[test]
    fn notes_follow_their_scene_on_move_and_retime() {
        // a(100) chart(200) cta(100); n1 in chart at scene frame 31, n2 spans 20 frames in cta, n3 in a
        let d = with_notes(
            WITH_AUDIO,
            vec![note("n1", "chart", 31, 131, None), note("n2", "cta", 5, 305, Some(325)), note("n3", "a", 7, 7, None)],
        );
        let r = run(&d, &mv("cta", 0), &base(&d), &CommitMeta::default()).unwrap();
        assert_eq!(frames(&d), [("n1".into(), 231, None), ("n2".into(), 5, Some(25)), ("n3".into(), 107, None)]);
        assert_eq!(r["edited"]["moved_notes"].as_array().unwrap().len(), 3);
        assert_eq!(r["edited"]["moved_notes"][0], json!({ "id": "n1", "scene": "chart", "from": 131, "to": 231 }));
        let n1 = &notes::load(&d).unwrap().notes[0];
        assert!((n1.time.time_s - 231.0 / 30.0).abs() < 1e-6);
        assert_eq!(n1.scene.as_ref().unwrap().frame, 31, "the scene-local anchor never changes");
        // a retime of the first scene shifts the rest; shortening cta clamps n2
        let r = run(&d, &Op::Retime { scene: "cta".into(), duration: "10".into() }, &base(&d), &CommitMeta::default()).unwrap();
        assert_eq!(frames(&d)[1], ("n2".into(), 5, Some(10)), "range cut at the scene end");
        let ids: Vec<&str> = r["edited"]["moved_notes"].as_array().unwrap().iter().filter_map(|m| m["id"].as_str()).collect();
        assert_eq!(ids, ["n1", "n3"], "n2 did not move, only its end");
        run(&d, &Op::Retime { scene: "cta".into(), duration: "3".into() }, &base(&d), &CommitMeta::default()).unwrap();
        assert_eq!(frames(&d)[1], ("n2".into(), 2, Some(3)), "a note past a shortened scene is pulled inside it");
    }

    #[test]
    fn stale_notes_are_fixed_on_read_and_removed_scenes_stay_absolute() {
        // the notes document says 131 but chart now starts at 100 + 100 (cta moved first): read recomputes
        let d = with_notes(WITH_AUDIO, vec![note("n1", "chart", 31, 131, None), note("n9", "gone", 4, 77, None)]);
        let mut p = Project::load_single(&d).unwrap();
        apply(&mut p, &mv("cta", 0)).unwrap();
        std::fs::write(d.join("mosio.json"), p.to_manifest().unwrap()).unwrap();
        let l = notes::list(&d, None, false).unwrap();
        let by = |id: &str| l["notes"].as_array().unwrap().iter().find(|n| n["id"] == id).unwrap().clone();
        assert_eq!((by("n1")["frame"].clone(), by("n1")["scene_frame"].clone()), (json!(231), json!(31)));
        assert_eq!(by("n9")["frame"], 77, "a removed scene leaves the note absolute");
        assert_eq!(notes::show(&d, "n1").unwrap()["note"]["time"]["frame"], 231);
        // and the edit reports the orphan
        let r = edit(&d, &Op::Retime { scene: "a".into(), duration: "150".into() }).unwrap();
        assert_eq!(r["edited"]["orphaned_notes"][0], json!({ "id": "n9", "scene": "gone" }));
        assert_eq!(frames(&d)[1].1, 77);
    }

    #[test]
    fn edit_writes_a_valid_manifest_and_keeps_frames() {
        let d = project(SCENES);
        let before = Project::load(&d).unwrap();
        let r = edit(&d, &mv("d", 1)).unwrap();
        let after = Project::load(&d).unwrap();
        assert_eq!(order(&after), "adbc");
        // a>b is no longer adjacent: b's entry (crossfade) now leads in from d
        assert_eq!(seams(&after), ["d>b:crossfade:10", "b>c:wipe-left:15"]);
        assert_eq!(r["total_frames"], after.total_frames());
        assert_eq!(after.scenes.iter().map(|s| s.frames).sum::<u32>(), before.scenes.iter().map(|s| s.frames).sum::<u32>());
        assert!(after.check(&d, false).errors.is_empty());
    }

    #[test]
    fn retime_validates_against_the_format() {
        let d = project(SCENES);
        let r = edit(&d, &Op::Retime { scene: "b".into(), duration: "2s".into() }).unwrap();
        assert_eq!(r["edited"]["frames"], json!([60, 60]));
        assert_eq!(r["edited"]["changed"], false);
        let r = edit(&d, &Op::Retime { scene: "b".into(), duration: "4s".into() }).unwrap();
        assert_eq!(r["edited"]["frames"], json!([60, 120]));
        assert_eq!(r["total_frames"], 30 + 120 + 45 + 30 - 25);
        assert_eq!(r["scenes"][2]["start"], 20 + 120 - 15);
        // b needs 10 + 15 + 1 frames; a shorter scene would break the format and is refused, untouched
        let text = std::fs::read(d.join("mosio.json")).unwrap();
        let e = edit(&d, &Op::Retime { scene: "b".into(), duration: "25".into() }).unwrap_err();
        assert!(e.to_string().starts_with("E_SCENE_FRAMES"), "{e:#}");
        let e = edit(&d, &Op::Retime { scene: "d".into(), duration: "0s".into() }).unwrap_err();
        assert!(e.to_string().starts_with("E_DURATION"), "{e:#}");
        // a is entered by nothing but leads into b with a 10 frame transition: it cannot be shorter than that
        let e = edit(&d, &Op::Retime { scene: "a".into(), duration: "9".into() }).unwrap_err();
        assert!(e.to_string().starts_with("E_TRANSITION_FRAMES"), "{e:#}");
        assert_eq!(std::fs::read(d.join("mosio.json")).unwrap(), text, "a refused edit leaves the file untouched");
    }

    #[test]
    fn fractional_fps_projects_can_still_be_edited() {
        let d = project(&SCENES.replace("\"fps\":30", "\"fps\":\"30000/1001\""));
        let r = edit(&d, &Op::Retime { scene: "d".into(), duration: "2s".into() }).unwrap();
        assert_eq!(r["edited"]["frames"], json!([30, 60]));
    }

    #[test]
    fn run_requires_a_base_records_a_revision_and_detects_staleness() {
        let d = project(SCENES);
        let meta = CommitMeta::default();
        let e = run(&d, &mv("d", 0), &Base::default(), &meta).unwrap_err();
        assert!(e.to_string().starts_with("E_BASE_REQUIRED"), "{e:#}");

        let stale = base(&d);
        let r = run(&d, &mv("d", 0), &stale, &meta).unwrap();
        assert_eq!(r["revision"]["created"], true);
        assert_eq!(order(&Project::load(&d).unwrap()), "dabc");
        assert_eq!(r["tree"], json!(revision::tree_token(&d).unwrap()));
        let st = revision::Store::open(&d).unwrap();
        let rev = st.load(r["revision"]["id"].as_str().unwrap()).unwrap();
        assert_eq!(rev.ops[0]["op"], "scene-move");
        assert_eq!(rev.ops[0]["index"], json!([3, 0]));

        // the same base again is now stale: a conflict, and nothing changes
        let before = std::fs::read(d.join("mosio.json")).unwrap();
        let e = run(&d, &mv("a", 3), &stale, &meta).unwrap_err();
        assert!(e.downcast_ref::<revision::Conflict>().is_some(), "{e:#}");
        assert_eq!(std::fs::read(d.join("mosio.json")).unwrap(), before);

        // a no-op neither writes nor commits
        let r = run(&d, &mv("d", 0), &base(&d), &meta).unwrap();
        assert_eq!(r["revision"], Value::Null);
    }
}
