use super::*;
use crate::revision::CommitMeta;

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("mosio-gitb-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn png(n: u8) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n".to_vec();
    b.extend((0..2000u32).map(|i| (i as u8).wrapping_mul(n)));
    b
}

/// A project with media, two takes and a tag; returns its directory.
fn project(tag: &str) -> PathBuf {
    let d = tmp(tag).join("p");
    std::fs::create_dir_all(d.join("scenes")).unwrap();
    std::fs::create_dir_all(d.join("assets")).unwrap();
    std::fs::write(d.join("mosio.json"), "{\"mosio\":1}").unwrap();
    std::fs::write(d.join("scenes/a.html"), "<h1 data-mosio-id=\"a/t\">one</h1>").unwrap();
    std::fs::write(d.join("assets/logo.png"), png(3)).unwrap();
    let me = CommitMeta {
        author: Some(Author { kind: "agent".into(), id: "tester/1".into() }),
        prompt: vec!["make it \"warmer\"\nplease".into()],
        model: Some("model-x".into()),
        ..Default::default()
    };
    revision::guarded(&d, &Base::default(), |st| st.commit_with("first words", &me).map(|_| ())).unwrap();
    revision::note_op(&d, json!({ "op": "edit_text", "id": "a/t" })).unwrap();
    std::fs::write(d.join("scenes/a.html"), "<h1 data-mosio-id=\"a/t\">two</h1>").unwrap();
    revision::guarded(&d, &Base::default(), |st| st.commit("second").map(|_| ())).unwrap();
    revision::guarded(&d, &Base::default(), |st| {
        crate::takes::tag_add(st, "v1", None)?;
        crate::takes::take_new(st, "alt", None, Some("alt"), None, true, &CommitMeta::default())?;
        Ok(())
    })
    .unwrap();
    std::fs::write(d.join("scenes/a.html"), "<h1 data-mosio-id=\"a/t\">alt</h1>").unwrap();
    std::fs::write(d.join("assets/logo.png"), png(5)).unwrap();
    std::fs::write(d.join("scenes/b file.html"), "<p>space</p>").unwrap();
    revision::guarded(&d, &Base::default(), |st| st.commit("alt take").map(|_| ())).unwrap();
    d
}

fn opts(media: Media) -> ExportOpts {
    ExportOpts { refs: vec![], media, inline_cap: DEFAULT_INLINE_CAP, author_map: None }
}

fn g(repo: &Path, args: &[&str]) -> String {
    Git::detect().unwrap().text(Some(repo), args).unwrap()
}

fn trees(p: &Path) -> BTreeMap<String, String> {
    let st = Store::open(p).unwrap();
    let mut m = BTreeMap::new();
    for (n, tip) in refs::list_refs(p, "heads") {
        let mut cur = Some(tip);
        while let Some(id) = cur {
            let r = st.load_record(&id).unwrap();
            m.insert(r.id.clone(), r.tree.clone());
            cur = r.parents.first().cloned();
        }
        m.insert(format!("head:{n}"), refs::read_ref(p, "heads", &n).unwrap());
    }
    m
}

