use super::*;

// ---- review links ----

fn head_of(d: &Path) -> String {
    revision::Store::open(d).unwrap().head().unwrap()
}

fn hub_doc(rev: &str, comments: Value) -> Value {
    json!({ "ok": true, "job": { "id": "0123456789abcdef", "revision": rev, "frames": 110, "fps": 30.0 }, "comments": comments })
}

fn comment(id: &str, name: &str, text: &str, frame: u64) -> Value {
    json!({ "id": id, "name": name, "text": text, "frame": frame, "time_s": frame as f64 / 30.0, "at": 1_764_000_000u64 + frame })
}

#[test]
fn review_comments_become_human_notes_at_the_rendered_revision() {
    let d = project("review");
    let rev = head_of(&d);
    let doc = hub_doc(&rev, json!([comment("c1", "Budi", "Title is too small", 20), comment("c2", "Citra", "Cut this earlier", 75)]));
    let v = import_review(&d, &Base::default(), &CommitMeta::default(), "0123456789abcdef", &doc).unwrap();
    assert_eq!(v["added"].as_array().unwrap().len(), 2, "{v}");
    assert!(v["skipped"].as_array().unwrap().is_empty() && v["already_imported"] == 0 && v["commit"].is_string());
    let notes = load(&d).unwrap().notes;
    assert_eq!(notes.len(), 2);
    let n = &notes[0];
    assert_eq!((n.id.as_str(), n.author.kind.as_str(), n.author.id.as_str()), ("n1", "human", "Budi"));
    assert_eq!((n.time.frame, n.status, n.text.as_str()), (20, Status::Open, "Title is too small"));
    assert_eq!(n.revision.id.as_deref(), Some(rev.as_str()));
    assert_eq!(n.scene.as_ref().map(|s| (s.id.as_str(), s.frame)), Some(("a", 20)));
    assert_eq!(notes[1].scene.as_ref().map(|s| s.id.as_str()), Some("b"));
    assert_eq!(n.extra[REVIEW_KEY], json!({ "comment": "c1", "render": "0123456789abcdef", "source": "review-link" }));
    assert!(n.created.starts_with("2025-") && n.capture.is_none() && n.shape.is_none());
    // the import is one revision and the note edit is not a change of the video
    assert_ne!(head_of(&d), rev);
    let shown = show(&d, "n1").unwrap();
    assert_eq!(shown["project"]["changed_since_note"], false, "{shown}");
    assert_eq!(list(&d, None, false).unwrap()["counts"]["open"], 2);
}

#[test]
fn importing_again_adds_nothing_and_a_new_comment_adds_only_itself() {
    let d = project("review-idem");
    let rev = head_of(&d);
    let first = hub_doc(&rev, json!([comment("c1", "Budi", "one", 5), comment("c2", "Budi", "two", 6)]));
    import_review(&d, &Base::default(), &CommitMeta::default(), "r1", &first).unwrap();
    let after = head_of(&d);
    let again = import_review(&d, &Base::default(), &CommitMeta::default(), "r1", &first).unwrap();
    assert!(again["added"].as_array().unwrap().is_empty());
    assert_eq!((again["already_imported"].clone(), again["commit"].clone()), (json!(2), Value::Null), "{again}");
    assert_eq!(head_of(&d), after, "a repeat records no revision");
    assert_eq!(load(&d).unwrap().notes.len(), 2);
    // one more comment on the render: only it is added; a reply on an imported note is untouched
    reply(&d, &Base::default(), &human(), "n1", "fixed").unwrap();
    let more = hub_doc(&rev, json!([comment("c1", "Budi", "one", 5), comment("c2", "Budi", "two", 6), comment("c3", "Dewi", "three", 7)]));
    let v = import_review(&d, &Base::default(), &CommitMeta::default(), "r1", &more).unwrap();
    assert_eq!((v["added"].as_array().unwrap().len(), v["already_imported"].clone()), (1, json!(2)), "{v}");
    let notes = load(&d).unwrap().notes;
    assert_eq!((notes.len(), notes[2].id.as_str(), notes[2].author.id.as_str()), (3, "n3", "Dewi"));
    assert_eq!(notes[0].replies.len(), 1);
}

