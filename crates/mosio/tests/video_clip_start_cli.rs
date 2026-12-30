//! A `<video>` clip that starts in the middle of a scene shows the picture of every frame from its first one on. Renders
//! for real, so it needs the pinned browser and FFmpeg (`common::require_lock`); CI has them.

mod common;

use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;

const START: usize = 6;
const FRAMES: usize = 12;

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

const STARTS: &str = r#"<!doctype html><html><head><style>html,body{margin:0;background:#000}video{position:absolute;left:0;top:0;width:320px;height:180px}</style></head>
<body><video src="/assets/steps.mp4" muted data-start="0.2" data-duration="5"></video></body></html>"#;

/// The video plays from the first frame, outside the box that clips it (and inside the canvas), and jumps into it at
/// frame `START`.
const SLIDES_IN: &str = r#"<!doctype html><html><head><style>html,body{margin:0;background:#000}
div{position:absolute;left:0;top:0;width:240px;height:180px;overflow:hidden}
video{position:absolute;left:240px;top:0;width:240px;height:180px;animation:in 0.2s steps(1,end) forwards}
@keyframes in{to{left:0}}</style></head>
<body><div><video src="/assets/steps.mp4" muted data-duration="5"></video></div></body></html>"#;

/// The wrapper is no containing block of the video, so its `overflow: hidden` (and the body's, which goes to the
/// viewport) clips nothing: the video shows in full although both boxes are empty.
const UNCLIPPED: &str = r#"<!doctype html><html><head><style>html{background:#000}body{margin:0;overflow:hidden}
div{width:0;height:0;overflow:hidden}video{position:absolute;left:0;top:0;width:320px;height:180px}</style></head>
<body><div><video src="/assets/steps.mp4" muted data-start="0.2" data-duration="5"></video></div></body></html>"#;

/// Drawn while the page loads, hidden by the scene's own code from frame 0 on, shown from frame `START` on. `onSeek`
/// calls its function once when it is registered, which is during the load: that call leaves the video alone.
const HIDDEN_BY_CODE: &str = r#"<!doctype html><html><head><style>html,body{margin:0;background:#000}
video{position:absolute;left:0;top:0;width:320px;height:180px}</style></head>
<body><video src="/assets/steps.mp4" muted data-duration="5"></video>
<script>
let calls = 0;
__mosio.onSeek((t, f) => { if (calls++) document.querySelector("video").style.opacity = f < 6 ? 0 : 1; });
</script></body></html>"#;

/// Videos that show nothing next to one that does, and that no frame may wait for: a file with sound only, an element
/// that is not displayed, one without a size, and one that leaves the page once it was seeked.
const NOTHING_TO_SHOW: &str = r#"<!doctype html><html><head><style>html,body{margin:0;background:#000}
video{position:absolute;left:0;top:0;width:320px;height:180px}</style></head>
<body><video src="/assets/steps.mp4" muted data-start="0.2" data-duration="5"></video>
<video src="/assets/sound.mp4" muted data-start="0" data-duration="5"></video>
<video src="/assets/steps.mp4" muted data-start="0" data-duration="5" style="display:none"></video>
<video src="/assets/steps.mp4" muted data-start="0" data-duration="5" style="width:0;height:0"></video>
<video id="gone" src="/assets/steps.mp4" muted data-start="0" data-duration="5" style="opacity:0"></video>
<script>const gone = document.getElementById("gone"); gone.addEventListener("seeked", () => gone.remove());</script>
</body></html>"#;

/// The scene draws the video on a canvas some time after each `seeked`, and holds the capture until it has. The page
/// has one label for the work, and a worker as its clock: the timers of a page follow the frames.
const DRAWN_LATE: &str = r#"<!doctype html><html><head><style>html,body{margin:0;background:#000}
video,canvas{position:absolute;left:0;top:0;width:320px;height:180px}</style></head>
<body><video src="/assets/steps.mp4" muted data-start="0.2" data-duration="5"></video><canvas width="320" height="180"></canvas>
<script>
const video = document.querySelector("video"), c = document.querySelector("canvas").getContext("2d");
const clock = new Worker(URL.createObjectURL(new Blob(["onmessage = () => setTimeout(() => postMessage(0), 100)"])));
video.addEventListener("seeked", () => {
  const work = __mosio.delayFrame("late");
  c.fillStyle = "white"; c.fillRect(0, 0, 320, 180);
  clock.addEventListener("message", () => { c.drawImage(video, 0, 0, 320, 180); work.done(); }, { once: true });
  clock.postMessage(0);
});
</script></body></html>"#;

#[test]
fn a_clip_that_starts_mid_scene_shows_every_picture_on_its_frame() {
    shows_every_picture("start", STARTS, START);
}

