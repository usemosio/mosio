use super::*;

// ---- operations ---------------------------------------------------------------------------------------------------

pub(super) fn check_text(text: &str) -> Result<()> {
    check_text_max(text, MAX_TEXT)
}

pub(super) fn check_text_max(text: &str, max: usize) -> Result<()> {
    ensure!(!text.trim().is_empty(), "E_NOTE_TEXT: the text is empty");
    ensure!(text.chars().count() <= max, "E_NOTE_TEXT: the text is longer than {max} characters");
    ensure!(!text.chars().any(|c| c.is_control() && c != '\n' && c != '\t'), "E_NOTE_TEXT: the text has control characters");
    revision::refuse_secret("the note text", text)
}

pub(super) fn author_of(meta: &CommitMeta) -> Author {
    meta.author.clone().unwrap_or(Author { kind: "human".into(), id: "local".into() })
}

/// What `add` needs from the caller: the request, with the time already on the project timeline.
pub struct AddRequest {
    pub frame: u64,
    pub end_frame: Option<u64>,
    pub shape: Option<Shape>,
    pub text: String,
    pub capture: bool,
    /// store the note now and take the capture later (`capture`, then `capture_attach`): the note is `pending`
    pub defer_capture: bool,
    /// what the note is about (Studio: Teks, Musik, Visual); kept as the note's `label` field
    pub label: Option<String>,
    /// what the note is on: frame, range, transition or audio (Studio picks it from where the note was made); kept as the note's `kind` field
    pub kind: Option<String>,
    /// the drawings on the frame (pen, rect, arrow in a 1600x900 space), kept as the note's `drawings` field
    pub drawings: Option<Value>,
    /// the element and the capture image made elsewhere (the person's browser, for the web Studio): used instead of starting a browser
    pub supplied: Option<Supplied>,
}

/// A capture and an element resolved by the caller (`notes add --element ... --capture-file ...`).
pub struct Supplied {
    /// the `data-mosio-id` under the region and its box in composition pixels
    pub element: Option<(String, Rect)>,
    /// a PNG, at most [`MAX_SUPPLIED_PNG`] bytes, already with the region drawn on it
    pub png: Option<Vec<u8>>,
}

/// Largest capture image a caller may supply.
pub const MAX_SUPPLIED_PNG: usize = 1 << 20;

/// Width and height from a PNG's IHDR; `E_NOTE_CAPTURE` when the bytes are not a PNG of a sane size.
pub fn png_size(b: &[u8]) -> Result<(u32, u32)> {
    ensure!(b.len() <= MAX_SUPPLIED_PNG, "E_NOTE_CAPTURE: the capture image is larger than {MAX_SUPPLIED_PNG} bytes");
    ensure!(b.len() > 24 && b.starts_with(b"\x89PNG\r\n\x1a\n") && &b[12..16] == b"IHDR", "E_NOTE_CAPTURE: the capture image is not a PNG");
    let (w, h) = (u32::from_be_bytes(b[16..20].try_into()?), u32::from_be_bytes(b[20..24].try_into()?));
    ensure!((1..=4096).contains(&w) && (1..=4096).contains(&h), "E_NOTE_CAPTURE: the capture image must be 1 to 4096 pixels on each side");
    Ok((w, h))
}

/// The kinds a note can have (`kind` field).
pub const NOTE_KINDS: [&str; 4] = ["frame", "range", "transition", "audio"];
/// Most drawings on one note, and most points in one pen stroke.
pub const MAX_DRAWINGS: usize = 40;
const DRAW_SPACE: f64 = 1600.0;

fn num_in(v: &Value, lo: f64, hi: f64) -> bool {
    v.as_f64().is_some_and(|n| n.is_finite() && n >= lo && n <= hi)
}

fn draw_pt(v: &Value) -> bool {
    // a little outside the frame is fine (a stroke that ends past the edge)
    num_in(&v["x"], -DRAW_SPACE, 2.0 * DRAW_SPACE) && num_in(&v["y"], -DRAW_SPACE, 2.0 * DRAW_SPACE)
}

