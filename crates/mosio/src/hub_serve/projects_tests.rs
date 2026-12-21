//! The project and history read API (`hub_projects.rs`) behind the Hub's auth.

use super::tests::{get_json, start_in, start_with_issuer, token};
use super::*;
use crate::revision::{self, Author, Base, CommitMeta};
use crate::sync::PushOpts;

/// A project in the Hub's store at `root/projects/{owner}/{name}`: three revisions on `main` (the middle one tagged `v1`)
/// and a second take. Returns the revision ids, oldest first.
fn seed(root: &Path, owner: &str, name: &str) -> Vec<String> {
    let work = tempfile::tempdir().unwrap();
    let d = work.path();
    std::fs::create_dir_all(d.join("scenes")).unwrap();
    std::fs::write(d.join("mosio.json"), "{\"mosio\":1}").unwrap();
    let mut ids = Vec::new();
    for (i, text) in ["one", "two", "three"].iter().enumerate() {
        std::fs::write(d.join("scenes/a.html"), format!("<h1 data-mosio-id=\"a/t\">{text}</h1>")).unwrap();
        let meta = CommitMeta {
            author: Some(Author::parse("human:ana@example.com").unwrap()),
            prompt: vec![format!("make it say {text}")],
            model: Some("claude-sonnet-4-5".into()),
            ..CommitMeta::default()
        };
        let rev = revision::guarded(d, &Base::default(), |st| {
            revision::note_op(st.dir(), json!({ "op": "set_text", "id": "a/t" }))?;
            Ok(st.commit_with(text, &meta)?.0)
        })
        .unwrap();
        if i == 1 {
            revision::guarded(d, &Base::default(), |st| crate::takes::tag_add(st, "v1", Some(&rev.id))).unwrap();
        }
        ids.push(rev.id);
    }
    revision::guarded(d, &Base::default(), |st| crate::takes::take_new(st, "alt", None, None, None, false, &CommitMeta::default()))
        .unwrap();
    let store = root.join("projects").join(owner).join(name);
    crate::remote::remote_add(d, "origin", &store.to_string_lossy()).unwrap();
    crate::sync::push(d, None, None, &PushOpts::default()).unwrap();
    crate::sync::push(d, None, Some("alt"), &PushOpts::default()).unwrap();
    ids
}

fn render_of(root: &Path, id: &str, project: &str, revision: &str, state: &str, share: &str, comments: usize) {
    let d = root.join("renders").join(id);
    std::fs::create_dir_all(&d).unwrap();
    let (owner, project) = project.split_once('/').unwrap();
    let job = json!({ "id": id, "owner": owner, "project": project, "revision": revision, "priority": "preview", "quality": "draft",
        "state": state, "requested_by": "ana", "created_at": 1_800_000_000u64, "share": share, "frames": 90, "fps": 30.0 });
    std::fs::write(d.join("job.json"), job.to_string()).unwrap();
    let c = json!({ "id": "c1", "name": "Budi", "text": "ok", "frame": 1, "time_s": 0.03, "at": 1_800_000_001u64 });
    std::fs::write(d.join("comments.jsonl"), format!("{c}\n").repeat(comments)).unwrap();
}

fn revs(v: &Value) -> Vec<String> {
    v["revisions"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap().to_string()).collect()
}