#[test]
fn export_is_a_normal_repository() {
    let p = project("normal");
    let out = tmp("normal-out").join("repo");
    let v = export(&p, &out, &opts(Media::Lfs)).unwrap();
    assert_eq!(v["new_commits"], 3);
    g(&out, &["fsck", "--strict", "--no-dangling"]);
    let branches = g(&out, &["for-each-ref", "--format=%(refname:short)", "refs/heads"]);
    assert_eq!(branches.lines().collect::<Vec<_>>(), ["alt", "main"]);
    assert_eq!(g(&out, &["tag"]), "v1");
    assert_eq!(g(&out, &["rev-list", "--count", "alt"]), "3");
    assert_eq!(g(&out, &["rev-list", "--count", "main"]), "2");
    assert_eq!(g(&out, &["rev-parse", "--abbrev-ref", "HEAD"]), "alt");
    // the working tree is checked out; media are pointers and the objects are where git-lfs looks
    let ptr = std::fs::read_to_string(out.join("assets/logo.png")).unwrap();
    let (oid, size) = parse_pointer(ptr.as_bytes()).unwrap();
    assert_eq!(size, png(5).len() as u64);
    assert_eq!(hex(&Sha256::digest(png(5))), oid);
    assert_eq!(std::fs::read(lfs_object_path(&out.join(".git"), &oid)).unwrap(), png(5));
    assert!(std::fs::read_to_string(out.join(".gitattributes")).unwrap().contains("*.png filter=lfs diff=lfs merge=lfs -text"));
    assert!(out.join("scenes/b file.html").is_file());
    // identity, date and trailers
    let log = g(&out, &["log", "--format=%an <%ae> %at %cn %H", "main"]);
    assert!(log.lines().all(|l| l.starts_with("Mosio <mosio@localhost> ")), "{log}");
    let first = g(&out, &["log", "--format=%B", "-1", "main~1"]);
    assert!(first.starts_with("first words\n\nMosio-Revision: "), "{first}");
    assert!(first.contains("Mosio-Author: agent:tester/1"));
    assert!(first.contains("Mosio-Model: model-x"));
    assert!(first.contains("Mosio-Prompt: \"make it \\\"warmer\\\"\\nplease\""));
    let tip = g(&out, &["log", "-1", "--format=%B", "main"]);
    assert!(tip.contains("Mosio-Op: {\"id\":\"a/t\",\"op\":\"edit_text\"}"), "{tip}");
    // with git-lfs installed, its own checks agree
    if Command::new("git").args(["lfs", "version"]).output().is_ok_and(|o| o.status.success()) {
        let o = Command::new("git").args(["-C"]).arg(&out).args(["lfs", "fsck"]).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }
}

#[test]
fn export_is_deterministic_idempotent_and_incremental() {
    let p = project("incr");
    let (a, b) = (tmp("incr-a").join("r"), tmp("incr-b").join("r"));
    export(&p, &a, &opts(Media::Lfs)).unwrap();
    export(&p, &b, &opts(Media::Lfs)).unwrap();
    let (ha, hb) = (g(&a, &["rev-parse", "main", "alt", "v1"]), g(&b, &["rev-parse", "main", "alt", "v1"]));
    assert_eq!(ha, hb, "the same revisions give the same commits");
    let again = export(&p, &a, &opts(Media::Lfs)).unwrap();
    assert_eq!(again["new_commits"], 0);
    assert_eq!(g(&a, &["rev-parse", "main", "alt", "v1"]), ha);
    // a new revision adds one commit and leaves the others alone
    std::fs::write(p.join("scenes/a.html"), "<h1 data-mosio-id=\"a/t\">more</h1>").unwrap();
    revision::guarded(&p, &Base::default(), |st| st.commit("more").map(|_| ())).unwrap();
    let v = export(&p, &a, &opts(Media::Lfs)).unwrap();
    assert_eq!(v["new_commits"], 1);
    assert_eq!(g(&a, &["rev-list", "--count", "alt"]), "4");
    assert_eq!(g(&a, &["rev-parse", "alt~1", "main", "v1"]).lines().count(), 3);
    g(&a, &["fsck", "--strict"]);
    // other options on the same repository are refused
    let e = export(&p, &a, &opts(Media::Exclude)).unwrap_err();
    assert!(format!("{e:#}").contains("E_GIT_EXPORT_SETTINGS"), "{e:#}");
    // a directory that is not an export is refused
    let other = tmp("incr-other");
    std::fs::write(other.join("keep.txt"), "x").unwrap();
    let e = export(&p, &other, &opts(Media::Lfs)).unwrap_err();
    assert!(format!("{e:#}").contains("E_GIT_EXPORT_DIR"), "{e:#}");
}