/// Check the `drawings` array: pen (points), rect (x, y, width, height), arrow (from, to), each with a `#rrggbb` colour.
pub fn check_drawings(v: &Value) -> Result<()> {
    let bad = || {
        anyhow::anyhow!(
            "E_NOTE_DRAWING: drawings are up to {MAX_DRAWINGS} of pen (points), rect (x, y, width, height) or arrow (from, to), each with a #rrggbb colour, in a 1600x900 space"
        )
    };
    let arr = v.as_array().ok_or_else(bad)?;
    ensure!(arr.len() <= MAX_DRAWINGS, "{}", bad());
    for d in arr {
        let color = d["color"].as_str().unwrap_or("");
        let hex = color.len() == 7 && color.starts_with('#') && color[1..].chars().all(|c| c.is_ascii_hexdigit());
        let ok = hex
            && match d["type"].as_str() {
                Some("pen") => d["points"].as_array().is_some_and(|p| (2..=MAX_STROKE_POINTS).contains(&p.len()) && p.iter().all(draw_pt)),
                Some("rect") => draw_pt(d) && num_in(&d["width"], 0.0, 2.0 * DRAW_SPACE) && num_in(&d["height"], 0.0, 2.0 * DRAW_SPACE),
                Some("arrow") => draw_pt(&d["from"]) && draw_pt(&d["to"]),
                _ => false,
            };
        ensure!(ok, "{}", bad());
    }
    Ok(())
}

/// Longest label (characters).
pub const MAX_LABEL_CHARS: usize = 24;

/// One captured frame, as the browser (or a test) delivers it.
pub struct Shot {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub boxes: Vec<ElementBox>,
}

