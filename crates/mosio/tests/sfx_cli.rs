//! `mosio media sfx list | fetch | add` through the real binary, against a small pack built here (a stored zip with
//! real FLAC files from FFmpeg), served from a `file://` url: list before and after fetch, a hash-verified fetch, a
//! tampered archive and a tampered file inside a matching archive both refused, and an added sound that probes as audio
//! and mixes in a project. The real pack (downloaded, hash-checked, rendered) is covered by scripts/sfx-acceptance.sh.

mod common;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;

fn sha(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}

fn crc32(b: &[u8]) -> u32 {
    let mut c = !0u32;
    for &x in b {
        c ^= x as u32;
        for _ in 0..8 {
            c = if c & 1 == 1 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    !c
}

/// A stored (uncompressed) zip: local headers, then the central directory.
fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut out, mut dir) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let off = out.len() as u32;
        let crc = crc32(data);
        let head = |central: bool| {
            let mut h = Vec::new();
            h.extend(if central { &[0x50, 0x4b, 1, 2][..] } else { &[0x50, 0x4b, 3, 4][..] });
            if central {
                h.extend(20u16.to_le_bytes()); // made by
            }
            h.extend(20u16.to_le_bytes()); // needed
            h.extend([0u8; 2]); // flags
            h.extend([0u8; 2]); // stored
            h.extend([0u8, 0, 0x21, 0]); // time, date (1980-01-01)
            h.extend(crc.to_le_bytes());
            h.extend((data.len() as u32).to_le_bytes());
            h.extend((data.len() as u32).to_le_bytes());
            h.extend((name.len() as u16).to_le_bytes());
            h.extend([0u8; 2]); // extra
            if central {
                h.extend([0u8; 2 + 2 + 2 + 4]); // comment, disk, internal attr, external attr
                h.extend(off.to_le_bytes());
            }
            h.extend(name.as_bytes());
            h
        };
        out.extend(head(false));
        out.extend(*data);
        dir.extend(head(true));
    }
    let n = files.len() as u16;
    let start = out.len() as u32;
    out.extend(&dir);
    out.extend([0x50, 0x4b, 5, 6, 0, 0, 0, 0]);
    out.extend(n.to_le_bytes());
    out.extend(n.to_le_bytes());
    out.extend((dir.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend([0u8; 2]);
    out
}

fn flac(secs: f64, hz: u32) -> Vec<u8> {
    let o = Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-f", "lavfi", "-i"])
        .arg(format!("sine=frequency={hz}:duration={secs}:sample_rate=48000"))
        .args(["-c:a", "flac", "-sample_fmt", "s16", "-frame_size", "1152", "-f", "flac", "-"])
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    o.stdout
}

struct Env {
    dir: PathBuf,
    lock: PathBuf,
    home: PathBuf,
    archive: PathBuf,
}

/// A pack with two sounds ("ping" with two takes, "thud"); `corrupt_file` writes a wrong sha256 into the catalogue for
/// the first take of "ping" while the archive itself is intact (and pinned).
fn env(tag: &str, corrupt_file: bool) -> Env {
    let dir = std::env::temp_dir().join(format!("mosio-sfx-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (a, b, c) = (flac(0.4, 880), flac(0.5, 990), flac(0.3, 110));
    let take = |n: u32, f: &str, d: &[u8], s: f64, lead: f64| json!({ "take": n, "file": format!("flac/{f}.flac"), "sha256": sha(d), "bytes": d.len(), "seconds": s, "lead": lead, "align": "onset" });
    let mut t1 = take(1, "ping", &a, 0.4, 0.01);
    if corrupt_file {
        t1["sha256"] = json!("0".repeat(64));
    }
    let sound = |id: &str, role: &str, tags: Value, takes: Vec<Value>, dur: f64| {
        json!({ "id": id, "role": role, "category": "test", "tags": tags, "duration_s": dur, "lead_s": 0.01, "align": "onset",
            "source": "test", "licence": "CC0-1.0", "takes": takes })
    };
    let cat = json!({ "schema": "mosio.sfx/1", "pack": "mosio-sfx-test", "sounds": [
        sound("ping", "ui", json!(["ping", "click"]), vec![t1, take(2, "ping.v2", &b, 0.5, 0.01)], 0.5),
        sound("thud", "story", json!(["thud"]), vec![take(1, "thud", &c, 0.3, 0.01)], 0.3) ] });
    let cat_bytes = serde_json::to_vec_pretty(&cat).unwrap();
    let z = zip(&[
        ("catalogue.json", &cat_bytes),
        ("NOTICE", b"notice"),
        ("flac/ping.flac", &a),
        ("flac/ping.v2.flac", &b),
        ("flac/thud.flac", &c),
    ]);
    let archive = dir.join("pack.zip");
    std::fs::write(&archive, &z).unwrap();
    let lock = dir.join("toolchain.lock.json");
    std::fs::write(
        &lock,
        serde_json::to_vec(
            &json!({ "sfx": { "name": "mosio-sfx-test", "url": format!("file://{}", archive.display()), "archive_sha256": sha(&z),
            "size_bytes": z.len(), "catalogue_sha256": sha(&cat_bytes) } }),
        )
        .unwrap(),
    )
    .unwrap();
    Env { home: dir.join("home"), dir, lock, archive }
}

fn mosio(e: &Env, args: &[&str]) -> (i32, Value, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_mosio"))
        .arg("--lock")
        .arg(&e.lock)
        .args(args)
        .env("MOSIO_HOME", &e.home)
        .env_remove("MOSIO_OFFLINE")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    (out.status.code().unwrap(), serde_json::from_str(&text).unwrap_or(Value::Null), text)
}

fn project(e: &Env) -> PathBuf {
    let d = e.dir.join("proj");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(
        d.join("mosio.json"),
        r##"{"mosio":1,"name":"t","width":320,"height":180,"fps":30,"background":"#102030","scenes":[],"tracks":[{"id":"fx","kind":"audio","clips":[]}]}"##,
    )
    .unwrap();
    d
}

fn p(d: &Path) -> &str {
    d.to_str().unwrap()
}

#[test]
fn list_works_before_the_pack_is_fetched_and_filters() {
    if !(common::require_tool("ffmpeg") && common::require_tool("ffprobe")) {
        return;
    }
    let e = env("list", false);
    let (code, v, _) = mosio(&e, &["media", "sfx", "list", "--json"]);
    assert_eq!(code, 0);
    assert_eq!((v["installed"].clone(), v["pack"].as_str()), (json!(false), Some("mosio-sfx-1")), "the embedded catalogue is shown");
    assert!(v["count"].as_u64().unwrap() >= 80);
    let s = &v["sounds"][0];
    for k in ["id", "role", "tags", "duration_s", "lead_s", "source", "licence", "takes"] {
        assert!(!s[k].is_null(), "{k} missing in {s}");
    }
    let (_, ui, _) = mosio(&e, &["media", "sfx", "list", "--json", "--role", "ui"]);
    assert!(ui["sounds"].as_array().unwrap().iter().all(|s| s["role"] == "ui") && ui["count"].as_u64().unwrap() > 10);
    let (_, tagged, _) = mosio(&e, &["media", "sfx", "list", "--json", "--tag", "page-turn"]);
    assert_eq!(tagged["sounds"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect::<Vec<_>>(), ["book-flip"]);
    let (code, bad, _) = mosio(&e, &["media", "sfx", "list", "--role", "nonsense"]);
    assert_eq!((code, bad["code"].as_str()), (2, Some("E_SFX_ROLE")));
    let (code, _, text) = mosio(&e, &["media", "sfx", "list", "--role", "ending"]);
    assert!(code == 0 && text.starts_with("id ") && text.contains("not installed"), "{text}");
    assert!(!e.home.join("sfx").exists(), "list never installs");
}

#[test]
fn fetch_verifies_installs_and_reports_paths_then_add_gives_an_audio_asset_that_mixes() {
    if !(common::require_tool("ffmpeg") && common::require_tool("ffprobe")) {
        return;
    }
    let e = env("flow", false);
    let (code, f, _) = mosio(&e, &["media", "sfx", "fetch"]);
    assert_eq!(code, 0, "{f:#}");
    assert_eq!((f["fetched"].clone(), f["sounds"].as_u64(), f["files"].as_u64()), (json!(true), Some(2), Some(3)));
    let ping1 = PathBuf::from(f["paths"]["ping"][0].as_str().unwrap());
    assert!(ping1.is_file() && ping1.starts_with(e.home.join("sfx")), "{ping1:?}");
    assert!(PathBuf::from(f["catalogue"].as_str().unwrap()).is_file() && PathBuf::from(f["notice"].as_str().unwrap()).is_file());
    let (_, again, _) = mosio(&e, &["media", "sfx", "fetch"]);
    assert_eq!(again["fetched"], json!(false), "a verified install is not downloaded again");

    let (_, l, _) = mosio(&e, &["media", "sfx", "list", "--json"]);
    assert_eq!((l["installed"].clone(), l["pack"].as_str(), l["count"].as_u64()), (json!(true), Some("mosio-sfx-test"), Some(2)));
    assert_eq!(l["sounds"][0]["paths"].as_array().unwrap().len(), 2, "installed lists carry the paths");

    let d = project(&e);
    let (code, a, _) = mosio(&e, &["media", "sfx", "add", "ping", "--take", "2", "--to", p(&d)]);
    assert_eq!(code, 0, "{a:#}");
    assert_eq!(
        (a["asset"].as_str(), a["take"].as_u64(), a["clip"]["frames"].as_u64()),
        (Some("assets/media/ping-t2.flac"), Some(2), Some(15))
    );
    let copy = d.join("assets/media/ping-t2.flac");
    assert_eq!(
        sha(&std::fs::read(&copy).unwrap()),
        sha(&std::fs::read(e.home.join("sfx/mosio-sfx-test/flac/ping.v2.flac")).unwrap()),
        "copied as is"
    );
    let (code, pr, _) = mosio(&e, &["media", "probe", p(&copy)]);
    assert_eq!((code, pr["media"]["kind"].as_str()), (0, Some("audio")), "{pr:#}");
    assert_eq!((pr["media"]["audio"]["sample_rate"].as_u64(), pr["media"]["audio"]["codec"].as_str()), (Some(48000), Some("flac")));
    let (_, assets, _) = mosio(&e, &["media", "assets", p(&d)]);
    assert!(assets.to_string().contains("assets/media/ping-t2.flac"), "declared as an asset: {assets:#}");

    // it is usable as an audio clip: put it on the track and mix
    let mut proj: Value = serde_json::from_slice(&std::fs::read(d.join("mosio.json")).unwrap()).unwrap();
    proj["tracks"][0]["clips"] = json!([{ "id": "fx1", "src": a["asset"], "start": 5, "frames": a["clip"]["frames"] }]);
    std::fs::write(d.join("mosio.json"), serde_json::to_vec(&proj).unwrap()).unwrap();
    let wav = e.dir.join("mix.wav");
    let (code, m, _) = mosio(&e, &["media", "mix", p(&d), "-o", p(&wav)]);
    assert_eq!(code, 0, "{m:#}");
    let (_, w, _) = mosio(&e, &["media", "probe", p(&wav)]);
    assert_eq!(w["media"]["kind"], "audio");
    let pcm = std::fs::read(&wav).unwrap();
    assert!(pcm[44..].iter().any(|&b| b != 0), "the mix is not silent");

    let (code, u, _) = mosio(&e, &["media", "sfx", "add", "nope", "--to", p(&d)]);
    assert_eq!((code, u["code"].as_str()), (2, Some("E_SFX_UNKNOWN")));
    let (code, t, _) = mosio(&e, &["media", "sfx", "add", "thud", "--take", "2", "--to", p(&d)]);
    assert_eq!((code, t["code"].as_str()), (2, Some("E_SFX_TAKE")));
}

#[test]
fn a_tampered_archive_is_rejected_and_nothing_is_installed() {
    if !(common::require_tool("ffmpeg") && common::require_tool("ffprobe")) {
        return;
    }
    let e = env("tamper", false);
    let mut z = std::fs::read(&e.archive).unwrap();
    let mid = z.len() / 2;
    z[mid] ^= 0xff;
    std::fs::write(&e.archive, &z).unwrap();
    let (code, v, _) = mosio(&e, &["media", "sfx", "fetch"]);
    assert_eq!((code, v["code"].as_str()), (2, Some("E_SFX_HASH")), "{v:#}");
    assert!(v["error"].as_str().unwrap().contains("nothing was installed"));
    assert!(!e.home.join("sfx/mosio-sfx-test").exists());
    assert!(std::fs::read_dir(e.home.join("sfx")).map(|r| r.count()).unwrap_or(0) == 0, "no download or staging leftovers");
}

#[test]
fn a_file_that_does_not_match_the_catalogue_is_rejected_even_when_the_archive_is_pinned() {
    if !(common::require_tool("ffmpeg") && common::require_tool("ffprobe")) {
        return;
    }
    let e = env("badfile", true);
    let (code, v, _) = mosio(&e, &["media", "sfx", "fetch"]);
    assert_eq!((code, v["code"].as_str()), (2, Some("E_SFX_PACK")), "{v:#}");
    assert!(!e.home.join("sfx/mosio-sfx-test").exists());
}

#[test]
fn a_damaged_install_is_refused_offline_and_repaired_by_fetch() {
    if !(common::require_tool("ffmpeg") && common::require_tool("ffprobe")) {
        return;
    }
    let e = env("damaged", false);
    assert_eq!(mosio(&e, &["media", "sfx", "fetch"]).0, 0);
    let victim = e.home.join("sfx/mosio-sfx-test/flac/thud.flac");
    let mut b = std::fs::read(&victim).unwrap();
    let last = b.len() - 1;
    b[last] ^= 1;
    std::fs::write(&victim, b).unwrap();
    let d = project(&e);
    let (code, v, _) = mosio(&e, &["media", "sfx", "add", "thud", "--to", p(&d), "--offline"]);
    assert_eq!((code, v["code"].as_str()), (2, Some("E_SFX_HASH")), "{v:#}");
    assert!(!d.join("assets/media/thud.flac").exists());
    let (_, l, _) = mosio(&e, &["media", "sfx", "list", "--json"]);
    assert_eq!(l["installed"], json!(false), "a damaged install is not trusted");
    let (code, f, _) = mosio(&e, &["media", "sfx", "fetch", "--force"]);
    assert_eq!((code, f["fetched"].clone()), (0, json!(true)));
    assert_eq!(mosio(&e, &["media", "sfx", "add", "thud", "--to", p(&d)]).0, 0);
}

#[test]
fn offline_never_downloads() {
    if !(common::require_tool("ffmpeg") && common::require_tool("ffprobe")) {
        return;
    }
    let e = env("offline", false);
    let (code, v, _) = mosio(&e, &["media", "sfx", "fetch", "--offline"]);
    assert_eq!((code, v["code"].as_str()), (2, Some("E_SFX_OFFLINE")));
    let d = project(&e);
    let (code, v, _) = mosio(&e, &["media", "sfx", "add", "ping", "--to", p(&d), "--offline"]);
    assert_eq!((code, v["code"].as_str()), (2, Some("E_SFX_MISSING")), "{v:#}");
}