#[test]
fn export_then_import_gives_identical_trees_and_revision_ids() {
    for media in [Media::Lfs, Media::Inline] {
        let p = project(&format!("rt-{}", media.name()));
        let out = tmp(&format!("rt-out-{}", media.name())).join("r");
        export(&p, &out, &opts(media)).unwrap();
        let dst = tmp(&format!("rt-dst-{}", media.name())).join("q");
        let v = import(&dst, &out).unwrap();
        assert_eq!(v["new_revisions"], 3, "{v}");
        assert_eq!(v["placeholders"], 0);
        assert_eq!(trees(&p), trees(&dst), "{}", media.name());
        // tags, takes and the metadata that travels in trailers
        assert_eq!(refs::read_ref(&dst, "tags", "v1"), refs::read_ref(&p, "tags", "v1"));
        let (sp, sd) = (Store::open(&p).unwrap(), Store::open(&dst).unwrap());
        let id = refs::read_ref(&p, "heads", "main").unwrap();
        let id1 = sp.load_record(&id).unwrap().parents[0].clone();
        let (a, b) = (sp.load_record(&id1).unwrap(), sd.load_record(&id1).unwrap());
        assert_eq!((a.message, a.author, a.prompt, a.model, a.created_unix), (b.message, b.author, b.prompt, b.model, b.created_unix));
        assert_eq!(sp.load_record(&id).unwrap().ops, sd.load_record(&id).unwrap().ops);
        assert_eq!(
            sd.load(&refs::read_ref(&dst, "heads", "alt").unwrap()).unwrap().files,
            sp.load(&refs::read_ref(&p, "heads", "alt").unwrap()).unwrap().files
        );
        let fsck = crate::fsck::fsck(&dst, false).unwrap();
        assert_eq!(fsck["ok"], true, "{fsck}");
        // importing again changes nothing
        let v = import(&dst, &out).unwrap();
        assert_eq!((v["new_commits"].as_u64(), v["new_revisions"].as_u64()), (Some(0), Some(0)));
    }
}

#[test]
fn a_new_git_commit_imports_as_exactly_one_revision() {
    let p = project("inc-imp");
    let out = tmp("inc-imp-out").join("r");
    export(&p, &out, &opts(Media::Lfs)).unwrap();
    let dst = tmp("inc-imp-dst").join("q");
    import(&dst, &out).unwrap();
    let before = std::fs::read_dir(dst.join(".mosio/revs"))
        .unwrap()
        .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".json"))
        .count();
    std::fs::write(out.join("scenes/a.html"), "<h1 data-mosio-id=\"a/t\">from git</h1>").unwrap();
    g(&out, &["add", "-A"]);
    g(&out, &["-c", "user.name=Jane Dev", "-c", "user.email=jane@example.org", "commit", "-q", "-m", "edit in git"]);
    let v = import(&dst, &out).unwrap();
    assert_eq!((v["new_commits"].as_u64(), v["new_revisions"].as_u64()), (Some(1), Some(1)), "{v}");
    let after = std::fs::read_dir(dst.join(".mosio/revs"))
        .unwrap()
        .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".json"))
        .count();
    assert_eq!(after, before + 1);
    let st = Store::open(&dst).unwrap();
    let tip = st.load(&refs::read_ref(&dst, "heads", "alt").unwrap()).unwrap();
    assert_eq!(tip.message, "edit in git");
    assert_eq!(tip.author, Some(Author { kind: "human".into(), id: "Jane Dev".into() }));
    assert_eq!(
        String::from_utf8(st.cache().blobs().get(&tip.files["scenes/a.html"]).unwrap()).unwrap(),
        "<h1 data-mosio-id=\"a/t\">from git</h1>"
    );
    assert!(tip.files.contains_key("assets/logo.png"), "the lfs media is still there");
}