#[test]
fn a_comment_that_cannot_be_a_note_is_skipped_and_the_rest_are_added() {
    let d = project("review-skip");
    let rev = head_of(&d);
    let key = format!("{}{}", "sk-ant-api03-", "A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6");
    let doc = hub_doc(
        &rev,
        json!([
            comment("c1", "Ana", "fine", 3),
            comment("c2", "Ana", "past the end", 110),
            comment("c3", "Ana", &format!("key {key}"), 4),
            json!({ "id": "bad id!", "name": "x", "text": "y", "frame": 1 })
        ]),
    );
    let v = import_review(&d, &Base::default(), &CommitMeta::default(), "r1", &doc).unwrap();
    assert_eq!(v["added"].as_array().unwrap().len(), 1, "{v}");
    let sk: Vec<String> = v["skipped"].as_array().unwrap().iter().map(|s| s["reason"].as_str().unwrap().to_string()).collect();
    assert_eq!(sk.len(), 3, "{sk:?}");
    assert!(sk[0].starts_with("E_NOTE_TIME") && sk[1].starts_with("E_SECRET_IN_TEXT") && sk[2].starts_with("E_NOTE_TEXT"), "{sk:?}");
    assert!(!v.to_string().contains(&key), "the credential is not echoed");
    assert!(!std::fs::read_to_string(d.join(NOTES_FILE)).unwrap().contains(&key));
}

#[test]
fn an_unknown_revision_and_a_dirty_project_are_refused_before_anything_is_written() {
    let d = project("review-refuse");
    let doc = hub_doc("0123456789abcdef", json!([comment("c1", "Ana", "x", 1)]));
    let e = import_review(&d, &Base::default(), &CommitMeta::default(), "r1", &doc).unwrap_err();
    assert_eq!(code(&e), "E_RENDER_REVISION", "{e:#}");
    assert!(!d.join(NOTES_FILE).exists());
    std::fs::write(d.join("scenes/a.html"), "<p>changed</p>").unwrap();
    let doc = hub_doc(&head_of(&d), json!([comment("c1", "Ana", "x", 1)]));
    assert_eq!(code(&import_review(&d, &Base::default(), &CommitMeta::default(), "r1", &doc).unwrap_err()), "E_NOTES_DIRTY");
}

#[test]
fn notes_for_an_older_revision_keep_that_revision_and_their_exact_frame() {
    let d = project("review-old");
    let old = head_of(&d);
    std::fs::write(d.join("scenes/b.html"), "<h1 data-mosio-id=\"b/title\">Newer</h1>").unwrap();
    revision::guarded(&d, &Base::default(), |st| st.commit("edit")).unwrap();
    assert_ne!(head_of(&d), old);
    let doc = hub_doc(&old, json!([comment("c1", "Ana", "on the old cut", 90)]));
    import_review(&d, &Base::default(), &CommitMeta::default(), "r1", &doc).unwrap();
    let n = &load(&d).unwrap().notes[0];
    assert_eq!((n.revision.id.as_deref(), n.time.frame, n.scene.is_none()), (Some(old.as_str()), 90, true));
    // the project moved on since the revision the note is about
    assert_eq!(show(&d, "n1").unwrap()["project"]["changed_since_note"], true);
}

#[test]
fn a_float_frame_rate_becomes_the_rational_it_stands_for() {
    let r = |f: f64| fps_from_f64(f).map(|x| (x.num, x.den));
    assert_eq!(r(30.0), Some((30, 1)));
    assert_eq!(r(25.0), Some((25, 1)));
    assert_eq!(r(29.97), Some((30000, 1001)));
    assert_eq!(r(23.976), Some((24000, 1001)));
    assert_eq!(r(0.0), None);
    assert_eq!(r(f64::NAN), None);
}