/// Add a note. `shoot(scene, scene_local_frame)` captures the frame and its element boxes; it runs under the project
/// lock, so the capture is of exactly the tree the note is recorded against.
pub fn add(project: &Path, base: &Base, meta: &CommitMeta, req: &AddRequest, shoot: &dyn Fn(&str, u32) -> Result<Shot>) -> Result<Value> {
    let p = Project::load_checked(project)?;
    check_text(&req.text)?;
    if let Some(l) = &req.label {
        ensure!(
            !l.trim().is_empty() && l.chars().count() <= MAX_LABEL_CHARS && !l.chars().any(char::is_control),
            "E_NOTE_LABEL: a label is 1 to {MAX_LABEL_CHARS} printable characters"
        );
    }
    if let Some(k) = &req.kind {
        ensure!(NOTE_KINDS.contains(&k.as_str()), "E_NOTE_KIND: a kind is one of {}", NOTE_KINDS.join(", "));
    }
    if let Some(d) = &req.drawings {
        check_drawings(d)?;
    }
    let shape = match &req.shape {
        Some(s) => {
            s.validate()?;
            Some(s.fit(f64::from(p.width), f64::from(p.height))?)
        }
        None => None,
    };
    let total = p.total_frames();
    ensure!(req.frame < total, "E_NOTE_TIME: frame {} is outside the video ({total} frames)", req.frame);
    if let Some(e) = req.end_frame {
        ensure!(e > req.frame && e <= total, "E_NOTE_TIME: the end frame must be after the start frame and at most {total}");
    }
    let located = locate(&p, req.frame);
    let mut warnings: Vec<Value> = Vec::new();
    if located.is_none() {
        warnings.push(json!({ "code": "W_NOTE_NO_SCENE", "detail": format!("frame {} is not inside an HTML scene (a hybrid project's clips), so the note has no capture, scene or element", req.frame) }));
    }
    let author = author_of(meta);
    let fps = p.fps;
    let (rev, tree, note, capture_bytes) = revision::guarded(project, base, |st| {
        ensure_clean_outside_notes(project, st)?;
        let mut doc = load(project)?;
        ensure!(doc.notes.len() < MAX_NOTES, "E_NOTES_LIMIT: at most {MAX_NOTES} notes per project");
        let head = st.head();
        let tree_before = revision::tree_token(project)?;
        let content_before = content_token(project)?;
        let id = doc.next_id();
        let (mut scene, mut element, mut capture, mut capture_bytes) = (None, None, None, None);
        let mut capture_status = None;
        if let (Some((si, local)), true, true) = (located, req.capture, req.defer_capture) {
            scene = Some(SceneRef { id: p.scenes[si].id.clone(), frame: local });
            capture_status = Some("pending".to_string());
        } else if let (Some((si, local)), true, Some(sup)) = (located, req.capture, &req.supplied) {
            let s = &p.scenes[si];
            scene = Some(SceneRef { id: s.id.clone(), frame: local });
            if let Some((id, rect)) = &sup.element {
                let srcs = review::Sources::load(&p, project);
                element = Some(Element {
                    id: id.clone(),
                    scene: s.id.clone(),
                    rect: *rect,
                    at: srcs.locate(&s.id, id).map(|v| format!("{}:{}", v["file"].as_str().unwrap_or(""), v["line"])),
                });
            }
            if let Some(png) = &sup.png {
                let (w, h) = png_size(png)?;
                capture = Some(Capture { path: format!("{CAPTURES_DIR}/{id}.png"), width: w, height: h });
                capture_bytes = Some(png.clone());
            }
        } else if let (Some((si, local)), true) = (located, req.capture) {
            let s = &p.scenes[si];
            scene = Some(SceneRef { id: s.id.clone(), frame: local });
            let shot = shoot(&s.id, local).context("E_NOTE_CAPTURE: capturing the frame")?;
            if let Some(sh) = &req.shape
                && let Some(b) = resolve_element(&shot.boxes, sh)
            {
                let srcs = review::Sources::load(&p, project);
                element = Some(Element {
                    id: b.id.clone(),
                    scene: s.id.clone(),
                    rect: b.rect,
                    at: srcs.locate(&s.id, &b.id).map(|v| format!("{}:{}", v["file"].as_str().unwrap_or(""), v["line"])),
                });
            }
            let (png, w, h) = capture_png(shot.rgba, shot.width, shot.height, shape.as_ref(), element.as_ref().map(|e| &e.rect))?;
            let path = format!("{CAPTURES_DIR}/{id}.png");
            capture = Some(Capture { path, width: w, height: h });
            capture_bytes = Some(png);
        } else if let Some((si, local)) = located {
            scene = Some(SceneRef { id: p.scenes[si].id.clone(), frame: local });
        }
        let created = now();
        let note = Note {
            id: id.clone(),
            created: created.clone(),
            updated: created,
            author: author.clone(),
            revision: RevisionRef { id: head, tree: tree_before, content: Some(content_before) },
            time: Time {
                fps: FpsRat { num: fps.num, den: fps.den },
                frame: req.frame,
                time_s: frame_to_seconds(req.frame, fps),
                end_frame: req.end_frame,
                end_time_s: req.end_frame.map(|e| frame_to_seconds(e, fps)),
            },
            scene,
            shape: shape.clone(),
            element,
            text: req.text.clone(),
            replies: Vec::new(),
            status: Status::Open,
            resolution: None,
            capture,
            capture_status,
            capture_error: None,
            extra: req
                .label
                .iter()
                .map(|l| ("label".to_string(), json!(l.trim())))
                .chain(req.kind.iter().map(|k| ("kind".to_string(), json!(k))))
                .chain(
                    req.drawings
                        .iter()
                        .filter(|d| d.as_array().is_some_and(|a| !a.is_empty()))
                        .map(|d| ("drawings".to_string(), d.clone())),
                )
                .collect(),
        };
        doc.notes.push(note.clone());
        let bytes = render_doc(&doc)?;
        let root = Root::open(project)?;
        let prev = root.read(Path::new(NOTES_FILE), MAX_FILE_BYTES)?;
        if let (Some(c), Some(png)) = (&note.capture, &capture_bytes) {
            root.write_atomic(Path::new(&c.path), png, false)?;
        }
        root.write_atomic(Path::new(NOTES_FILE), &bytes, false)?;
        let committed = st.commit_with(&format!("notes: add {id}"), meta);
        match committed {
            Ok((rev, _)) => {
                revision::note_op(project, json!({ "op": "note-add", "id": id })).ok();
                Ok((rev, revision::tree_token(project)?, note, capture_bytes))
            }
            Err(e) => {
                match prev {
                    Some(old) => root.write_atomic(Path::new(NOTES_FILE), &old, false)?,
                    None => root.remove_file(Path::new(NOTES_FILE))?,
                }
                if let Some(c) = &note.capture {
                    root.remove_file(Path::new(&c.path)).ok();
                }
                Err(e)
            }
        }
    })?;
    let capture_file = note.capture.as_ref().map(|c| project.join(&c.path));
    let state = if note.capture_status.is_some() {
        "pending"
    } else if note.capture.is_some() {
        "attached"
    } else {
        "none"
    };
    Ok(json!({ "ok": true, "note": note, "revision": rev.id, "tree": tree, "capture": state, "capture_file": capture_file,
        "capture_bytes": capture_bytes.map(|b| b.len()), "warnings": warnings }))
}

