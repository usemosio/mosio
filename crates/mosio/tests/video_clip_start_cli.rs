//! A `<video>` clip that starts in the middle of a scene shows the picture of every frame from its first one on. Renders
//! for real, so it needs the pinned browser and FFmpeg (`common::require_lock`); CI has them.

mod common;

use serde_json::json;
use std::path::Path;
use std::process::Command;

const START: usize = 6;
const FRAMES: usize = 14;

/// The luma of footage frame `n`: every picture has its own, 14 steps from the next.
fn luma(n: usize) -> usize {
    60 + 14 * n
}

fn run(program: &str, args: &[&str]) -> Vec<u8> {
    let o = Command::new(program).args(args).env("MOSIO_ENGINE", "chromium").output().unwrap();
    assert!(o.status.success(), "{program} {args:?}: {}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    o.stdout
}

/// The brightness (0-255) of the middle of every frame of `mp4`.
fn brightness(mp4: &Path) -> Vec<u8> {
    run("ffmpeg", &["-v", "error", "-i", mp4.to_str().unwrap(), "-vf", "crop=2:2,scale=1:1,format=gray", "-f", "rawvideo", "-"])
}

#[test]
fn a_clip_that_starts_mid_scene_shows_every_picture_on_its_frame() {
    if !common::require_lock() || !common::require_tool("ffmpeg") {
        return;
    }
    let dir = std::env::temp_dir().join(format!("mosio-clip-start-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    let footage = dir.join("assets/steps.mp4");
    let source = format!("color=black:s=160x90:r=30:d=0.4,format=yuv420p,geq=lum='{}+14*N':cb=128:cr=128", luma(0));
    let encode = ["-c:v", "libx264", "-crf", "8", "-pix_fmt", "yuv420p"];
    run("ffmpeg", &[&["-v", "error", "-y", "-f", "lavfi", "-i", &source][..], &encode, &[footage.to_str().unwrap()]].concat());
    std::fs::write(
        dir.join("scenes/s.html"),
        r#"<!doctype html><html><head><style>html,body{margin:0;background:#000}video{position:absolute;left:0;top:0;width:320px;height:180px}</style></head>
<body><video src="/assets/steps.mp4" muted data-start="0.2" data-duration="5"></video></body></html>"#,
    )
    .unwrap();
    let project = json!({ "mosio": 1, "name": "p", "width": 320, "height": 180, "fps": 30, "seed": 1, "background": "#000000",
        "assets": ["assets/steps.mp4"], "scenes": [{ "id": "s", "src": "scenes/s.html", "frames": FRAMES }] });
    std::fs::write(dir.join("mosio.json"), project.to_string()).unwrap();

    // what each footage picture looks like, by the same decoder and conversion as the render's own frames
    let pictures = brightness(&footage);
    let out = dir.join("out.mp4");
    run(env!("CARGO_BIN_EXE_mosio"), &["render", dir.to_str().unwrap(), "--no-cache", "-o", out.to_str().unwrap()]);
    let shown = brightness(&out);
    assert_eq!(shown.len(), FRAMES);
    for (f, &got) in shown.iter().enumerate() {
        let want = if f < START { 0 } else { pictures[f - START] };
        assert!(got.abs_diff(want) <= 6, "frame {f} is {got}, expected {want}: {shown:?} of {pictures:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
