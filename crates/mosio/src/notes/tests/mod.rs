mod review_link;

use super::*;

fn eb(id: &str, x: f64, y: f64, w: f64, h: f64, visible: bool) -> ElementBox {
    ElementBox { id: id.into(), rect: Rect { x, y, width: w, height: h }, visible, text: None, text_overflow: None }
}

fn project(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("mosio-notes-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("scenes")).unwrap();
    std::fs::write(
        d.join("mosio.json"),
        r#"{"mosio":1,"name":"t","width":64,"height":36,"fps":30,"scenes":[
            {"id":"a","src":"scenes/a.html","frames":60},{"id":"b","src":"scenes/b.html","frames":60}],
            "transitions":[{"from":"a","to":"b","kind":"crossfade","frames":10}]}"#,
    )
    .unwrap();
    std::fs::write(d.join("scenes/a.html"), "<h1 data-mosio-id=\"a/title\">Hello</h1>\n<p data-mosio-id=\"a/sub\">Sub</p>").unwrap();
    std::fs::write(d.join("scenes/b.html"), "<h1 data-mosio-id=\"b/title\">World</h1>").unwrap();
    revision::guarded(&d, &Base::default(), |st| st.commit("init")).unwrap();
    d
}

fn fake_shoot(scene: &str, _frame: u32) -> Result<Shot> {
    let boxes = vec![eb(&format!("{scene}/title"), 4.0, 4.0, 40.0, 10.0, true)];
    Ok(Shot { rgba: vec![30; 64 * 36 * 4], width: 64, height: 36, boxes })
}

fn req(frame: u64, shape: Option<Shape>) -> AddRequest {
    AddRequest {
        frame,
        end_frame: None,
        shape,
        text: "tighten this".into(),
        capture: true,
        defer_capture: false,
        label: None,
        kind: None,
        drawings: None,
        supplied: None,
    }
}

fn human() -> CommitMeta {
    CommitMeta { author: Some(Author { kind: "human".into(), id: "ana".into() }), ..Default::default() }
}

fn code(e: &anyhow::Error) -> String {
    e.to_string().split(':').next().unwrap().to_string()
}

#[test]
fn iso_formats_unix_times() {
    assert_eq!(iso(0), "1970-01-01T00:00:00Z");
    assert_eq!(iso(1_700_000_000), "2023-11-14T22:13:20Z");
    assert_eq!(iso(951_782_400), "2000-02-29T00:00:00Z");
}

#[cfg(unix)] // plants a symlink, FIFO or Unix mode
#[test]
fn staged_capture_does_not_write_through_a_link() {
    let d = tempfile::tempdir().unwrap();
    let victim = d.path().join("victim.txt");
    std::fs::write(&victim, "keep").unwrap();
    let stage = d.path().join("stage");
    std::fs::create_dir_all(&stage).unwrap();
    std::os::unix::fs::symlink(&victim, stage.join(STAGED_PNG)).unwrap();
    let s = Staged { png: vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a], width: 4, height: 4, element: None };
    let _ = write_staged(&stage, &s);
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep", "nothing was written through the link");
}

#[test]
fn seconds_follow_the_format_rounding_rule() {
    let f = crate::project::Fps::int(30);
    assert_eq!(seconds_to_frame(2.0, f).unwrap(), 60);
    assert_eq!(seconds_to_frame(0.0166, f).unwrap(), 0);
    assert_eq!(seconds_to_frame(0.0167, f).unwrap(), 1);
    let ntsc = crate::project::Fps::new(30000, 1001).unwrap();
    assert_eq!(seconds_to_frame(1.0, ntsc).unwrap(), 30);
    // half-frame boundaries are exact: 0.58 s at 25 fps is 14.5 frames and rounds up (the float product is 14.499...)
    let f25 = crate::project::Fps::int(25);
    assert_eq!(seconds_to_frame(0.58, f25).unwrap(), 15);
    assert_eq!(seconds_to_frame(1.14, f25).unwrap(), 29);
    assert_eq!(seconds_to_frame(1e-10, f25).unwrap(), 0);
    assert_eq!(frame_to_seconds(30, ntsc), 1.001);
    assert!(seconds_to_frame(-1.0, f).is_err() && seconds_to_frame(f64::NAN, f).is_err());
}

#[test]
fn global_frames_map_to_scenes_with_the_incoming_scene_in_a_transition() {
    let d = project("loc");
    let p = Project::load_checked(&d).unwrap();
    assert_eq!(scene_starts(&p), vec![0, 50]);
    assert_eq!(p.total_frames(), 110);
    assert_eq!(locate(&p, 0), Some((0, 0)));
    assert_eq!(locate(&p, 49), Some((0, 49)));
    assert_eq!(locate(&p, 55), Some((1, 5)), "overlap: the incoming scene");
    assert_eq!(locate(&p, 109), Some((1, 59)));
    assert_eq!(locate(&p, 110), None);
}