/// A frame captured for a note, with the region drawn on it, waiting to be attached.
pub struct Staged {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub element: Option<Element>,
}

/// The pending (or failed) note to capture: its id, scene, scene-local frame and shape. Read without the project lock.
pub(super) fn capture_target(project: &Path, id: &str) -> Result<Note> {
    let doc = load(project)?;
    let n = doc.notes.into_iter().find(|n| n.id == id).with_context(|| format!("E_NOTE_NOT_FOUND: no note {id}"))?;
    ensure!(
        n.capture_status.is_some(),
        "E_NOTE_CAPTURE_STATE: note {id} has no pending capture (it is {})",
        if n.capture.is_some() { "already captured" } else { "stored without a capture" }
    );
    Ok(n)
}

/// Capture the frame of a pending note: the slow part (a browser), with no lock held and nothing written to the
/// project. `shoot(scene, scene_local_frame)` is as for [`add`].
pub fn capture_stage(project: &Path, id: &str, shoot: &dyn Fn(&str, u32) -> Result<Shot>) -> Result<Staged> {
    let n = capture_target(project, id)?;
    let p = Project::load_checked(project)?;
    let scene = n.scene.as_ref().context("E_NOTE_CAPTURE: the note has no scene to capture")?;
    let shot = shoot(&scene.id, scene.frame).context("E_NOTE_CAPTURE: capturing the frame")?;
    let element = n.shape.as_ref().and_then(|sh| resolve_element(&shot.boxes, sh)).map(|b| {
        let srcs = review::Sources::load(&p, project);
        Element {
            id: b.id.clone(),
            scene: scene.id.clone(),
            rect: b.rect,
            at: srcs.locate(&scene.id, &b.id).map(|v| format!("{}:{}", v["file"].as_str().unwrap_or(""), v["line"])),
        }
    });
    let (png, width, height) = capture_png(shot.rgba, shot.width, shot.height, n.shape.as_ref(), element.as_ref().map(|e| &e.rect))?;
    Ok(Staged { png, width, height, element })
}

