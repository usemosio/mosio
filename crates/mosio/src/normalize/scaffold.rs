//! A manifest for scene files that came without one (a Codex or Claude run that wrote `scenes/*.html` and nothing else).

use serde_json::json;

const FPS: f64 = 30.0;

/// Every `scenes/*.html` (in path order) is a scene, as long as its `data-duration` says (3 s without it), in the frame its
/// `data-width`/`data-height` say (9:16 without them). None when there is no scene.
pub(super) fn manifest_for(files: &[(String, String)]) -> Option<String> {
    let mut scenes: Vec<&(String, String)> =
        files.iter().filter(|(p, _)| p.starts_with("scenes/") && p.ends_with(".html") && p.matches('/').count() == 1).collect();
    scenes.sort_by(|a, b| a.0.cmp(&b.0));
    let first = scenes.first()?;
    let attr = |html: &str, name: &str| -> Option<f64> {
        let at = html.find(&format!("{name}=\""))? + name.len() + 2;
        html[at..].split('"').next()?.trim().parse().ok()
    };
    let (width, height) = match (attr(&first.1, "data-width"), attr(&first.1, "data-height")) {
        (Some(w), Some(h)) if (100.0..=8192.0).contains(&w) && (100.0..=8192.0).contains(&h) => (w as u32, h as u32),
        _ => (1080, 1920),
    };
    let entries: Vec<_> = scenes
        .iter()
        .enumerate()
        .map(|(i, (path, html))| {
            let stem = path.trim_start_matches("scenes/").trim_end_matches(".html");
            let id: String = stem
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .trim_start_matches('-')
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c.to_ascii_lowercase() } else { '-' })
                .collect();
            let id = if id.is_empty() { format!("scene-{}", i + 1) } else { id };
            let seconds = attr(html, "data-duration").filter(|s| (0.2..=120.0).contains(s)).unwrap_or(3.0);
            json!({ "id": id, "src": path, "frames": (seconds * FPS).round().max(1.0) as u64 })
        })
        .collect();
    let manifest = json!({ "mosio": 1, "name": "Video", "width": width, "height": height, "fps": 30, "scenes": entries });
    serde_json::to_string_pretty(&manifest).ok().map(|t| t + "\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_files_without_a_manifest_get_one() {
        let files = vec![
            ("scenes/02-tip.html".to_string(), "<div data-duration=\"5\" data-width=\"1920\" data-height=\"1080\"></div>".to_string()),
            ("scenes/01-hook.html".to_string(), "<div></div>".to_string()),
        ];
        let m: serde_json::Value = serde_json::from_str(&manifest_for(&files).unwrap()).unwrap();
        assert_eq!(m["scenes"][0]["id"], "hook");
        assert_eq!(m["scenes"][0]["frames"], 90);
        assert_eq!(m["scenes"][1]["frames"], 150);
        assert_eq!(m["width"], 1080, "the first scene (path order) has no size: 9:16");
        assert!(manifest_for(&[]).is_none());
    }
}