#[test]
fn the_element_under_a_region_is_the_smallest_container_or_the_best_overlap() {
    let boxes = vec![
        eb("card", 0.0, 0.0, 200.0, 100.0, true),
        eb("title", 10.0, 10.0, 100.0, 20.0, true),
        eb("hidden", 10.0, 10.0, 20.0, 5.0, false),
    ];
    let at = |x, y| resolve_element(&boxes, &Shape::Point { at: Pt { x, y } }).map(|e| e.id.as_str());
    assert_eq!((at(20.0, 15.0), at(150.0, 80.0), at(500.0, 500.0)), (Some("title"), Some("card"), None));
    let b = |x, y, w, h| resolve_element(&boxes, &Shape::Box { rect: Rect { x, y, width: w, height: h } }).map(|e| e.id.as_str());
    assert_eq!(b(8.0, 8.0, 106.0, 26.0), Some("title"), "a box around the title");
    assert_eq!(b(0.0, 0.0, 190.0, 95.0), Some("card"), "a box around the card");
    let arrow = Shape::Arrow { from: Pt { x: 300.0, y: 300.0 }, to: Pt { x: 20.0, y: 15.0 } };
    assert_eq!(resolve_element(&boxes, &arrow).map(|e| e.id.as_str()), Some("title"), "the tip decides");
}