/// Attach a staged capture (or record why there is none) to a pending note: a short write under the project lock.
///
/// This is an in-place update of `review/notes.json` and the capture file, with no revision of its own: a capture is
/// derived from the frame the note was made on, not an edit of the review, so HEAD does not move and a revision base
/// held by a client stays valid. The files are notes' own, so the next notes revision records them. Only the working-tree
/// token changes. A note whose video changed since it was made gets no capture (it would show another frame).
pub fn capture_attach(project: &Path, base: &Base, id: &str, staged: std::result::Result<Staged, String>) -> Result<Value> {
    let mut out = None;
    revision::guarded(project, base, |_| {
        let mut doc = load(project)?;
        let changed = content_token(project)?;
        let n = doc.find(id)?;
        if n.capture_status.is_none() {
            ensure!(n.capture.is_some(), "E_NOTE_CAPTURE_STATE: note {id} was stored without a capture");
            out = Some(n.clone()); // already attached: a retry changes nothing
            return Ok(());
        }
        let staged = match staged {
            Ok(_) if n.revision.content.as_deref().is_some_and(|c| c != changed) => {
                Err("E_NOTE_CAPTURE: the video changed before the capture was taken".to_string())
            }
            other => other,
        };
        let path = format!("{CAPTURES_DIR}/{id}.png");
        let n = doc.find(id)?;
        let root = Root::open(project)?;
        match staged {
            Ok(s) => {
                root.write_atomic(Path::new(&path), &s.png, false)?;
                n.capture = Some(Capture { path, width: s.width, height: s.height });
                n.element = s.element;
                n.capture_status = None;
                n.capture_error = None;
            }
            Err(reason) => {
                n.capture_status = Some("failed".into());
                n.capture_error = Some(reason.chars().take(500).collect());
            }
        }
        n.updated = now();
        out = Some(n.clone());
        let bytes = render_doc(&doc)?;
        root.write_atomic(Path::new(NOTES_FILE), &bytes, false)?;
        Ok(())
    })?;
    let note = out.context("E_INTERNAL: no note after the capture")?;
    let state = if note.capture.is_some() { "attached" } else { "failed" };
    Ok(json!({ "ok": true, "note": note, "capture": state, "tree": revision::tree_token(project)?,
        "capture_file": note.capture.as_ref().map(|c| project.join(&c.path)) }))
}

/// Run one change of the document under the lock and record it as a revision.
pub(super) fn mutate(
    project: &Path,
    base: &Base,
    meta: &CommitMeta,
    message: impl Fn(&Doc) -> String,
    op: Value,
    f: impl FnOnce(&revision::Store, &mut Doc) -> Result<()>,
) -> Result<(Doc, revision::Revision, String)> {
    revision::guarded(project, base, |st| {
        ensure_clean_outside_notes(project, st)?;
        let mut doc = load(project)?;
        f(st, &mut doc)?;
        let bytes = render_doc(&doc)?;
        let root = Root::open(project)?;
        let prev = root.read(Path::new(NOTES_FILE), MAX_FILE_BYTES)?;
        root.write_atomic(Path::new(NOTES_FILE), &bytes, false)?;
        match st.commit_with(&message(&doc), meta) {
            Ok((rev, _)) => {
                revision::note_op(project, op).ok();
                Ok((doc, rev, revision::tree_token(project)?))
            }
            Err(e) => {
                if let Some(old) = prev {
                    root.write_atomic(Path::new(NOTES_FILE), &old, false)?;
                }
                Err(e)
            }
        }
    })
}

pub fn reply(project: &Path, base: &Base, meta: &CommitMeta, id: &str, text: &str) -> Result<Value> {
    check_text_max(text, MAX_REPLY_TEXT)?;
    let author = author_of(meta);
    let mut out = None;
    let (_, rev, tree) = mutate(
        project,
        base,
        meta,
        |_| format!("notes: reply {id}"),
        json!({ "op": "note-reply", "id": id }),
        |_, doc| {
            let n = doc.find(id)?;
            ensure!(n.replies.len() < MAX_REPLIES, "E_NOTES_LIMIT: at most {MAX_REPLIES} replies per note");
            let at = now();
            n.replies.push(Reply {
                id: format!("r{}", n.replies.len() + 1),
                created: at.clone(),
                author: author.clone(),
                text: text.to_string(),
            });
            n.updated = at;
            out = Some(n.clone());
            Ok(())
        },
    )?;
    Ok(json!({ "ok": true, "note": out, "revision": rev.id, "tree": tree }))
}

