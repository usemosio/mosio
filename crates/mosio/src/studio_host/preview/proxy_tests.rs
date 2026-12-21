use super::*;

fn video(codec: &str, h: i64, alpha: bool) -> VideoInfo {
    VideoInfo { codec: codec.into(), width: h * 16 / 9, height: h, alpha }
}
fn info(size: f64, bitrate: f64, v: Option<VideoInfo>, a: Option<(&str, f64)>) -> MediaInfo {
    MediaInfo { size, duration_s: 10.0, bitrate, video: v, audio: a.map(|(c, b)| AudioInfo { codec: c.into(), bitrate: b }) }
}

#[test]
fn plans() {
    assert_eq!(plan_proxy(&info(1e6, 1e6, Some(video("h264", 720, false)), Some(("aac", 1e5)))), None);
    assert_eq!(plan_proxy(&info(1e8, 9e6, Some(video("h264", 1080, false)), None)), Some(ProxyPlan::VideoH264 { height: 720 }));
    assert_eq!(plan_proxy(&info(1e6, 1e6, Some(video("prores", 481, false)), None)), Some(ProxyPlan::VideoH264 { height: 480 }));
    assert_eq!(plan_proxy(&info(1e6, 1e6, Some(video("vp9", 720, true)), None)), None);
    assert_eq!(
        plan_proxy(&info(1e6, 1e6, Some(video("h264", 720, true)), None)),
        Some(ProxyPlan::VideoAlpha { height: 720, input_decoder: None })
    );
    assert_eq!(
        plan_proxy(&info(1e6, 1e6, Some(video("vp9", 1080, true)), None)),
        Some(ProxyPlan::VideoAlpha { height: 720, input_decoder: Some("libvpx-vp9") })
    );
    assert_eq!(
        plan_proxy(&info(1e6, 1e6, Some(video("h264", 720, false)), Some(("pcm_s16le", 0.0)))),
        Some(ProxyPlan::VideoH264 { height: 720 })
    );
    assert_eq!(plan_proxy(&info(1e5, 1e6, None, Some(("pcm_s16le", 0.0)))), None);
    assert_eq!(plan_proxy(&info(1e7, 1e6, None, Some(("pcm_s16le", 0.0)))), Some(ProxyPlan::AudioAac));
    assert_eq!(plan_proxy(&info(1e7, 1e6, None, Some(("mp3", 128_000.0)))), None);
    assert_eq!(plan_proxy(&info(1e7, 1e6, None, None)), None);
}

#[test]
fn key_matches_node() {
    // node: proxyKey("ab", proxyParams({kind:"video-h264",height:720,ext:"mp4",mime:"video/mp4"}, {video:{alpha:false}}))
    let i = info(1e8, 9e6, Some(video("h264", 1080, false)), None);
    let p = proxy_params(&ProxyPlan::VideoH264 { height: 720 }, &i);
    assert_eq!(p, r#"{"v":1,"plan":{"kind":"video-h264","height":720,"ext":"mp4","mime":"video/mp4"},"srcAlpha":false,"ab":"128k"}"#);
    assert_eq!(proxy_key("ab", &p).len(), 32);
}

#[test]
fn probe_json() {
    let j = r#"{"streams":[{"codec_type":"video","codec_name":"vp9","width":640,"height":360,"pix_fmt":"yuv420p","tags":{"alpha_mode":"1"}},{"codec_type":"audio","codec_name":"opus","bit_rate":"64000"}],"format":{"duration":"2.5","bit_rate":"800000"}}"#;
    let m = parse_probe(j, 1000.0).unwrap();
    assert!(m.video.as_ref().unwrap().alpha);
    assert_eq!(m.audio.as_ref().unwrap().bitrate, 64000.0);
    assert_eq!(m.bitrate, 800_000.0);
    let m = parse_probe(r#"{"streams":[],"format":{}}"#, 1000.0).unwrap();
    assert!(m.bitrate.is_infinite() && m.video.is_none());
    // a cover-art "video" stream is not a video
    let m = parse_probe(r#"{"streams":[{"codec_type":"video","codec_name":"mjpeg","disposition":{"attached_pic":1}},{"codec_type":"audio","codec_name":"mp3"}],"format":{"duration":"10"}}"#, 8000.0).unwrap();
    assert!(m.video.is_none());
    assert_eq!(m.bitrate, 6400.0);
}

#[test]
fn candidates_and_uri() {
    assert!(is_proxy_candidate("assets/a.MP4"));
    assert!(is_proxy_candidate("a.m4a"));
    assert!(!is_proxy_candidate("a.png"));
    assert!(!is_proxy_candidate(".mp4"));
    assert_eq!(encode_uri("a b.mp4"), "a%20b.mp4");
}

#[test]
fn queue_caps_parallel_jobs() {
    let q = Arc::new(JobQueue::new(2));
    let hs: Vec<_> = (0..6)
        .map(|_| {
            let q = q.clone();
            std::thread::spawn(move || q.run(|| std::thread::sleep(Duration::from_millis(20))))
        })
        .collect();
    for h in hs {
        h.join().unwrap();
    }
    assert!(q.peak() <= 2);
}
