use super::*;

// ---- review links -------------------------------------------------------------------------------------------------

/// The key under which a note made from a review-link comment keeps where it came from: `{comment, render, source}`.
pub const REVIEW_KEY: &str = "review";

pub(super) fn review_comment_id(n: &Note) -> Option<&str> {
    n.extra.get(REVIEW_KEY).and_then(|r| r["comment"].as_str())
}

/// A comment id as the Hub makes it (`c` and hex): the only thing that is stored on a note to find it again.
pub(super) fn valid_comment_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Turn the comments of a render on a Hub (from `GET /api/v1/renders/{id}/comments`) into review notes of the project,
/// recorded as one revision: one human note per comment, authored by the commenter's name, at the rendered revision
/// (`revision`, which the project must have), on the comment's frame. A comment already imported (its id is kept on
/// the note, `extra.review.comment`) is not added again, so running it twice adds nothing and records nothing. A comment
/// that cannot be a note (a frame past the video, text that holds a credential, the project at 500 notes) is listed in
/// `skipped` and does not stop the others. The scene is filled in when HEAD is the rendered revision; for an older
/// revision the note is time-only (its frame is still exact).
pub fn import_review(project: &Path, base: &Base, meta: &CommitMeta, render: &str, doc_in: &Value) -> Result<Value> {
    let revision = doc_in["job"]["revision"].as_str().unwrap_or("").to_string();
    let frames = doc_in["job"]["frames"].as_u64();
    let fps_hint = doc_in["job"]["fps"].as_f64();
    let comments = doc_in["comments"].as_array().cloned().unwrap_or_default();
    ensure!(!revision.is_empty(), "E_REMOTE_STORE: the Hub's answer names no revision for render {render}");
    let total_comments = comments.len();
    // nothing new: no lock, no revision
    let current = load(project)?;
    let known: std::collections::HashSet<&str> = current.notes.iter().filter_map(review_comment_id).collect();
    if comments.iter().all(|c| c["id"].as_str().is_some_and(|i| known.contains(i))) {
        return Ok(
            json!({ "ok": true, "render": render, "revision": revision, "added": [], "skipped": [], "already_imported": total_comments,
            "comments": total_comments, "commit": Value::Null }),
        );
    }
    drop(known);
    let added: std::cell::RefCell<Vec<Value>> = Default::default();
    let skipped: std::cell::RefCell<Vec<Value>> = Default::default();
    let already = std::cell::Cell::new(0usize);
    let (_, rev, _) = mutate(
        project,
        base,
        meta,
        |_| format!("notes: import {} review comment(s) from render {render}", added.borrow().len()),
        json!({ "op": "note-import", "render": render }),
        |st, doc| {
            let rev = st.load(&revision).map_err(|_| {
                anyhow::anyhow!(
                    "E_RENDER_REVISION: the project has no revision {revision}, the one render {render} was made from; run mosio pull first"
                )
            })?;
            let fps = rev
                .files
                .get("mosio.json")
                .and_then(|d| st.blob_text(d))
                .and_then(|t| Project::parse(&t).ok())
                .map(|p| p.fps)
                .or_else(|| fps_hint.and_then(fps_from_f64))
                .context("E_NOTE_TIME: the revision has no readable frame rate")?;
            let content =
                revision::tree_id(&rev.files.iter().filter(|(k, _)| !is_notes_path(k)).map(|(k, v)| (k.clone(), v.clone())).collect())?;
            let rev_ref = RevisionRef { id: Some(revision.clone()), tree: rev.token, content: Some(content) };
            // the scene of a frame is known for the tree on disk, which is the rendered revision only while HEAD is it
            let here = if st.head().as_deref() == Some(revision.as_str()) { Project::load_checked(project).ok() } else { None };
            let bound = frames.or_else(|| here.as_ref().map(Project::total_frames));
            let mut seen: std::collections::HashSet<String> =
                doc.notes.iter().filter_map(|n| review_comment_id(n).map(String::from)).collect();
            for c in &comments {
                let cid = c["id"].as_str().unwrap_or("");
                let skip = |why: String| skipped.borrow_mut().push(json!({ "comment": cid, "reason": why }));
                if !valid_comment_id(cid) {
                    skip("E_NOTE_TEXT: the comment has no usable id".into());
                    continue;
                }
                if !seen.insert(cid.to_string()) {
                    already.set(already.get() + 1);
                    continue;
                }
                let (name, text, frame) = (c["name"].as_str().unwrap_or("").trim(), c["text"].as_str().unwrap_or(""), c["frame"].as_u64());
                let Some(frame) = frame else {
                    skip("E_NOTE_TIME: the comment has no frame".into());
                    continue;
                };
                if let Err(e) = check_text(text) {
                    skip(format!("{e:#}"));
                    continue;
                }
                if bound.is_some_and(|b| frame >= b) {
                    skip(format!("E_NOTE_TIME: frame {frame} is outside the video ({} frames)", bound.unwrap_or(0)));
                    continue;
                }
                if doc.notes.len() >= MAX_NOTES {
                    skip(format!("E_NOTES_LIMIT: at most {MAX_NOTES} notes per project"));
                    continue;
                }
                let author = Author::parse(&format!("human:{name}")).unwrap_or(Author { kind: "human".into(), id: "reviewer".into() });
                let scene =
                    here.as_ref().and_then(|p| locate(p, frame).map(|(si, local)| SceneRef { id: p.scenes[si].id.clone(), frame: local }));
                let created = iso(c["at"].as_u64().unwrap_or(0));
                let mut extra = BTreeMap::new();
                extra.insert(REVIEW_KEY.to_string(), json!({ "comment": cid, "render": render, "source": "review-link" }));
                let note = Note {
                    id: doc.next_id(),
                    created: if c["at"].as_u64().is_some() { created } else { now() },
                    updated: now(),
                    author,
                    revision: rev_ref.clone(),
                    time: Time {
                        fps: FpsRat { num: fps.num, den: fps.den },
                        frame,
                        time_s: frame_to_seconds(frame, fps),
                        end_frame: None,
                        end_time_s: None,
                    },
                    scene,
                    shape: None,
                    element: None,
                    text: text.trim().to_string(),
                    replies: Vec::new(),
                    status: Status::Open,
                    resolution: None,
                    capture: None,
                    capture_status: None,
                    capture_error: None,
                    extra,
                };
                added.borrow_mut().push(summary(&note));
                doc.notes.push(note);
            }
            Ok(())
        },
    )?;
    let added = added.into_inner();
    Ok(json!({ "ok": true, "render": render, "revision": revision, "added": added, "skipped": skipped.into_inner(),
        "already_imported": already.get(), "comments": total_comments, "commit": if added.is_empty() { Value::Null } else { json!(rev.id) } }))
}

/// A frame rate given as a float: the integer, or the broadcast rate `n * 1000 / 1001`, else the nearest of those.
pub(super) fn fps_from_f64(f: f64) -> Option<crate::project::Fps> {
    if !(1.0..=1000.0).contains(&f) {
        return None;
    }
    let n = f.round();
    if (f - n).abs() < 1e-3 {
        return crate::project::Fps::new(n as u32, 1).ok();
    }
    let m = (f * 1.001).round();
    crate::project::Fps::new((m * 1000.0) as u32, 1001).ok().filter(|r| (r.as_f64() - f).abs() < 1e-2)
}