/// Close a note. `revision` names the revision that holds the fix (HEAD, an id or a prefix); it must exist.
pub fn resolve(
    project: &Path,
    base: &Base,
    meta: &CommitMeta,
    id: &str,
    revision_ref: &str,
    status: Status,
    text: Option<&str>,
) -> Result<Value> {
    ensure!(status != Status::Open, "E_NOTE_STATUS: resolve closes a note: use resolved or wont-fix");
    if let Some(t) = text {
        check_text_max(t, MAX_REPLY_TEXT)?;
    }
    let author = author_of(meta);
    let mut out = None;
    let (_, rev, tree) = mutate(
        project,
        base,
        meta,
        |_| format!("notes: {} {id}", status.as_str()),
        json!({ "op": "note-resolve", "id": id, "status": status.as_str() }),
        |st, doc| {
            let full =
                st.resolve(revision_ref).with_context(|| format!("E_NOTE_REVISION: {revision_ref} is not a revision of this project"))?;
            let n = doc.find(id)?;
            ensure!(n.status == Status::Open, "E_NOTE_CLOSED: note {id} is already {}", n.status.as_str());
            let at = now();
            if text.is_some() {
                ensure!(n.replies.len() < MAX_REPLIES, "E_NOTES_LIMIT: at most {MAX_REPLIES} replies per note");
            }
            if let Some(t) = text {
                n.replies.push(Reply {
                    id: format!("r{}", n.replies.len() + 1),
                    created: at.clone(),
                    author: author.clone(),
                    text: t.to_string(),
                });
            }
            n.status = status;
            n.resolution = Some(Resolution { revision: full, by: author.clone(), at: at.clone() });
            n.updated = at;
            out = Some(n.clone());
            Ok(())
        },
    )?;
    Ok(json!({ "ok": true, "note": out, "revision": rev.id, "tree": tree }))
}

/// Open a closed note again (done by mistake, or the fix did not hold). The closing decision stays in the history of
/// the revisions; the note loses its `resolution` and goes back to `open`.
pub fn reopen(project: &Path, base: &Base, meta: &CommitMeta, id: &str) -> Result<Value> {
    let mut out = None;
    let (_, rev, tree) = mutate(
        project,
        base,
        meta,
        |_| format!("notes: reopen {id}"),
        json!({ "op": "note-reopen", "id": id }),
        |_, doc| {
            let n = doc.find(id)?;
            ensure!(n.status != Status::Open, "E_NOTE_OPEN: note {id} is already open");
            let at = now();
            n.status = Status::Open;
            n.resolution = None;
            n.updated = at;
            out = Some(n.clone());
            Ok(())
        },
    )?;
    Ok(json!({ "ok": true, "note": out, "revision": rev.id, "tree": tree }))
}