#[test]
fn exclude_writes_a_manifest_and_import_restores_or_flags_the_media() {
    let p = project("excl");
    let out = tmp("excl-out").join("r");
    export(&p, &out, &opts(Media::Exclude)).unwrap();
    assert!(!out.join("assets/logo.png").exists());
    let manifest: Value = serde_json::from_slice(&std::fs::read(out.join(MANIFEST_FILE)).unwrap()).unwrap();
    assert_eq!(manifest["media"][0]["path"], "assets/logo.png");
    assert!(std::fs::read_to_string(out.join(".gitignore")).unwrap().contains("/assets/logo.png"));
    g(&out, &["fsck", "--strict"]);
    // a fresh store has no media: placeholders
    let fresh = tmp("excl-fresh").join("q");
    let v = import(&fresh, &out).unwrap();
    assert_eq!(v["placeholders"], 2, "a fresh store has no media (two versions of the logo): {v}");
    let st = Store::open(&fresh).unwrap();
    let f = st.load(&refs::read_ref(&fresh, "heads", "alt").unwrap()).unwrap().files;
    let body = st.cache().blobs().get(&f["assets/logo.png"]).unwrap();
    assert!(placeholder::is_placeholder(&body));
    // the project's own store restores the real file
    let again = import(&p, &out).unwrap();
    assert_eq!(again["placeholders"], 0, "{again}");
}

#[test]
fn a_missing_lfs_object_stays_a_placeholder_that_check_finds() {
    let p = project("lfsmiss");
    let out = tmp("lfsmiss-out").join("r");
    export(&p, &out, &opts(Media::Lfs)).unwrap();
    std::fs::remove_dir_all(out.join(".git/lfs")).unwrap();
    let dst = tmp("lfsmiss-dst").join("q");
    let v = import(&dst, &out).unwrap();
    assert!(v["placeholders"].as_u64().unwrap() >= 1, "{v}");
    assert!(v["warnings"].as_array().unwrap().iter().any(|w| w["code"] == "W_GIT_LFS_MISSING"));
    // check out the imported tree: the pointer is a file `mosio check` flags
    let st = Store::open(&dst).unwrap();
    let rev = st.load(&refs::read_ref(&dst, "heads", "alt").unwrap()).unwrap();
    let w = tmp("lfsmiss-work");
    for (path, d) in &rev.files {
        std::fs::create_dir_all(w.join(path).parent().unwrap()).unwrap();
        std::fs::write(w.join(path), st.cache().blobs().get(d).unwrap()).unwrap();
    }
    assert_eq!(placeholder::find(&w), ["assets/logo.png"]);
}

#[test]
fn inline_refuses_media_over_the_cap_and_names_the_option() {
    let p = project("cap");
    let out = tmp("cap-out").join("r");
    let mut o = opts(Media::Inline);
    o.inline_cap = 100;
    let e = format!("{:#}", export(&p, &out, &o).unwrap_err());
    assert!(e.contains("E_GIT_INLINE_CAP") && e.contains("assets/logo.png") && e.contains("--media lfs"), "{e}");
}