#[test]
fn shapes_are_validated() {
    assert!(Shape::Stroke { points: vec![Pt { x: 0.0, y: 0.0 }] }.validate().is_err());
    assert!(Shape::Point { at: Pt { x: f64::NAN, y: 0.0 } }.validate().is_err());
    assert!(Shape::Box { rect: Rect { x: 0.0, y: 0.0, width: -1.0, height: 1.0 } }.validate().is_err());
    assert!(Shape::Arrow { from: Pt { x: 0.0, y: 0.0 }, to: Pt { x: 5.0, y: 5.0 } }.validate().is_ok());
    let j = serde_json::from_str::<Shape>(r#"{"kind":"box","rect":{"x":1,"y":2,"width":3,"height":4}}"#).unwrap();
    assert_eq!(j.kind(), "box");
    assert!(serde_json::from_str::<Shape>(r#"{"kind":"circle"}"#).is_err());
}

#[test]
fn the_region_is_drawn_and_the_capture_is_a_png() {
    let shape = Shape::Box { rect: Rect { x: 10.0, y: 10.0, width: 30.0, height: 12.0 } };
    let (png, w, h) = capture_png(vec![0; 64 * 36 * 4], 64, 36, Some(&shape), None).unwrap();
    assert_eq!((w, h), (64, 36));
    let (px, dw, dh) = crate::render::decode_image(&png).unwrap();
    assert_eq!((dw, dh), (64, 36));
    let at = |x: usize, y: usize| &px[(y * 64 + x) * 4..(y * 64 + x) * 4 + 3];
    assert_eq!(at(10, 15), &REGION, "the outline is drawn");
    assert_eq!(at(30, 30), &[0, 0, 0], "outside stays untouched");
    assert!(at(25, 16)[0] > 0, "the inside is tinted");
    // a wide frame is scaled down
    let (_, w2, h2) = capture_png(vec![0; 1920 * 1080 * 4], 1920, 1080, None, None).unwrap();
    assert_eq!((w2, h2), (1280, 720));
}

fn deferred(frame: u64, shape: Option<Shape>) -> AddRequest {
    AddRequest { defer_capture: true, ..req(frame, shape) }
}

#[test]
fn a_deferred_note_is_written_at_once_and_its_capture_is_attached_later_without_a_revision() {
    let d = project("defer");
    let shape = Shape::Box { rect: Rect { x: 2.0, y: 2.0, width: 44.0, height: 14.0 } };
    let boom = |_: &str, _: u32| -> Result<Shot> { panic!("a deferred add must not capture") };
    // no capture runs on the request path (`boom` would panic); the bound is generous so a loaded runner cannot trip it
    let t = std::time::Instant::now();
    let v = add(&d, &Base::default(), &human(), &deferred(20, Some(shape)), &boom).unwrap();
    assert!(t.elapsed() < std::time::Duration::from_secs(5), "add took {:?}", t.elapsed());
    assert_eq!((v["capture"].as_str(), v["note"]["capture_status"].as_str()), (Some("pending"), Some("pending")));
    assert!(v["note"]["capture"].is_null() && v["note"]["element"].is_null() && !d.join("review/captures/n1.png").exists());
    assert_eq!(v["note"]["scene"]["id"], "a");
    let head = revision::Store::open(&d).unwrap().head().unwrap();
    assert_eq!(head, v["revision"].as_str().unwrap());

    let staged = capture_stage(&d, "n1", &fake_shoot).unwrap();
    let a = capture_attach(&d, &Base::default(), "n1", Ok(staged)).unwrap();
    assert_eq!((a["capture"].as_str(), a["note"]["element"]["id"].as_str()), (Some("attached"), Some("a/title")));
    assert!(a["note"]["capture_status"].is_null() && d.join("review/captures/n1.png").is_file());
    assert_eq!(revision::Store::open(&d).unwrap().head().unwrap(), head, "the attach records no revision");
    // a retry changes nothing; a note with no pending capture is not captured again
    assert_eq!(capture_attach(&d, &Base::default(), "n1", Err("late".into())).unwrap()["capture"], "attached");
    assert_eq!(code(&capture_stage(&d, "n1", &fake_shoot).err().unwrap()), "E_NOTE_CAPTURE_STATE");
    // the base a client took before the attach is still good: HEAD did not move
    let base = Base { rev: Some(head), tree: None };
    reply(&d, &base, &human(), "n1", "ok").unwrap();
    // and the reply's revision carries the capture
    let st = revision::Store::open(&d).unwrap();
    assert_eq!(st.head_tree().unwrap(), revision::tree_token(&d).unwrap());
}

#[test]
fn an_attach_against_a_stale_tree_is_a_conflict_and_writes_nothing() {
    let d = project("deferbase");
    add(&d, &Base::default(), &human(), &deferred(20, None), &fake_shoot).unwrap();
    let staged = capture_stage(&d, "n1", &fake_shoot).unwrap();
    let stale = Base { tree: Some(revision::tree_token(&d).unwrap()), rev: None };
    std::fs::write(d.join("scenes/b.html"), "<h1>edited outside</h1>").unwrap();
    let e = capture_attach(&d, &stale, "n1", Ok(staged)).unwrap_err();
    assert_eq!(code(&e), "E_REVISION_CONFLICT");
    assert_eq!(show(&d, "n1").unwrap()["note"]["capture_status"], "pending");
    assert!(!d.join("review/captures/n1.png").exists());
}

#[test]
fn a_failed_capture_is_recorded_and_the_note_survives() {
    let d = project("deferfail");
    add(&d, &Base::default(), &human(), &deferred(20, None), &fake_shoot).unwrap();
    let broken = |_: &str, _: u32| -> Result<Shot> { bail!("the browser did not start") };
    let e = format!("{:#}", capture_stage(&d, "n1", &broken).err().unwrap());
    let a = capture_attach(&d, &Base::default(), "n1", Err(e)).unwrap();
    assert_eq!(a["capture"], "failed");
    assert_eq!(a["note"]["capture_status"], "failed");
    assert!(a["note"]["capture_error"].as_str().unwrap().contains("the browser did not start"));
    assert_eq!(list(&d, None, false).unwrap()["counts"]["open"], 1, "the note is still open and listed");
    // a failed capture can be retried
    let staged = capture_stage(&d, "n1", &fake_shoot).unwrap();
    assert_eq!(capture_attach(&d, &Base::default(), "n1", Ok(staged)).unwrap()["capture"], "attached");
    assert!(show(&d, "n1").unwrap()["note"]["capture_error"].is_null());
}

#[test]
fn captures_attach_to_their_own_notes_in_any_order_and_a_changed_video_fails_the_capture() {
    let d = project("deferorder");
    for f in [10, 20, 30] {
        add(&d, &Base::default(), &human(), &deferred(f, None), &fake_shoot).unwrap();
    }
    // staged out of order: each lands on its own note, and ids and times stay as added
    for id in ["n3", "n1", "n2"] {
        let s = capture_stage(&d, id, &fake_shoot).unwrap();
        assert_eq!(capture_attach(&d, &Base::default(), id, Ok(s)).unwrap()["note"]["id"], id);
    }
    let l = list(&d, None, true).unwrap();
    let frames: Vec<u64> = l["notes"].as_array().unwrap().iter().map(|n| n["time"]["frame"].as_u64().unwrap()).collect();
    assert_eq!(frames, [10, 20, 30]);
    assert!(l["notes"].as_array().unwrap().iter().all(|n| n["capture"]["path"].is_string() && n["capture_status"].is_null()));
    // the video changes after a note was added: its capture would show another frame, so it fails
    add(&d, &Base::default(), &human(), &deferred(40, None), &fake_shoot).unwrap();
    std::fs::write(d.join("scenes/a.html"), "<h1 data-mosio-id=\"a/title\">Changed</h1>").unwrap();
    let s = capture_stage(&d, "n4", &fake_shoot).unwrap();
    let a = capture_attach(&d, &Base::default(), "n4", Ok(s)).unwrap();
    assert_eq!(a["capture"], "failed");
    assert!(a["note"]["capture_error"].as_str().unwrap().contains("video changed"));
}

#[test]
fn add_list_reply_resolve_go_through_revisions() {
    let d = project("flow");
    let head0 = revision::Store::open(&d).unwrap().head().unwrap();
    let shape = Shape::Box { rect: Rect { x: 2.0, y: 2.0, width: 44.0, height: 14.0 } };
    let v = add(&d, &Base::default(), &human(), &req(20, Some(shape)), &fake_shoot).unwrap();
    let n = &v["note"];
    assert_eq!((n["id"].as_str(), n["status"].as_str(), n["element"]["id"].as_str()), (Some("n1"), Some("open"), Some("a/title")));
    assert_eq!(n["element"]["at"], "scenes/a.html:1");
    assert_eq!(
        (n["time"]["frame"].clone(), n["time"]["time_s"].clone(), n["scene"]["id"].clone()),
        (json!(20), json!(0.666667), json!("a"))
    );
    assert_eq!(n["revision"]["id"], head0);
    assert_eq!(n["author"], json!({ "kind": "human", "id": "ana" }));
    assert!(d.join("review/captures/n1.png").is_file() && d.join(NOTES_FILE).is_file());
    // versioned: HEAD moved, the tree is clean again and the revision carries the author
    let st = revision::Store::open(&d).unwrap();
    assert_ne!(st.head().unwrap(), head0);
    assert_eq!(st.head_tree().unwrap(), revision::tree_token(&d).unwrap());
    assert_eq!(st.load(v["revision"].as_str().unwrap()).unwrap().author.unwrap().id, "ana");

    add(&d, &Base::default(), &human(), &AddRequest { end_frame: Some(80), ..req(55, None) }, &fake_shoot).unwrap();
    let l = list(&d, None, false).unwrap();
    assert_eq!(l["counts"], json!({ "open": 2, "resolved": 0, "wont-fix": 0 }));
    assert_eq!(l["notes"][1]["scene"], "b", "frame 55 is inside the transition: the incoming scene");
    assert_eq!(l["notes"][1]["end_time_s"], json!(2.666667));

    let agent = CommitMeta { author: Some(Author { kind: "agent".into(), id: "claude".into() }), ..Default::default() };
    let r = reply(&d, &Base::default(), &agent, "n1", "Shortening the title now").unwrap();
    assert_eq!(r["note"]["replies"][0]["author"]["kind"], "agent");
    let e = resolve(&d, &Base::default(), &agent, "n1", "nope", Status::Resolved, None).unwrap_err();
    assert_eq!(code(&e), "E_NOTE_REVISION");
    let fix = revision::Store::open(&d).unwrap().head().unwrap();
    let r = resolve(&d, &Base::default(), &agent, "n1", &fix[..8], Status::Resolved, Some("Done")).unwrap();
    assert_eq!((r["note"]["status"].as_str(), r["note"]["resolution"]["revision"].as_str()), (Some("resolved"), Some(fix.as_str())));
    assert_eq!(r["note"]["replies"].as_array().unwrap().len(), 2);
    assert_eq!(code(&resolve(&d, &Base::default(), &agent, "n1", "HEAD", Status::WontFix, None).unwrap_err()), "E_NOTE_CLOSED");
    // a closed note opens again; a label given at add time is kept on the note
    assert_eq!(code(&reopen(&d, &Base::default(), &human(), "n2").unwrap_err()), "E_NOTE_OPEN");
    let re = reopen(&d, &Base::default(), &human(), "n1").unwrap();
    assert_eq!((re["note"]["status"].as_str(), re["note"]["resolution"].is_null()), (Some("open"), true));
    resolve(&d, &Base::default(), &agent, "n1", "HEAD", Status::Resolved, None).unwrap();
    let l = list(&d, Some(Status::Open), false).unwrap();
    assert_eq!((l["notes"].as_array().unwrap().len(), l["counts"]["resolved"].clone()), (1, json!(1)));
    let all = list(&d, None, false).unwrap();
    assert_eq!(all["notes"][0]["id"], "n2", "open notes come first");
    let s = show(&d, "n1").unwrap();
    assert_eq!((s["source"]["at"].as_str(), s["note"]["status"].as_str()), (Some("scenes/a.html:1"), Some("resolved")));
    assert_eq!(code(&show(&d, "n9").unwrap_err()), "E_NOTE_NOT_FOUND");
    let lab = add(&d, &Base::default(), &human(), &AddRequest { label: Some("Musik".into()), ..req(5, None) }, &fake_shoot).unwrap();
    assert_eq!(lab["note"]["label"], "Musik");
    // a kind and drawings are kept on the note and survive a list; a bad kind or drawing is refused
    let drawings = json!([
        { "type": "rect", "color": "#ff4d6d", "x": 10.0, "y": 20.0, "width": 300.0, "height": 90.0 },
        { "type": "arrow", "color": "#2f6bff", "from": { "x": 1.0, "y": 2.0 }, "to": { "x": 300.0, "y": 400.0 } },
        { "type": "pen", "color": "#ffd24d", "points": [{ "x": 1.0, "y": 1.0 }, { "x": 5.0, "y": 9.0 }] }
    ]);
    let dr = add(
        &d,
        &Base::default(),
        &human(),
        &AddRequest { kind: Some("transition".into()), drawings: Some(drawings.clone()), ..req(6, None) },
        &fake_shoot,
    )
    .unwrap();
    assert_eq!(dr["note"]["kind"], "transition");
    assert_eq!(dr["note"]["drawings"], drawings);
    let id = dr["note"]["id"].as_str().unwrap().to_string();
    assert_eq!(show(&d, &id).unwrap()["note"]["drawings"], drawings);
    assert!(add(&d, &Base::default(), &human(), &AddRequest { kind: Some("nope".into()), ..req(7, None) }, &fake_shoot).is_err());
    assert!(
        add(
            &d,
            &Base::default(),
            &human(),
            &AddRequest {
                drawings: Some(json!([{ "type": "rect", "color": "red", "x": 0, "y": 0, "width": 1, "height": 1 }])),
                ..req(7, None)
            },
            &fake_shoot
        )
        .is_err()
    );
}

#[test]
fn stale_bases_are_conflicts_and_bad_input_writes_nothing() {
    let d = project("guard");
    let stale = Base { tree: Some(revision::tree_token(&d).unwrap()), rev: None };
    std::fs::write(d.join("scenes/b.html"), "<h1 data-mosio-id=\"b/title\">Changed</h1>").unwrap();
    let e = add(&d, &stale, &human(), &req(5, None), &fake_shoot).unwrap_err();
    assert!(e.chain().any(|x| x.downcast_ref::<revision::Conflict>().is_some()), "{e:#}");
    assert!(!d.join(NOTES_FILE).exists());
    let bad = [
        add(&d, &Base::default(), &human(), &req(110, None), &fake_shoot),
        add(&d, &Base::default(), &human(), &AddRequest { text: "  ".into(), ..req(5, None) }, &fake_shoot),
        add(&d, &Base::default(), &human(), &AddRequest { end_frame: Some(5), ..req(5, None) }, &fake_shoot),
        add(&d, &Base::default(), &human(), &req(5, Some(Shape::Stroke { points: vec![] })), &fake_shoot),
    ];
    for r in bad {
        assert!(r.is_err());
    }
    assert!(!d.join(NOTES_FILE).exists(), "nothing is written for a refused note");
    revision::guarded(&d, &Base::default(), |st| st.commit("clean")).unwrap();
    // a capture failure leaves nothing behind either
    let e = add(&d, &Base::default(), &human(), &req(5, None), &|_, _| bail!("no browser")).unwrap_err();
    assert!(format!("{e:#}").contains("E_NOTE_CAPTURE"), "{e:#}");
    assert!(!d.join(NOTES_FILE).exists());
}

#[test]
fn notes_without_a_capture_keep_the_scene_and_unknown_fields_survive() {
    let d = project("nocap");
    let mut r = req(5, Some(Shape::Point { at: Pt { x: 5.0, y: 5.0 } }));
    r.capture = false;
    let v = add(&d, &Base::default(), &human(), &r, &fake_shoot).unwrap();
    assert!(v["note"]["capture"].is_null() && v["note"]["element"].is_null());
    assert_eq!(v["note"]["scene"], json!({ "id": "a", "frame": 5 }));
    assert!(!d.join("review/captures").exists());
    // a field from a newer writer is kept
    let mut text = std::fs::read_to_string(d.join(NOTES_FILE)).unwrap();
    text = text.replacen("\"status\": \"open\"", "\"status\": \"open\", \"priority\": \"high\"", 1);
    std::fs::write(d.join(NOTES_FILE), text).unwrap();
    revision::guarded(&d, &Base::default(), |st| st.commit("external")).unwrap();
    reply(&d, &Base::default(), &human(), "n1", "ok").unwrap();
    assert!(std::fs::read_to_string(d.join(NOTES_FILE)).unwrap().contains("\"priority\": \"high\""));
    std::fs::write(d.join(NOTES_FILE), r#"{"schema":"mosio.notes/9","notes":[]}"#).unwrap();
    assert_eq!(code(&load(&d).unwrap_err()), "E_NOTES_SCHEMA");
}

#[cfg(unix)] // plants a symlink, FIFO or Unix mode
#[test]
fn a_link_in_place_of_the_review_directory_is_refused() {
    let d = project("link");
    let out = std::env::temp_dir().join(format!("mosio-notes-outside-{}", std::process::id()));
    std::fs::create_dir_all(&out).unwrap();
    std::os::unix::fs::symlink(&out, d.join("review")).unwrap();
    let r = add(&d, &Base::default(), &human(), &req(5, None), &fake_shoot);
    assert!(r.is_err());
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0, "nothing is written through the link");
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn drawing_is_bounded_by_the_canvas_not_by_the_coordinates() {
    let huge = Shape::Box { rect: Rect { x: -50_000.0, y: -50_000.0, width: 100_000.0, height: 100_000.0 } };
    huge.validate().unwrap();
    let fit = huge.fit(1920.0, 1080.0).unwrap();
    assert_eq!(fit, Shape::Box { rect: Rect { x: 0.0, y: 0.0, width: 1920.0, height: 1080.0 } });
    assert!(Shape::Box { rect: Rect { x: 5000.0, y: 0.0, width: 10.0, height: 10.0 } }.fit(1920.0, 1080.0).is_err(), "entirely outside");
    // the worst strokes: 2000 points zig-zagging across the canvas are refused by their travel, the longest allowed is cheap
    let zig: Vec<Pt> =
        (0..2000).map(|i| Pt { x: if i % 2 == 0 { 0.0 } else { 1920.0 }, y: if i % 2 == 0 { 0.0 } else { 1080.0 } }).collect();
    assert!(Shape::Stroke { points: zig }.fit(1920.0, 1080.0).is_err());
    let ok: Vec<Pt> = (0..17).map(|i| Pt { x: f64::from(i % 2) * 1920.0, y: f64::from(i % 2) * 1080.0 }).collect();
    let t0 = std::time::Instant::now();
    let s = Shape::Stroke { points: ok }.fit(1920.0, 1080.0).unwrap();
    let (png, w, h) = capture_png(vec![0; 1920 * 1080 * 4], 1920, 1080, Some(&s), None).unwrap();
    capture_png(vec![0; 1920 * 1080 * 4], 1920, 1080, Some(&fit), None).unwrap();
    capture_png(
        vec![0; 1920 * 1080 * 4],
        1920,
        1080,
        Some(&Shape::Arrow { from: Pt { x: 0.0, y: 0.0 }, to: Pt { x: 1920.0, y: 1080.0 } }),
        None,
    )
    .unwrap();
    assert!((w, h) == (1280, 720) && !png.is_empty());
    assert!(t0.elapsed().as_secs() < 30, "drawing took {:?}", t0.elapsed());
    // an unclamped box would be 4e10 pixel visits; the drawing itself is bounded too
    let mut px = vec![0u8; 64 * 36 * 4];
    let t1 = std::time::Instant::now();
    draw_region(&mut px, 64, 36, &huge, Some(&Rect { x: -1e9, y: -1e9, width: 2e9, height: 2e9 }));
    assert!(t1.elapsed().as_secs() < 5);
}

#[test]
fn the_document_has_size_and_count_caps_and_stays_readable_at_the_limit() {
    let d = project("caps");
    add(&d, &Base::default(), &human(), &req(5, None), &fake_shoot).unwrap();
    let long = "x".repeat(MAX_REPLY_TEXT);
    assert_eq!(code(&reply(&d, &Base::default(), &human(), "n1", &(long.clone() + "y")).unwrap_err()), "E_NOTE_TEXT");
    for _ in 0..MAX_REPLIES {
        reply(&d, &Base::default(), &human(), "n1", &long).unwrap();
    }
    assert_eq!(code(&reply(&d, &Base::default(), &human(), "n1", "one more").unwrap_err()), "E_NOTES_LIMIT");
    assert_eq!(
        code(&resolve(&d, &Base::default(), &human(), "n1", "HEAD", Status::Resolved, Some("closing")).unwrap_err()),
        "E_NOTES_LIMIT"
    );
    resolve(&d, &Base::default(), &human(), "n1", "HEAD", Status::Resolved, None).unwrap();
    // fill the document with maximal notes until the byte cap refuses the write; it is never written past the cap
    let mut doc = load(&d).unwrap();
    let big = doc.notes[0].clone();
    // The largest document that still renders, found by bisection (each render serialises the whole document): first
    // the note count, then the replies of one last note, so the headroom left under the cap is smaller than one reply.
    let proto = doc.clone();
    let with = |n: usize, replies: usize| {
        let mut d = proto.clone();
        d.notes.truncate(1);
        for i in 2..=n {
            let mut x = big.clone();
            x.id = format!("n{i}");
            if i == n {
                x.replies.truncate(replies);
            }
            d.notes.push(x);
        }
        d
    };
    let mut hi = 2usize; // a note count that no longer renders
    while render_doc(&with(hi, usize::MAX)).is_ok() {
        hi *= 2;
        assert!(hi <= 1024, "the cap must bind");
    }
    let (mut lo, mut hi) = (1usize, hi); // with(lo) renders, with(hi) does not
    while hi - lo > 1 {
        let mid = usize::midpoint(lo, hi);
        if render_doc(&with(mid, usize::MAX)).is_ok() {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let n = lo + 1; // one more note, with as many replies as still fit
    let (mut rlo, mut rhi) = (0usize, big.replies.len() + 1);
    while rhi - rlo > 1 {
        let mid = usize::midpoint(rlo, rhi);
        if render_doc(&with(n, mid)).is_ok() {
            rlo = mid;
        } else {
            rhi = mid;
        }
    }
    doc = with(n, rlo);
    let bytes = render_doc(&doc).unwrap();
    assert!(bytes.len() <= MAX_DOC_BYTES && (bytes.len() as u64) < MAX_FILE_BYTES);
    std::fs::write(d.join(NOTES_FILE), &bytes).unwrap();
    revision::guarded(&d, &Base::default(), |st| st.commit("full")).unwrap();
    assert_eq!(load(&d).unwrap().notes.len(), doc.notes.len(), "a maximal document is still readable");
    let mut refused = None;
    for _ in 0..200 {
        if let Err(e) = add(&d, &Base::default(), &human(), &req(6, None), &fake_shoot) {
            refused = Some(code(&e));
            break;
        }
    }
    assert_eq!(refused.as_deref(), Some("E_NOTES_LIMIT"), "the byte cap binds before 500 notes");
    assert!(list(&d, None, false).is_ok(), "the document is still readable after the refusal");
    assert!(std::fs::metadata(d.join(NOTES_FILE)).unwrap().len() as usize <= MAX_DOC_BYTES);
}

#[test]
fn a_note_write_is_refused_while_the_project_has_other_uncommitted_changes() {
    let d = project("dirty");
    std::fs::write(d.join("scenes/a.html"), "<h1 data-mosio-id=\"a/title\">edited</h1>").unwrap();
    assert_eq!(code(&add(&d, &Base::default(), &human(), &req(5, None), &fake_shoot).unwrap_err()), "E_NOTES_DIRTY");
    assert!(!d.join(NOTES_FILE).exists());
    revision::guarded(&d, &Base::default(), |st| st.commit("edit")).unwrap();
    add(&d, &Base::default(), &human(), &req(5, None), &fake_shoot).unwrap();
    std::fs::write(d.join("scenes/b.html"), "x").unwrap();
    assert_eq!(code(&reply(&d, &Base::default(), &human(), "n1", "hi").unwrap_err()), "E_NOTES_DIRTY");
}

#[cfg(unix)] // plants a symlink, FIFO or Unix mode
#[test]
fn hand_edited_ids_and_capture_paths_are_not_trusted() {
    let d = project("ids");
    add(&d, &Base::default(), &human(), &req(5, None), &fake_shoot).unwrap();
    let text = std::fs::read_to_string(d.join(NOTES_FILE)).unwrap();
    for bad in ["n18446744073709551615", "x1", "n", "n1234567890"] {
        std::fs::write(d.join(NOTES_FILE), text.replacen("\"id\": \"n1\"", &format!("\"id\": \"{bad}\""), 1)).unwrap();
        assert_eq!(code(&load(&d).unwrap_err()), "E_NOTES_FORMAT", "{bad}");
    }
    for p in [
        "review/captures/n1.png",
        "../mosio.json",
        ".env",
        "review/captures/../../mosio.json",
        "review/captures/n1.png/x",
        "review/captures/nx.png",
    ] {
        assert_eq!(valid_capture_path(p), p == "review/captures/n1.png", "{p}");
    }
    std::fs::create_dir_all(d.join("review/captures")).unwrap();
    std::fs::write(d.join("review/captures/n1.png"), b"not a png").unwrap();
    assert_eq!(code(&read_capture(&d, "review/captures/n1.png").unwrap_err()), "E_NOTE_CAPTURE");
    std::fs::remove_file(d.join("review/captures/n1.png")).unwrap();
    std::os::unix::fs::symlink(d.join("mosio.json"), d.join("review/captures/n1.png")).unwrap();
    assert_eq!(code(&read_capture(&d, "review/captures/n1.png").unwrap_err()), "E_NOTE_CAPTURE");
    assert_eq!(code(&read_capture(&d, ".env").unwrap_err()), "E_NOTE_CAPTURE");
}

#[test]
fn a_project_without_a_revision_gets_no_notes_until_its_first_commit() {
    let d = project("norev");
    std::fs::remove_dir_all(d.join(".mosio")).unwrap();
    assert_eq!(code(&add(&d, &Base::default(), &human(), &req(5, None), &fake_shoot).unwrap_err()), "E_NOTES_NO_REVISION");
    assert!(!d.join(NOTES_FILE).exists());
    revision::guarded(&d, &Base::default(), |st| st.commit("first")).unwrap();
    add(&d, &Base::default(), &human(), &req(5, None), &fake_shoot).unwrap();
}

#[test]
fn a_rollback_keeps_the_notes_and_their_captures() {
    let d = project("keeprollback");
    let first = revision::guarded(&d, &Base::default(), |st| Ok(st.head().unwrap())).unwrap();
    std::fs::write(d.join("scenes/a.html"), "<h1 data-mosio-id=\"a/title\">Changed</h1>").unwrap();
    revision::guarded(&d, &Base::default(), |st| st.commit("v2")).unwrap();
    add(&d, &Base::default(), &human(), &req(20, None), &fake_shoot).unwrap();
    let notes = std::fs::read(d.join(NOTES_FILE)).unwrap();
    let png = std::fs::read(d.join("review/captures/n1.png")).unwrap();
    let (rev, _) = revision::guarded(&d, &Base::default(), |st| st.rollback(&first, &CommitMeta::default())).unwrap();
    assert!(std::fs::read_to_string(d.join("scenes/a.html")).unwrap().contains("Hello"), "the video is back at v1");
    assert_eq!(std::fs::read(d.join(NOTES_FILE)).unwrap(), notes, "notes.json is as it was");
    assert_eq!(std::fs::read(d.join("review/captures/n1.png")).unwrap(), png, "the capture is still there");
    assert_eq!(list(&d, None, false).unwrap()["notes"].as_array().unwrap().len(), 1);
    assert_eq!(rev.message, format!("rollback to {first}"));
    assert!(
        rev.files.contains_key(NOTES_FILE) && rev.files.contains_key("review/captures/n1.png"),
        "the rollback revision holds the notes"
    );
}

#[test]
fn an_undo_keeps_the_notes_and_their_captures() {
    let d = project("keepundo");
    add(&d, &Base::default(), &human(), &req(20, None), &fake_shoot).unwrap();
    let notes = std::fs::read(d.join(NOTES_FILE)).unwrap();
    let u = revision::guarded(&d, &Base::default(), |st| crate::takes::undo(st, None, &human())).unwrap();
    assert_eq!(u["undone"], "commit");
    assert_eq!(std::fs::read(d.join(NOTES_FILE)).unwrap(), notes, "undoing the note's own revision does not delete the note");
    assert!(d.join("review/captures/n1.png").exists());
}

#[test]
fn a_human_note_is_deleted_with_its_capture_and_comes_back_on_restore() {
    let d = project("delete");
    let shape = Some(Shape::Point { at: Pt { x: 5.0, y: 5.0 } });
    add(&d, &Base::default(), &human(), &req(5, shape), &fake_shoot).unwrap();
    add(&d, &Base::default(), &human(), &req(7, None), &fake_shoot).unwrap();
    assert!(d.join("review/captures/n1.png").is_file());
    let head0 = revision::Store::open(&d).unwrap().head().unwrap();
    let r = delete(&d, &Base::default(), &human(), "n1").unwrap();
    assert_eq!(r["note"]["id"], "n1");
    assert!(!d.join("review/captures/n1.png").exists(), "the capture goes with the note");
    assert_eq!(list(&d, None, false).unwrap()["notes"].as_array().unwrap().len(), 1);
    let st = revision::Store::open(&d).unwrap();
    assert_ne!(st.head().unwrap(), head0, "a delete records a revision");
    assert_eq!(st.head_tree().unwrap(), revision::tree_token(&d).unwrap());
    assert_eq!(code(&delete(&d, &Base::default(), &human(), "n1").unwrap_err()), "E_NOTE_NOT_FOUND");

    // undo: the same id and time come back, the capture is pending (taken again)
    let back = restore(&d, &Base::default(), &human(), &r["note"]).unwrap();
    assert_eq!(
        (back["note"]["id"].as_str(), back["note"]["created"].clone(), back["capture"].as_str()),
        (Some("n1"), r["note"]["created"].clone(), Some("pending"))
    );
    assert_eq!(code(&restore(&d, &Base::default(), &human(), &r["note"]).unwrap_err()), "E_NOTE_EXISTS");
    let staged = capture_stage(&d, "n1", &fake_shoot).unwrap();
    capture_attach(&d, &Base::default(), "n1", Ok(staged)).unwrap();
    assert!(d.join("review/captures/n1.png").is_file());
    // a new note does not reuse a restored id
    assert_eq!(add(&d, &Base::default(), &human(), &req(9, None), &fake_shoot).unwrap()["note"]["id"], "n3");
}

#[test]
fn an_agents_note_or_a_note_an_agent_answered_is_not_deleted() {
    let d = project("deleterules");
    let agent = CommitMeta { author: Some(Author { kind: "agent".into(), id: "claude".into() }), ..Default::default() };
    add(&d, &Base::default(), &human(), &req(5, None), &fake_shoot).unwrap();
    add(&d, &Base::default(), &agent, &req(6, None), &fake_shoot).unwrap();
    assert_eq!(code(&delete(&d, &Base::default(), &human(), "n2").unwrap_err()), "E_NOTE_DELETE");
    // a person's own reply does not block the delete, an agent's does
    reply(&d, &Base::default(), &human(), "n1", "also this").unwrap();
    reply(&d, &Base::default(), &agent, "n1", "on it").unwrap();
    assert_eq!(code(&delete(&d, &Base::default(), &human(), "n1").unwrap_err()), "E_NOTE_DELETE");
    assert_eq!(list(&d, None, false).unwrap()["notes"].as_array().unwrap().len(), 2, "nothing was removed");
    // an agent cannot be restored as a person
    let mut n = load(&d).unwrap().notes[1].clone();
    n.id = "n9".into();
    assert_eq!(code(&restore(&d, &Base::default(), &human(), &serde_json::to_value(&n).unwrap()).unwrap_err()), "E_NOTE_RESTORE");
}

#[test]
fn a_supplied_element_and_capture_are_stored_without_a_browser() {
    let d = project("supplied");
    let no_shoot = |_: &str, _: u32| -> Result<Shot> { panic!("no browser may be started") };
    let (png, _, _) = capture_png(vec![9; 64 * 36 * 4], 64, 36, None, None).unwrap();
    let sup = |png: Option<Vec<u8>>| Supplied { element: Some(("a/title".into(), Rect { x: 1.0, y: 2.0, width: 30.0, height: 8.0 })), png };
    let r = add(&d, &Base::default(), &human(), &AddRequest { supplied: Some(sup(Some(png.clone()))), ..req(5, None) }, &no_shoot).unwrap();
    assert_eq!(r["capture"], "attached");
    assert_eq!(r["note"]["element"]["id"], "a/title");
    assert_eq!((r["note"]["capture"]["width"].as_u64(), r["note"]["capture"]["height"].as_u64()), (Some(64), Some(36)));
    let id = r["note"]["id"].as_str().unwrap();
    assert_eq!(std::fs::read(d.join(CAPTURES_DIR).join(format!("{id}.png"))).unwrap(), png);
    // not a PNG, and too big: refused, nothing written
    let bad = add(
        &d,
        &Base::default(),
        &human(),
        &AddRequest { supplied: Some(sup(Some(b"GIF89a....................".to_vec()))), ..req(6, None) },
        &no_shoot,
    );
    assert_eq!(code(&bad.unwrap_err()), "E_NOTE_CAPTURE");
    let big = vec![0u8; MAX_SUPPLIED_PNG + 1];
    assert_eq!(code(&png_size(&big).unwrap_err()), "E_NOTE_CAPTURE");
}
