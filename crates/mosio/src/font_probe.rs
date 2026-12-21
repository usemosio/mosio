//! `W_FONT_FALLBACK`: text a render draws with another font than the one it asked for.
//!
//! A scene that names a family which is neither declared with @font-face nor installed gets the browser's default font
//! (DejaVu Sans on Linux) without any error, so a render on another machine can quietly differ. Once per scene and render,
//! right after the page loads, [`probe`] finds the visible text, asks the browser which fonts it was really drawn with
//! (`CSS.getPlatformFontsForNode`) and records a warning for each family that was not used. [`take`] hands them to the
//! render report. Best effort: a probe that fails reports nothing, and text a scene adds later is not seen.

use crate::cdp::Page;
use crate::lifecycle::LockRecover;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::Mutex;
use std::time::Duration;

/// The render server the state belongs to (a new one starts empty), the scenes already probed, the warnings found.
struct State {
    origin: String,
    probed: BTreeSet<String>,
    found: Vec<Value>,
}

static STATE: Mutex<State> = Mutex::new(State { origin: String::new(), probed: BTreeSet::new(), found: Vec::new() });

/// The warnings the pages of this render found, one per scene, family and weight.
pub fn take() -> Vec<Value> {
    let mut seen = BTreeSet::new();
    std::mem::take(&mut STATE.lock_or_recover().found)
        .into_iter()
        .filter(|w| seen.insert(format!("{}|{}|{}", w["scene"], w["family"], w["weight"])))
        .collect()
}

/// Visible text elements, one per requested family, weight and style (at most 32), each tagged `data-mosio-fp="<index>"`
/// so the probe can find it through the DOM domain; returns `[{ family, weight }]` (the first family of `font-family`).
const PROBE_JS: &str = r#"(() => {
  const generic = new Set(["serif","sans-serif","monospace","cursive","fantasy","system-ui","ui-sans-serif","ui-serif","ui-monospace","emoji","math","fangsong"]);
  const seen = new Map(), out = [];
  for (const el of document.body ? document.body.querySelectorAll("*") : []) {
    if (out.length >= 32) break;
    let text = false;
    for (const n of el.childNodes) if (n.nodeType === 3 && n.nodeValue.trim()) { text = true; break; }
    if (!text) continue;
    const cs = getComputedStyle(el);
    if (cs.display === "none" || cs.visibility === "hidden") continue;
    const family = cs.fontFamily.split(",")[0].trim().replace(/^["']|["']$/g, "");
    if (!family || generic.has(family.toLowerCase())) continue;
    const key = family + "|" + cs.fontWeight + "|" + cs.fontStyle;
    if (seen.has(key)) continue;
    seen.set(key, 1);
    el.setAttribute("data-mosio-fp", String(out.length));
    out.push({ family, weight: cs.fontWeight });
  }
  return out;
})()"#;

/// The platform fonts a node was drawn with when none of them is the requested family: those names. A font loaded from
/// the project (`isCustomFont`) always counts as the requested one.
fn fallback(requested: &str, fonts: &[Value]) -> Option<Vec<String>> {
    let used: Vec<String> = fonts.iter().filter_map(|x| x["familyName"].as_str().map(String::from)).collect();
    let want = requested.to_lowercase();
    let ok = fonts.iter().any(|x| x["isCustomFont"] == true)
        || used.iter().any(|u| u.eq_ignore_ascii_case(requested) || u.to_lowercase().starts_with(&want));
    (!used.is_empty() && !ok).then_some(used)
}

/// Probe one scene's freshly loaded page (the first page of each scene per render server only).
pub fn probe(p: &Page, origin: &str, scene: &str) {
    {
        let mut st = STATE.lock_or_recover();
        if st.origin != origin {
            *st = State { origin: origin.to_string(), probed: BTreeSet::new(), found: Vec::new() };
        }
        if !st.probed.insert(scene.to_string()) {
            return;
        }
    }
    let Ok(list) = p.eval(PROBE_JS, Duration::from_secs(10)) else { return };
    let Some(list) = list.as_array().filter(|l| !l.is_empty()) else { return };
    let _ = p.call("DOM.enable", json!({}));
    let _ = p.call("CSS.enable", json!({}));
    if let Ok(doc) = p.call("DOM.getDocument", json!({ "depth": 0 })) {
        let root = doc["root"]["nodeId"].clone();
        for (i, it) in list.iter().enumerate() {
            let requested = it["family"].as_str().unwrap_or("");
            let sel = format!("[data-mosio-fp=\"{i}\"]");
            let Ok(q) = p.call("DOM.querySelector", json!({ "nodeId": root, "selector": sel })) else { continue };
            let Ok(f) = p.call("CSS.getPlatformFontsForNode", json!({ "nodeId": q["nodeId"] })) else { continue };
            let fonts = f["fonts"].as_array().map(Vec::as_slice).unwrap_or_default();
            if let Some(used) = fallback(requested, fonts) {
                let w = it["weight"].as_str().unwrap_or("400");
                STATE.lock_or_recover().found.push(json!({ "code": "W_FONT_FALLBACK", "scene": scene, "family": requested,
                    "weight": w, "used": used,
                    "message": format!("scene '{scene}': text asks for \"{requested}\" (weight {w}) but is drawn with {used:?}; the font did not load, so this render differs from one where it does"),
                    "fix": format!("declare an @font-face for \"{requested}\" with a file in assets/ (woff2 or ttf), or use a family the toolchain pins (Inter, DejaVu Sans, Noto Color Emoji)") }));
            }
        }
    }
    let _ =
        p.eval("document.querySelectorAll('[data-mosio-fp]').forEach(e => e.removeAttribute('data-mosio-fp'))", Duration::from_secs(10));
    let _ = p.call("CSS.disable", json!({}));
    let _ = p.call("DOM.disable", json!({}));
}

#[cfg(test)]
mod tests {
    use super::fallback;
    use serde_json::json;

    /// A requested family that was drawn with another one is a fallback; the project's own font file never is.
    #[test]
    fn fallback_is_reported_only_when_the_family_was_not_used() {
        let dejavu = [json!({ "familyName": "DejaVu Sans", "isCustomFont": false })];
        assert_eq!(fallback("Inter", &dejavu), Some(vec!["DejaVu Sans".to_string()]));
        assert_eq!(fallback("Inter", &[json!({ "familyName": "Inter Variable", "isCustomFont": false })]), None);
        assert_eq!(fallback("Poppins", &[json!({ "familyName": "Poppins Medium", "isCustomFont": true })]), None);
        assert_eq!(fallback("Inter", &[]), None);
    }
}
