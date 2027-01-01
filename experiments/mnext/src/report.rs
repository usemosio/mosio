//! What a render says beside its pictures: notes, and why a page was not rendered.
use serde_json::json;

/// What the result says without stopping the render.
pub(crate) static NOTES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
pub(crate) fn note(n: String) { let mut l = NOTES.lock().unwrap(); if !l.contains(&n) { l.push(n); } }

/// Ends a render that would not look the way Chromium draws the page: says why, leaves no file.
pub(crate) fn refuse(what: &[String], out: Option<&str>) -> ! {
    eprintln!("mnext: not rendered. This page uses what mnext does not draw the way Chromium does:");
    for w in what { eprintln!("  - {w}"); }
    eprintln!("Render it with Chromium, or pass --allow <start of a line above>[,...] (or --allow all) to render it anyway.");
    if let Some(o) = out { let _ = std::fs::remove_file(o); }
    crate::stop::leave();
    println!("{}", json!({ "rendered": false, "unsupported": what }));
    std::process::exit(3)
}