#[test]
fn selected_refs_and_the_author_map_are_honoured() {
    let p = project("sel");
    let map = tmp("sel-map").join("authors.json");
    std::fs::write(&map, r#"{"agent:tester/1": "Tester Bot <bot@example.org>", "*": "Studio <studio@example.org>"}"#).unwrap();
    let out = tmp("sel-out").join("r");
    let mut o = opts(Media::Inline);
    o.refs = vec!["main".into()];
    o.author_map = Some(map);
    let v = export(&p, &out, &o).unwrap();
    assert_eq!(v["branches"].as_array().unwrap().len(), 1);
    assert_eq!(g(&out, &["tag"]), "");
    assert_eq!(g(&out, &["log", "--format=%an", "main"]).lines().collect::<Vec<_>>(), ["Studio", "Tester Bot"]);
    let e = export(&p, &tmp("sel-out2").join("r"), &ExportOpts { refs: vec!["nope".into()], ..opts(Media::Inline) }).unwrap_err();
    assert!(format!("{e:#}").contains("E_GIT_REF_UNKNOWN"));
}

#[test]
fn a_missing_git_is_a_clear_error() {
    let e = Git::with("/nonexistent/mosio-no-git".into()).err().unwrap();
    assert!(format!("{e:#}").starts_with("E_GIT_MISSING"), "{e:#}");
}

#[test]
fn generated_blocks_round_trip_and_leave_user_text_alone() {
    for user in ["", "a\n", "a", "a\n\nb\n"] {
        let t = with_block(user, "x\n");
        assert_eq!(strip_block(&t).as_deref(), Some(user), "{user:?}");
    }
    assert_eq!(strip_block("plain\n"), None);
}

#[test]
fn pointers_parse_and_odd_names_are_quoted() {
    let oid = "ab".repeat(32);
    assert_eq!(parse_pointer(lfs_pointer(&oid, 7).as_bytes()), Some((oid, 7)));
    assert_eq!(parse_pointer(b"hello"), None);
    assert_eq!(c_quote("a b.png"), "a b.png");
    assert_eq!(c_quote("a\"b\n"), "\"a\\\"b\\n\"");
    assert_eq!(ref_name("Feature/New Look").as_deref(), Some("feature-new-look"));
    assert_eq!(ref_name("---"), None);
    assert!(is_media("assets/a.PNG") && is_media("x.mp4") && !is_media("x.Mp4") && !is_media("scenes/a.html") && !is_media(".png"));
}

#[test]
fn branches_and_annotated_tags_of_a_plain_repository_import() {
    let r = tmp("plain").join("repo");
    std::fs::create_dir_all(r.join("scenes")).unwrap();
    let git = Git::detect().unwrap();
    git.out(Some(&r), &["init", "-q"]).unwrap();
    let commit = |m: &str| {
        git.out(Some(&r), &["add", "-A"]).unwrap();
        git.out(Some(&r), &["-c", "user.name=Ann", "-c", "user.email=a@example.org", "commit", "-q", "-m", m]).unwrap();
    };
    std::fs::write(r.join("mosio.json"), "{\"mosio\":1}").unwrap();
    commit("one");
    git.out(Some(&r), &["branch", "-M", "main"]).unwrap();
    git.out(Some(&r), &["-c", "user.name=Ann", "-c", "user.email=a@example.org", "tag", "-a", "-m", "release", "v1"]).unwrap();
    git.out(Some(&r), &["checkout", "-q", "-b", "Feature/X"]).unwrap();
    std::fs::write(r.join("scenes/a.html"), "<p>a</p>").unwrap();
    commit("two");
    git.out(Some(&r), &["checkout", "-q", "main"]).unwrap();
    std::fs::create_dir_all(r.join("scenes")).unwrap();
    std::fs::write(r.join("scenes/b.html"), "<p>b</p>").unwrap();
    commit("three");
    git.out(Some(&r), &["-c", "user.name=Ann", "-c", "user.email=a@example.org", "merge", "-q", "--no-ff", "-m", "merge", "Feature/X"])
        .unwrap();
    let dst = tmp("plain-dst").join("q");
    let v = import(&dst, &r).unwrap();
    assert_eq!(v["new_revisions"], 4, "{v}");
    let st = Store::open(&dst).unwrap();
    let main = st.load(&refs::read_ref(&dst, "heads", "main").unwrap()).unwrap();
    assert_eq!(main.parents.len(), 2, "the merge keeps both parents");
    assert!(main.files.contains_key("scenes/a.html") && main.files.contains_key("scenes/b.html"));
    assert!(refs::read_ref(&dst, "heads", "feature-x").is_some());
    assert!(refs::read_ref(&dst, "tags", "v1").is_some());
    assert_eq!(st.current_take(), "main");
}
