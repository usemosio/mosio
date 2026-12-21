//! The inline proxy reads plain project files only: never through a symlink, never a text playlist.

use super::*;

#[test]
fn inline_proxy_never_reads_a_linked_file_or_a_playlist() {
    let t = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let d = t.path();
    write(
        d,
        "mosio.json",
        r#"{"mosio":0,"name":"t","width":10,"height":10,"fps":30,"assets":["assets/link.mp4","dir/private.mp4","assets/list.mp4","assets/ok.mp4"],"scenes":[]}"#,
    );
    std::fs::write(outside.path().join("private.mp4"), vec![b'v'; 1000]).unwrap();
    std::fs::create_dir_all(d.join("assets")).unwrap();
    std::os::unix::fs::symlink(outside.path().join("private.mp4"), d.join("assets/link.mp4")).unwrap();
    std::os::unix::fs::symlink(outside.path(), d.join("dir")).unwrap();
    write(d, "assets/list.mp4", &format!("#EXTM3U\n#EXTINF:1,\n{}\n", outside.path().join("private.mp4").display()));
    write(d, "assets/ok.mp4", &"o".repeat(1000));
    let probes = Arc::new(Mutex::new(Vec::<String>::new()));
    let p2 = probes.clone();
    let po = ProxyOptions {
        probe: Some(Arc::new(move |abs: &Path| {
            p2.lock().unwrap().push(abs.display().to_string());
            Ok(h264_1080(1e8))
        })),
        run: Some(Arc::new(|args: &[String]| std::fs::write(args.last().unwrap(), b"p"))),
        ..Default::default()
    };
    let o = PreviewOrigin::start_with(opts(d), PreviewExtra { inline_proxy: InlineProxyMode::On(po), on_blocked: None }).unwrap();
    // the links lead out of the project: no proxy is made of them, and the original is refused as before
    for rel in ["/assets/link.mp4", "/dir/private.mp4"] {
        let r = get(&o, rel);
        assert!(r.h("x-mosio-preview-proxy").is_none() && r.body.len() != 1000, "{rel}: {}", r.status);
    }
    get(&o, "/assets/list.mp4");
    // a plain file still gets its proxy
    assert!(wait_for(|| get(&o, "/assets/ok.mp4").h("x-mosio-preview-proxy").is_some()));
    let seen = probes.lock().unwrap().clone();
    assert!(seen.iter().all(|p| p.ends_with("assets/ok.mp4")), "{seen:?}");
}
