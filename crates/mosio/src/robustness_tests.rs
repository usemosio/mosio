//! Robustness of the parsers that read untrusted input (a project, an imported HTML file, a registry item, caption and
//! timing files, notes, probe output, audio samples): seeded mutation of valid documents plus raw random bytes, with
//! the single property that nothing panics or hangs, and that an accepted registry item never carries an unsafe path.
//! `MOSIO_FUZZ_ITERS` raises the iteration count for a long run (default is small enough for CI). A crash found this
//! way gets its own named regression test in the owning module.

use serde_json::{Value, json};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn iters(default: usize) -> usize {
    std::env::var("MOSIO_FUZZ_ITERS").ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

const EXTREME: &[&str] = &[
    "0",
    "-1",
    "1",
    "2",
    "4294967295",
    "4294967296",
    "18446744073709551615",
    "18446744073709551616",
    "9223372036854775807",
    "-9223372036854775808",
    "1e308",
    "1e-308",
    "-0.0",
    "NaN",
    "0.5",
    "16384",
    "65536",
    "2147483647",
    "null",
    "\"\"",
    "[]",
    "{}",
    "\"../../x\"",
    "\"/etc/passwd\"",
    "\"a/b\\u0000c\"",
    "true",
];

/// A mutated copy of `seed`: byte flips, cuts, duplicated ranges, extreme numbers swapped in for digit runs, nesting.
fn mutate(seed: &[u8], r: &mut Rng) -> Vec<u8> {
    let mut b = seed.to_vec();
    for _ in 0..1 + r.below(6) {
        if b.is_empty() {
            b.push(b'{');
        }
        let i = r.below(b.len());
        match r.below(7) {
            0 => b[i] = r.next() as u8,
            1 => b.insert(i, [b'{', b'}', b'[', b']', b'"', b',', b':', b'\\', 0][r.below(9)]),
            2 => {
                let j = (i + r.below(32)).min(b.len());
                b.drain(i..j);
            }
            3 => {
                let j = (i + r.below(64)).min(b.len());
                let chunk = b[i..j].to_vec();
                b.splice(i..i, chunk);
            }
            4 => {
                // replace the digit run at or after i with an extreme value
                if let Some(s) = (i..b.len()).find(|&k| b[k].is_ascii_digit()) {
                    let e = (s..b.len()).find(|&k| !b[k].is_ascii_digit()).unwrap_or(b.len());
                    b.splice(s..e, EXTREME[r.below(EXTREME.len())].bytes());
                }
            }
            5 => {
                let depth = 1 + r.below(300);
                b.splice(i..i, "[".repeat(depth).bytes());
            }
            _ => b.truncate(i),
        }
    }
    b
}

fn random_bytes(r: &mut Rng, max: usize) -> Vec<u8> {
    (0..r.below(max)).map(|_| r.next() as u8).collect()
}

const PROJECT: &str = r#"{"mosio":1,"name":"t","width":1080,"height":1920,"fps":30,
 "scenes":[{"id":"a","src":"scenes/a.html","frames":90},{"id":"b","src":"scenes/b.html","frames":60}],
 "transitions":[{"from":"a","to":"b","frames":10,"kind":"crossfade"}],
 "assets":["assets/x.png","assets/m.wav","assets/c.srt"],"audio":[{"id":"m","src":"assets/m.wav","start_frame":0}],
 "captions":[{"id":"c","src":"assets/c.srt"}],"extensions":{"vendor.x":{"a":1}}}"#;

#[test]
fn project_json_never_panics() {
    crate::project::Project::parse(PROJECT).expect("the seed document is a valid project");
    let mut r = Rng(0x9e3779b97f4a7c15);
    let dir = tempfile::tempdir().unwrap();
    for i in 0..iters(3000) {
        let doc = if i % 5 == 0 { random_bytes(&mut r, 400) } else { mutate(PROJECT.as_bytes(), &mut r) };
        let text = String::from_utf8_lossy(&doc).into_owned();
        let _ = crate::project::Project::parse(&text);
        let _ = crate::project::Project::parse_checked(&text, dir.path());
    }
}

#[test]
fn deeply_nested_documents_are_an_error_not_a_stack_overflow() {
    let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    assert!(crate::project::Project::parse(&deep).is_err());
    assert!(crate::timing::parse(deep.as_bytes()).is_err());
    assert!(crate::captions::parse_words_json(&deep).is_err());
    let obj = format!("{}1{}", "{\"a\":".repeat(5000), "}".repeat(5000));
    assert!(crate::project::Project::parse(&obj).is_err());
}