#[test]
fn projects_and_their_history_are_readable_by_those_who_may_read_them() {
    let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
    let root = tempfile::tempdir().unwrap();
    let ids = seed(root.path(), "acme", "promo");
    seed(root.path(), "beta", "secret");
    let share = "0123456789abcdef0123456789abcdef";
    render_of(root.path(), "00000000000000a1", "acme/promo", &ids[1], "done", share, 2);
    render_of(root.path(), "00000000000000a2", "acme/promo", &ids[2], "failed", &"f".repeat(32), 0);
    let h = start_in(root, json!({}));
    let reader = token(&h, "budi", &["acme/promo=read"]);
    let stranger = token(&h, "eva", &["zeta/other=admin"]);
    let base = format!("{}/api/v1/projects", h.url);

    // the list: only what the token reads
    let (status, v) = get_json(&base, Some(&reader));
    assert_eq!(status, 200, "{v}");
    let p = &v["projects"];
    assert_eq!(p.as_array().unwrap().len(), 1, "{v}");
    assert_eq!((p[0]["owner"].as_str(), p[0]["name"].as_str(), p[0]["revisions"].as_u64()), (Some("acme"), Some("promo"), Some(3)));
    assert_eq!(
        (p[0]["head"]["id"].as_str(), p[0]["head"]["message"].as_str(), p[0]["head"]["take"].as_str()),
        (Some(ids[2].as_str()), Some("three"), Some("main"))
    );
    assert_eq!(p[0]["head"]["author"], "ana", "name only, no email");
    assert_eq!(p[0]["takes"], json!(["alt", "main"]));
    assert_eq!((p[0]["renders"].as_u64(), p[0]["last_render"]["id"].as_str()), (Some(2), Some("00000000000000a2")));
    assert_eq!(p[0]["last_render"]["share"], Value::Null, "a render that is not done has no link");
    assert_eq!(get_json(&base, Some(&stranger)).1["projects"], json!([]));
    assert_eq!(get_json(&base, None).0, 401);

    // history: newest first, renders attached to their revision, a page after `before`
    let rv = format!("{base}/acme/promo/revisions");
    let (status, v) = get_json(&rv, Some(&reader));
    assert_eq!(status, 200, "{v}");
    assert_eq!(
        (revs(&v), v["take"].as_str(), v["next_before"].clone()),
        (vec![ids[2].clone(), ids[1].clone(), ids[0].clone()], Some("main"), Value::Null)
    );
    let (r3, r2) = (&v["revisions"][0], &v["revisions"][1]);
    assert_eq!((r2["tags"].clone(), r2["parents"].clone(), r2["ops_count"].as_u64()), (json!(["v1"]), json!([ids[0]]), Some(1)));
    assert_eq!(
        (r2["prompt"].clone(), r2["model"].as_str(), r2["author"].as_str()),
        (json!(["make it say two"]), Some("claude-sonnet-4-5"), Some("ana"))
    );
    let render = &r2["renders"][0];
    assert_eq!(
        (render["state"].as_str(), render["share"].as_str(), render["comment_count"].as_u64()),
        (Some("done"), Some(share), Some(2))
    );
    assert_eq!((r3["renders"][0]["state"].as_str(), r3["renders"][0]["share"].clone()), (Some("failed"), Value::Null));
    assert!(!v.to_string().contains("example.com"), "no email leaves the Hub");
    let (_, p1) = get_json(&format!("{rv}?limit=2"), Some(&reader));
    assert_eq!((revs(&p1), p1["next_before"].as_str()), (vec![ids[2].clone(), ids[1].clone()], Some(ids[1].as_str())));
    let (_, p2) = get_json(&format!("{rv}?limit=2&before={}", ids[1]), Some(&reader));
    assert_eq!((revs(&p2), p2["next_before"].clone()), (vec![ids[0].clone()], Value::Null));
    assert_eq!(get_json(&format!("{rv}?take=alt"), Some(&reader)).1["take"], "alt");
    assert_eq!(get_json(&format!("{rv}?take=nope"), Some(&reader)).0, 404);
    assert_eq!(get_json(&format!("{rv}?before={}", "0".repeat(16)), Some(&reader)).0, 404);
    for bad in ["limit=0", "limit=101", "before=zz"] {
        assert_eq!(get_json(&format!("{rv}?{bad}"), Some(&reader)).0, 400, "{bad}");
    }

    // one revision: ops, files, and the diff against its first parent
    let (status, v) = get_json(&format!("{rv}/{}", ids[1]), Some(&reader));
    assert_eq!(status, 200, "{v}");
    assert_eq!((v["revision"]["id"].as_str(), v["revision"]["ops"][0]["op"].as_str()), (Some(ids[1].as_str()), Some("set_text")));
    assert!(v["files"].as_array().unwrap().iter().any(|f| f["path"] == "scenes/a.html" && f["bytes"].as_u64().unwrap() > 0), "{v}");
    assert_eq!((v["diff"]["from"].as_str(), v["diff"]["to"].as_str()), (Some(ids[0].as_str()), Some(ids[1].as_str())));
    let ch = v["diff"]["changes"].as_array().unwrap();
    assert!(ch.iter().any(|c| c["id"] == "a/t" && c["before"] == "one" && c["after"] == "two"), "{v}");
    let (_, first) = get_json(&format!("{rv}/{}", ids[0]), Some(&reader));
    assert_eq!(first["diff"]["from"], Value::Null);
    assert!(first["diff"]["changes"].as_array().unwrap().iter().any(|c| c["kind"] == "added"), "{first}");

    // a project the token cannot read, or does not exist, is the same 404
    for url in [
        format!("{base}/beta/secret/revisions"),
        format!("{base}/acme/nothing/revisions"),
        format!("{base}/beta/secret/revisions/{}", ids[0]),
    ] {
        let (status, v) = get_json(&url, Some(&reader));
        assert_eq!((status, v["code"].as_str()), (404, Some("E_HUB_NOT_FOUND")), "{url}");
    }
    assert_eq!(get_json(&format!("{rv}/{}", "0".repeat(16)), Some(&reader)).0, 404);
    assert_eq!(get_json(&rv, Some(&stranger)).0, 404);
    assert_eq!(get_json(&rv, None).0, 401);
}

