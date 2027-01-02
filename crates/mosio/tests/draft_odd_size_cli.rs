//! `mosio render --draft` of a project whose half size is odd (1080x1350 is 540x675): H.264 at 4:2:0 has no odd side, so
//! the video is one pixel longer there and repeats the last column or row of the frames. And the other sizes an output's
//! `scale` gives with Chromium. Renders for real, so it needs the pinned browser and FFmpeg (`common::require_lock`); CI
//! has them.

mod common;

use serde_json::{Value, json};
use std::process::Command;

/// The draft of a 322x182 project has frames of 161x91 and is a video of 162x92 whose last column and row are the ones
/// before them, not black and not a stretched picture.
#[test]
fn a_draft_with_an_odd_half_size_is_a_video_one_pixel_longer() {
    if !common::require_lock() || !common::require_tool("ffprobe") || !common::require_tool("ffmpeg") {
        return;
    }
    let root = std::env::temp_dir().join(format!("mosio-draft-odd-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dir = root.join("p");
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    // light to the edges, with a dark bar that ends two pixels of the project (one of the draft) above the bottom
    std::fs::write(
        dir.join("scenes/s.html"),
        r#"<!doctype html><html><head><style>html,body{margin:0;background:#e8e8e8}#b{position:absolute;left:0;top:100px;width:322px;height:80px;background:#202020}</style></head>
<body><div id="b"></div></body></html>"#,
    )
    .unwrap();
    let m = json!({ "mosio": 1, "name": "p", "width": 322, "height": 182, "fps": 30, "seed": 1, "background": "#e8e8e8",
        "scenes": [{ "id": "s", "src": "scenes/s.html", "frames": 12 }] });
    std::fs::write(dir.join("mosio.json"), serde_json::to_string_pretty(&m).unwrap()).unwrap();
    let out = root.join("draft.mp4");
    let o = Command::new(env!("CARGO_BIN_EXE_mosio"))
        .args(["render", dir.to_str().unwrap(), "--draft", "--engine", "chromium", "-o", out.to_str().unwrap()])
        .output()
        .unwrap();
    let v: Value = serde_json::from_slice(&o.stdout).unwrap_or_else(|_| json!({ "stdout": String::from_utf8_lossy(&o.stdout) }));
    assert!(o.status.success(), "{v:#}\n{}", String::from_utf8_lossy(&o.stderr));

    let probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-count_frames",
            "-select_streams",
            "v",
            "-show_entries",
            "stream=width,height,nb_read_frames",
            "-of",
            "csv=p=0",
        ])
        .arg(&out)
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&probe.stdout).trim(), "162,92,12");

    let gray = Command::new("ffmpeg")
        .args(["-v", "error", "-i", out.to_str().unwrap(), "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "gray", "-"])
        .output()
        .unwrap()
        .stdout;
    assert_eq!(gray.len(), 162 * 92);
    let px = |x: usize, y: usize| i32::from(gray[y * 162 + x]);
    // the row and the column the video has more are light like the ones before them (a black one would be near 16)
    for x in (0..162).step_by(7) {
        assert!((px(x, 91) - px(x, 90)).abs() <= 12 && px(x, 91) > 150, "column {x}: {} then {}", px(x, 90), px(x, 91));
    }
    for y in (0..40).step_by(3) {
        assert!((px(161, y) - px(160, y)).abs() <= 12 && px(161, y) > 150, "row {y}: {} then {}", px(160, y), px(161, y));
    }
    // and the picture is where it was: the bar starts at row 50 and ends at row 90
    assert!(px(80, 47) > 150 && px(80, 53) < 80 && px(80, 87) < 80, "{} {} {}", px(80, 47), px(80, 53), px(80, 87));
    let _ = std::fs::remove_dir_all(&root);
}

/// A `scale` Chromium draws another size for than the product: 0.6 of 1350 is 810, and 811 in the single precision
/// Chromium multiplies in, so it is given the factor just under 0.6. Under half the size it draws the half, whatever it
/// is asked: that render stops before a browser starts, with the size in the message.
#[test]
fn an_output_scale_renders_at_its_size_or_says_which_size_it_cannot() {
    if !common::require_lock() || !common::require_tool("ffprobe") {
        return;
    }
    let root = std::env::temp_dir().join(format!("mosio-scale-size-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dir = root.join("p");
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    std::fs::write(dir.join("scenes/s.html"), "<!doctype html><html><body style=\"margin:0;background:#e8e8e8\"></body></html>").unwrap();
    let m = json!({ "mosio": 1, "name": "p", "width": 200, "height": 1350, "fps": 30, "seed": 1, "background": "#e8e8e8",
        "scenes": [{ "id": "s", "src": "scenes/s.html", "frames": 6 }],
        "output": { "sixth": { "scale": 0.6 }, "uneven": { "scale": 0.667 }, "quarter": { "scale": 0.25 } } });
    std::fs::write(dir.join("mosio.json"), serde_json::to_string_pretty(&m).unwrap()).unwrap();
    let render = |preset: &str| {
        let out = root.join(format!("{preset}.mp4"));
        let o = Command::new(env!("CARGO_BIN_EXE_mosio"))
            .args(["render", dir.to_str().unwrap(), "--preset", preset, "--engine", "chromium", "-o", out.to_str().unwrap()])
            .output()
            .unwrap();
        let v: Value = serde_json::from_slice(&o.stdout).unwrap_or_else(|_| json!({ "stdout": String::from_utf8_lossy(&o.stdout) }));
        let size = Command::new("ffprobe")
            .args(["-v", "error", "-select_streams", "v", "-show_entries", "stream=width,height", "-of", "csv=p=0"])
            .arg(&out)
            .output()
            .unwrap();
        (o.status.success(), v, String::from_utf8_lossy(&size.stdout).trim().to_string())
    };
    let (ok, v, size) = render("sixth");
    assert!(ok && size == "120,810", "{size}: {v:#}");
    // 133.4x900.45: the frames are 134x901, and the video has even sides
    let (ok, v, size) = render("uneven");
    assert!(ok && size == "134,902", "{size}: {v:#}");
    let (ok, v, size) = render("quarter");
    assert!(!ok && size.is_empty(), "{size}: {v:#}");
    assert_eq!(v["code"], "E_PRESET", "{v:#}");
    let e = v["error"].as_str().unwrap();
    assert!(e.contains("output preset 'quarter': scale 0.25 of 200x1350 is 50x337.5") && e.contains("half its size"), "{e}");
    let _ = std::fs::remove_dir_all(&root);
}