#[test]
fn a_video_that_enters_the_box_that_clips_it_shows_every_picture_on_its_frame() {
    shows_every_picture("clip", SLIDES_IN, 0);
}

#[test]
fn a_clip_inside_a_box_that_does_not_clip_it_shows_every_picture_on_its_frame() {
    shows_every_picture("unclipped", UNCLIPPED, START);
}

#[test]
fn a_video_hidden_by_code_from_the_first_frame_shows_only_when_the_code_shows_it() {
    shows_every_picture("code", HIDDEN_BY_CODE, 0);
}

#[test]
fn a_video_that_has_nothing_to_show_does_not_hold_up_the_frame() {
    shows_every_picture("nothing", NOTHING_TO_SHOW, START);
}

#[test]
fn what_a_scene_draws_late_after_a_seek_is_waited_for() {
    shows_every_picture("late", DRAWN_LATE, START);
}

/// After its first `STALL` seeks the video takes no more: the next one never ends.
const STALLS: &str = r#"<!doctype html><html><body><video src="/assets/steps.mp4" muted data-duration="5"></video>
<script>
const video = document.querySelector("video"), time = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, "currentTime");
let seeks = 0;
Object.defineProperty(video, "currentTime", { get: () => time.get.call(video), set: (t) => { if (seeks++ < STALL) time.set.call(video, t); } });
</script></body></html>"#;

/// The first frame's own seek is followed by one to a neighbouring time and one back. Each has the time limit of the frame.
#[test]
fn a_seek_that_stalls_while_the_frame_settles_ends_with_the_time_limit_of_the_frame() {
    // without BeginFrame control (macOS) no frame settles
    if cfg!(target_os = "macos") || !common::require_lock() || !common::require_tool("ffmpeg") {
        return;
    }
    for stall in ["1", "2"] {
        let dir = project(&format!("stall{stall}"), &STALLS.replace("STALL", stall));
        let args = ["render", dir.to_str().unwrap(), "--no-cache", "--timeout-ms", "2000", "-o", dir.join("out.mp4").to_str().unwrap()]
            .map(String::from);
        let o = Command::new(env!("CARGO_BIN_EXE_mosio")).args(args).env("MOSIO_ENGINE", "chromium").output().unwrap();
        let said = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        assert!(!o.status.success() && said.contains("E_BARRIER_TIMEOUT"), "after {stall} seeks: {said}");
        assert!(said.contains("frame 0: pending after 2000 ms"), "after {stall} seeks: {said}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Renders `page` and checks every frame: black before `START`, then footage picture `frame - first`.
fn shows_every_picture(name: &str, page: &str, first: usize) {
    if !common::require_lock() || !common::require_tool("ffmpeg") {
        return;
    }
    let dir = project(name, page);
    // what each footage picture looks like, by the same decoder and conversion as the render's own frames
    let pictures = brightness(&dir.join("assets/steps.mp4"));
    let out = dir.join("out.mp4");
    run(env!("CARGO_BIN_EXE_mosio"), &["render", dir.to_str().unwrap(), "--no-cache", "-o", out.to_str().unwrap()]);
    let shown = brightness(&out);
    assert_eq!(shown.len(), FRAMES);
    for (f, &got) in shown.iter().enumerate() {
        let want = if f < START { 0 } else { pictures[f - first] };
        assert!(got.abs_diff(want) <= 6, "frame {f} is {got}, expected {want}: {shown:?} of {pictures:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A project of one scene, `page`, with footage of [`FRAMES`] pictures and a file with sound only.
fn project(name: &str, page: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mosio-clip-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    let footage = dir.join("assets/steps.mp4");
    let source = format!("color=black:s=160x90:r=30:d=0.4,format=yuv420p,geq=lum='{}+14*N':cb=128:cr=128", luma(0));
    let encode = ["-c:v", "libx264", "-crf", "8", "-pix_fmt", "yuv420p"];
    run("ffmpeg", &[&["-v", "error", "-y", "-f", "lavfi", "-i", &source][..], &encode, &[footage.to_str().unwrap()]].concat());
    let sound = dir.join("assets/sound.mp4");
    run("ffmpeg", &["-v", "error", "-y", "-f", "lavfi", "-i", "sine=440:d=1", "-c:a", "aac", sound.to_str().unwrap()]);
    std::fs::write(dir.join("scenes/s.html"), page).unwrap();
    let project = json!({ "mosio": 1, "name": "p", "width": 320, "height": 180, "fps": 30, "seed": 1, "background": "#000000",
        "assets": ["assets/steps.mp4", "assets/sound.mp4"], "scenes": [{ "id": "s", "src": "scenes/s.html", "frames": FRAMES }] });
    std::fs::write(dir.join("mosio.json"), project.to_string()).unwrap();
    dir
}