#[test]
fn a_cloud_bearer_sees_only_its_own_namespace() {
    let _gate = crate::server::THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
    let verifier = TcpListener::bind("127.0.0.1:0").unwrap();
    let issuer = format!("http://{}/api/auth", verifier.local_addr().unwrap());
    let root = tempfile::tempdir().unwrap();
    let owner = |ws: &str| format!("cloud-{}", &blake3::hash(format!("{issuer}\0{ws}").as_bytes()).to_hex().as_str()[..32]);
    let (mine, theirs) = (owner("workspace-1"), owner("workspace-2"));
    let mine_ids = seed(root.path(), &mine, "promo");
    seed(root.path(), &theirs, "promo");
    seed(root.path(), "acme", "promo");
    let h = start_with_issuer(root, json!({}), Some(issuer));
    let stop = h.stop.clone();
    verifier.set_nonblocking(true).unwrap();
    let worker = std::thread::spawn(move || {
        while !stop.load(Ordering::SeqCst) {
            let Ok((mut stream, _)) = verifier.accept() else {
                std::thread::sleep(Duration::from_millis(2));
                continue;
            };
            let _ = stream.set_nonblocking(false);
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let Ok(Some(req)) = read_request(&mut reader, 8192) else { continue };
            let expires_at = SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() + 60;
            let reply = match req.auth.as_deref() {
                Some("Bearer cloud.workspace.reader") => json_resp(
                    200,
                    &json!({ "workspace_id": "workspace-1", "subject": "member-2", "write": false, "expires_at": expires_at }),
                ),
                _ => json_resp(401, &json!({ "error": "unauthorized" })),
            };
            let _ = write_resp(&mut stream, reply, false);
        }
    });
    let base = format!("{}/api/v1/projects", h.url);
    let tok = Some("cloud.workspace.reader");
    let (status, v) = get_json(&base, tok);
    assert_eq!(status, 200, "{v}");
    let owners: Vec<&str> = v["projects"].as_array().unwrap().iter().map(|p| p["owner"].as_str().unwrap()).collect();
    assert_eq!(owners, [mine.as_str()], "a read-only workspace bearer sees its own namespace, nobody else's");
    assert_eq!(get_json(&format!("{base}/{mine}/promo/revisions/{}", mine_ids[0]), tok).0, 200);
    for other in [theirs.as_str(), "acme"] {
        assert_eq!(get_json(&format!("{base}/{other}/promo/revisions"), tok).0, 404, "{other}");
        assert_eq!(get_json(&format!("{base}/{other}/promo/revisions/{}", mine_ids[0]), tok).0, 404, "{other}");
    }
    assert_eq!(get_json(&base, Some("cloud.workspace.invalid")).0, 401);
    drop(h);
    worker.join().unwrap();
}