#[test]
fn timing_notes_and_captions_never_panic() {
    let timing = br#"{"schema":"mosio.timing/1","scenes":{"a":{"hit":1.5,"out":2}}}"#;
    let srt = "1\n00:00:01,000 --> 00:00:02,500\nhello\n\n2\n00:00:03,000 --> 00:00:04,000\nworld\n";
    let words = r#"[{"word":"a","start_frame":0.1,"end":0.4},{"text":"b","start_frame":0.5,"end":0.9}]"#;
    let mut r = Rng(0x1234_5678_9abc_def1);
    let dir = tempfile::tempdir().unwrap();
    let p = crate::project::Project::parse(PROJECT).unwrap();
    for _ in 0..iters(3000) {
        let _ = crate::timing::parse(&mutate(timing, &mut r));
        let _ = crate::timing::parse(&random_bytes(&mut r, 200));
        let _ = crate::captions::parse(&String::from_utf8_lossy(&mutate(srt.as_bytes(), &mut r)));
        let _ = crate::captions::parse(&String::from_utf8_lossy(&random_bytes(&mut r, 300)));
        let _ = crate::captions::parse_words_json(&String::from_utf8_lossy(&mutate(words.as_bytes(), &mut r)));
        let v = String::from_utf8_lossy(&mutate(b"1.25s", &mut r)).into_owned();
        let _ = crate::timing::parse_value(&v, &p);
        let _ = crate::media::Rational::parse(&v);
        let rj = serde_json::from_slice(&mutate(br#"{"num":30000,"den":1001}"#, &mut r)).unwrap_or(Value::Null);
        let _ = crate::media::Rational::from_json(&rj);
    }
    // notes: the file is read from the project, so go through the loader
    let notes = json!({"schema": "mosio.notes/1", "notes": [{"id": "n1"}]}).to_string();
    for _ in 0..iters(600) {
        std::fs::create_dir_all(dir.path().join(".mosio")).unwrap();
        for f in ["notes.json", ".mosio/notes.json"] {
            std::fs::write(dir.path().join(f), mutate(notes.as_bytes(), &mut r)).unwrap();
        }
        let _ = crate::notes::load(dir.path());
    }
}

#[test]
fn registry_items_never_panic_and_accepted_paths_are_confined() {
    let mut r = Rng(0xdead_beef_cafe_f00d);
    let paths = ["recipe.md", "example/mosio.json", "../x", "/abs", "a//b", ".hidden", "a/./b", "a\\b", "c:x", "a/..", "é/ü", ""];
    for i in 0..iters(4000) {
        let p = if i % 3 == 0 {
            String::from_utf8_lossy(&random_bytes(&mut r, 40)).into_owned()
        } else {
            paths[r.below(paths.len())].to_string()
        };
        let files = vec![json!({"path": p, "content": "x", "role": "guide"})];
        let doc = json!({"name":"n","type":"mosio:recipe","version":"1","license":"MIT","files":files,"sha256": crate::regns::item_sha256(&files)});
        if crate::regns::validate_item(&doc, "n").is_ok() {
            let safe = !p.starts_with('/')
                && !p.contains(['\\', '\0', ':'])
                && p.split('/').all(|s| !s.is_empty() && s != "." && s != ".." && !s.starts_with('.'));
            assert!(safe, "accepted unsafe path {p:?}");
        }
        let seed = serde_json::to_vec(&doc).unwrap();
        if let Ok(v) = serde_json::from_slice::<Value>(&mutate(&seed, &mut r)) {
            let _ = crate::regns::validate_item(&v, "n");
        }
    }
}

#[test]
fn hyperframes_import_never_panics_on_hostile_html() {
    let seed = r#"<div data-composition-id="c" data-width="1080" data-height="1920" data-duration="5"><p class="x">t</p></div>
<script>window.__timelines = {c: gsap.timeline()};</script>"#;
    let mut r = Rng(0x0123_4567_89ab_cdef);
    let work = tempfile::tempdir().unwrap();
    for i in 0..iters(300) {
        let src = work.path().join(format!("s{i}"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("index.html"), mutate(seed.as_bytes(), &mut r)).unwrap();
        let _ = crate::hyperframes::import(&src, &work.path().join(format!("d{i}")), 30);
    }
}

#[test]
fn beat_analysis_survives_hostile_samples() {
    let mut r = Rng(0xfeed_face_0bad_f00d);
    for i in 0..iters(150) {
        let n = r.below(40_000);
        let special = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX, f32::MIN_POSITIVE, 0.0, -0.0];
        let s: Vec<f32> =
            (0..n)
                .map(|k| {
                    if i % 3 == 0 { special[r.below(special.len())] } else { ((k as f32) * 0.05).sin() * (r.next() % 1000) as f32 / 1000.0 }
                })
                .collect();
        let _ = crate::beats::analyse(&s, [None, Some(30), Some(0), Some(u32::MAX)][r.below(4)], [0, 1, 4, u32::MAX][r.below(4)]);
    }
}