/// Delete a note and its capture file. Only a note a human wrote, and not one an agent has answered (the answer is part
/// of what the agent did, so it stays). Records a revision like every note write. The result carries the removed `note`
/// (as it was) so a caller can offer to put it back with [`restore`].
pub fn delete(project: &Path, base: &Base, meta: &CommitMeta, id: &str) -> Result<Value> {
    let mut removed = None;
    let (rev, tree) = revision::guarded(project, base, |st| {
        ensure_clean_outside_notes(project, st)?;
        let mut doc = load(project)?;
        let at = doc.notes.iter().position(|n| n.id == id).with_context(|| format!("E_NOTE_NOT_FOUND: no note {id}"))?;
        let n = &doc.notes[at];
        ensure!(
            n.author.kind == "human",
            "E_NOTE_DELETE: note {id} was written by {}, only a note a person wrote can be deleted",
            n.author.kind
        );
        ensure!(
            !n.replies.iter().any(|r| r.author.kind == "agent"),
            "E_NOTE_DELETE: note {id} has an answer from an agent, so it stays; close it instead"
        );
        let note = doc.notes.remove(at);
        let bytes = render_doc(&doc)?;
        let root = Root::open(project)?;
        let prev = root.read(Path::new(NOTES_FILE), MAX_FILE_BYTES)?;
        // the capture goes with the note (only from its valid place: the path in the document is project data)
        let cap = note.capture.as_ref().map(|c| c.path.as_str()).filter(|p| valid_capture_path(p));
        let cap_prev = match cap {
            Some(p) => root.read(Path::new(p), MAX_CAPTURE_BYTES).ok().flatten(),
            None => None,
        };
        root.write_atomic(Path::new(NOTES_FILE), &bytes, false)?;
        if let Some(p) = cap {
            root.remove_file(Path::new(p))?;
        }
        match st.commit_with(&format!("notes: delete {id}"), meta) {
            Ok((rev, _)) => {
                revision::note_op(project, json!({ "op": "note-delete", "id": id })).ok();
                removed = Some(note);
                Ok((rev, revision::tree_token(project)?))
            }
            Err(e) => {
                if let Some(old) = prev {
                    root.write_atomic(Path::new(NOTES_FILE), &old, false)?;
                }
                if let (Some(p), Some(b)) = (cap, cap_prev) {
                    root.write_atomic(Path::new(p), &b, false)?;
                }
                Err(e)
            }
        }
    })?;
    Ok(json!({ "ok": true, "note": removed, "revision": rev.id, "tree": tree }))
}

/// Put a deleted note back (the undo of [`delete`]): the full note as `delete` returned it, under its own id and times.
/// It must be a human's, with an id that is free. A note that had a capture comes back with the capture `pending`
/// (the frame is taken again; the file was removed), when it has a scene to take it from.
pub fn restore(project: &Path, base: &Base, meta: &CommitMeta, note: &Value) -> Result<Value> {
    let mut n: Note = serde_json::from_value(note.clone()).map_err(|e| anyhow::anyhow!("E_NOTE_RESTORE: not a note: {e}"))?;
    ensure!(n.author.kind == "human", "E_NOTE_RESTORE: only a note a person wrote can be restored");
    check_text(&n.text)?;
    ensure!(n.replies.len() <= MAX_REPLIES, "E_NOTES_LIMIT: at most {MAX_REPLIES} replies per note");
    for r in &n.replies {
        check_text_max(&r.text, MAX_REPLY_TEXT)?;
    }
    if let Some(l) = n.extra.get("label") {
        ensure!(l.as_str().is_some_and(|l| !l.trim().is_empty() && l.chars().count() <= MAX_LABEL_CHARS), "E_NOTE_LABEL: bad label");
    }
    if let Some(k) = n.extra.get("kind") {
        ensure!(k.as_str().is_some_and(|k| NOTE_KINDS.contains(&k)), "E_NOTE_KIND: a kind is one of {}", NOTE_KINDS.join(", "));
    }
    if let Some(d) = n.extra.get("drawings") {
        check_drawings(d)?;
    }
    if let Some(s) = &n.shape {
        s.validate()?;
    }
    if n.capture.take().is_some() && n.scene.is_some() {
        n.capture_status = Some("pending".into());
        n.capture_error = None;
    } else if n.capture_status.is_some() && n.scene.is_none() {
        n.capture_status = None;
    }
    let id = n.id.clone();
    let mut out = None;
    let (_, rev, tree) = mutate(
        project,
        base,
        meta,
        |_| format!("notes: restore {id}"),
        json!({ "op": "note-restore", "id": id }),
        |_, doc| {
            ensure!(doc.notes.len() < MAX_NOTES, "E_NOTES_LIMIT: at most {MAX_NOTES} notes per project");
            ensure!(!doc.notes.iter().any(|x| x.id == id), "E_NOTE_EXISTS: there is already a note {id}");
            doc.notes.push(n.clone());
            out = Some(n.clone());
            Ok(())
        },
    )?;
    let pending = out.as_ref().is_some_and(|n| n.capture_status.is_some());
    Ok(json!({ "ok": true, "note": out, "revision": rev.id, "tree": tree, "capture": if pending { "pending" } else { "none" } }))
}

