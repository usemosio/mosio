//! Crate-internal regression tests for the hardening pass. They use only APIs that existed before the fixes, so the
//! same file can be run against the unfixed code.

use crate::lifecycle::CancelToken;
use std::path::PathBuf;

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("mosio-hardu-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn mixing_refuses_a_playlist_disguised_as_audio() {
    let d = scratch("mix");
    let a = d.join("a.wav");
    std::fs::write(&a, "ffconcat version 1.0\nfile '/etc/hostname'\n").unwrap();
    let inputs = [crate::encode::AudioInput { path: a, start_frame: 0, gain_db: 0.0 }];
    let err = crate::encode::mix_audio(&inputs, 30, 30, &d.join("mix.wav"), &CancelToken::new()).unwrap_err();
    assert!(format!("{err:#}").starts_with("E_MEDIA_UNSUPPORTED"), "{err:#}");
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn concat_refuses_a_cached_segment_that_is_a_playlist() {
    let d = scratch("concat");
    let seg = d.join("seg.mp4");
    std::fs::write(&seg, "ffconcat version 1.0\nfile '/etc/hostname'\n").unwrap();
    let preset = crate::encode::OutputPreset::from_project(&Default::default(), "default", 30).unwrap();
    let err = crate::encode::concat_mux(&[seg], None, &preset, &d.join("out.mp4"), &d, &CancelToken::new()).unwrap_err();
    assert!(format!("{err:#}").starts_with("E_CACHE"), "{err:#}");
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn malformed_caption_timestamps_are_typed_errors_not_panics() {
    for bad in [
        "1\n00:00:01,\u{e9}\u{e9}\u{e9} --> 00:00:02,000\nhello\n",
        "1\n99999999999999999:00:00,000 --> 99999999999999999:00:01,000\nhello\n",
        "1\n00:00:01,000 --> 00:00:00,500\nhello\n",
    ] {
        let err = crate::captions::parse(bad).unwrap_err();
        assert!(format!("{err:#}").starts_with("E_CAPTION_PARSE"), "{bad:?}: {err:#}");
    }
}

#[test]
fn a_poisoned_mutex_does_not_cascade() {
    use crate::lifecycle::LockRecover;
    let m = std::sync::Arc::new(std::sync::Mutex::new(vec![1, 2, 3]));
    let m2 = m.clone();
    let _ = std::thread::spawn(move || {
        let mut g = m2.lock().unwrap();
        g.push(4);
        panic!("worker died holding the lock");
    })
    .join();
    assert!(m.lock().is_err(), "the std mutex is poisoned");
    // later users still get the data and can keep working
    m.lock_or_recover().push(5);
    assert_eq!(*m.lock_or_recover(), vec![1, 2, 3, 4, 5]);
}