/// A note as `list` shows it.
pub fn summary(n: &Note) -> Value {
    json!({
        "id": n.id, "status": n.status, "text": n.text, "author": n.author, "created": n.created, "updated": n.updated,
        "frame": n.time.frame, "time_s": n.time.time_s, "end_frame": n.time.end_frame, "end_time_s": n.time.end_time_s,
        "scene": n.scene.as_ref().map(|s| &s.id), "scene_frame": n.scene.as_ref().map(|s| s.frame),
        "element": n.element.as_ref().map(|e| &e.id), "at": n.element.as_ref().and_then(|e| e.at.as_ref()),
        "shape": n.shape.as_ref().map(Shape::kind), "replies": n.replies.len(), "label": n.extra.get("label"), "kind": n.extra.get("kind"), "drawings": n.extra.get("drawings").and_then(Value::as_array).map(Vec::len),
        "capture": n.capture.as_ref().map(|c| &c.path), "capture_status": n.capture_status, "resolution": n.resolution,
    })
}

/// The notes document with scene-anchored notes placed at their scene's current start (a project edited before notes
/// followed their scene has stale frames); unchanged when the project cannot be read.
pub(super) fn load_anchored(project: &Path) -> Result<Doc> {
    let mut doc = load(project)?;
    if doc.notes.iter().any(|n| n.scene.is_some())
        && let Ok(p) = Project::load_single(project)
    {
        reanchor(&mut doc, &p, false);
    }
    Ok(doc)
}

pub fn list(project: &Path, status: Option<Status>, full: bool) -> Result<Value> {
    let doc = load_anchored(project)?;
    let count = |s: Status| doc.notes.iter().filter(|n| n.status == s).count();
    let counts = json!({ "open": count(Status::Open), "resolved": count(Status::Resolved), "wont-fix": count(Status::WontFix) });
    let mut notes: Vec<&Note> = doc.notes.iter().filter(|n| status.is_none_or(|s| n.status == s)).collect();
    // open first, then in time order
    notes.sort_by_key(|n| (n.status != Status::Open, n.time.frame, n.id.len(), n.id.clone()));
    Ok(
        json!({ "ok": true, "schema": SCHEMA, "counts": counts, "notes": notes.iter().map(|n| if full { json!(n) } else { summary(n) }).collect::<Vec<_>>() }),
    )
}

pub fn show(project: &Path, id: &str) -> Result<Value> {
    let doc = load_anchored(project)?;
    let n = doc.notes.iter().find(|n| n.id == id).with_context(|| format!("E_NOTE_NOT_FOUND: no note {id}"))?;
    let mut v = json!({ "ok": true, "note": n });
    // a capture is reported only if it is a valid, plain PNG at its place: the path in the document is project data
    if let Some(c) = &n.capture {
        match read_capture(project, &c.path) {
            Ok(_) => v["capture_file"] = json!(project.join(&c.path)),
            Err(e) => v["capture_error"] = json!(format!("{e:#}")),
        }
    }
    // where the element is in the source now (the scene may have changed since the note was made)
    if let (Some(e), Ok(p)) = (&n.element, Project::load_checked(project)) {
        let srcs = review::Sources::load(&p, project);
        if let Some(src) = srcs.locate(&e.scene, &e.id) {
            v["source"] = json!({ "file": src["file"], "line": src["line"], "column": src["column"],
                "at": format!("{}:{}", src["file"].as_str().unwrap_or(""), src["line"]) });
        } else {
            v["source"] = Value::Null;
        }
    }
    let st = revision::Store::open(project)?;
    let tree = revision::tree_token(project)?;
    let changed = match &n.revision.content {
        Some(c) => *c != content_token(project)?,
        None => n.revision.tree != tree,
    };
    v["project"] = json!({ "head": st.head(), "tree": tree, "changed_since_note": changed });
    Ok(v)
}
