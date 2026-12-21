//! Studio transform overrides for mosio-three stages (frozen with format 1; docs/PROJECT-FORMAT.md).
//!
//! A scene may carry one block
//! `<script type="application/json" data-mosio3d-overrides>{"speaker/grille":{"position":[0,0.1,0]}}</script>`.
//! mosio-three reads it once and, after the scene's `update(t, frame)` on every frame, pins the listed local
//! properties of the objects with those semantic ids. The block lives in the scene HTML, which is already keyed and
//! served, so it adds no dependency, injection or cache-key path; a scene without the block is untouched.
//! Written by `mosio edit <dir> transform3d …`, validated by `mosio check`.

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;

use crate::project::{Issue, Project};
use crate::revision::EditResult;

pub const ATTR: &str = "data-mosio3d-overrides";
/// object ids per block
pub const MAX_ENTRIES: usize = 256;
/// metres
pub const MAX_POSITION: f64 = 1.0e4;
/// degrees
pub const MAX_ROTATION: f64 = 3600.0;
pub const MIN_SCALE: f64 = 1.0e-4;
pub const MAX_SCALE: f64 = 1.0e4;

/// The attribute name exactly (not `data-mosio3d-overrides-x`), optionally with an empty value, like the browser's
/// `script[data-mosio3d-overrides]` selector.
static BLOCK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<script\b([^>]*?)\sdata-mosio3d-overrides(?:\s*=\s*(?:""|''))?((?:[\s/][^>]*)?)>(.*?)</script\s*>"#).unwrap()
});
static COMMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<!--.*?(?:-->|$)").unwrap());
static ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._:/-]{0,127}$").unwrap());

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Override {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[f64; 3]>,
    /// intrinsic XYZ Euler, degrees
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<[f64; 3]>,
}

pub type Overrides = BTreeMap<String, Override>;

/// A located block: byte range of the whole `<script>` element and its parsed content.
#[derive(Debug)]
pub struct Block {
    pub start: usize,
    pub end: usize,
    pub overrides: Overrides,
}

/// Typed validation error: (code, message).
fn bad(code: &'static str, msg: String) -> anyhow::Error {
    anyhow::anyhow!("{code}: {msg}")
}

pub fn check_id(id: &str) -> Result<()> {
    if !ID.is_match(id) {
        return Err(bad(
            "E_OVERRIDES3D_ID",
            format!("{id:?} is not a semantic object id (letters, digits, . _ : / -, max 128, not starting with / or .)"),
        ));
    }
    Ok(())
}

pub fn check_value(prop: &str, v: &[f64; 3]) -> Result<()> {
    let ok = |x: f64| match prop {
        "position" => x.is_finite() && x.abs() <= MAX_POSITION,
        "rotation" => x.is_finite() && x.abs() <= MAX_ROTATION,
        "scale" => x.is_finite() && (MIN_SCALE..=MAX_SCALE).contains(&x.abs()),
        _ => false,
    };
    if !v.iter().all(|&x| ok(x)) {
        let range = match prop {
            "position" => format!("|v| ≤ {MAX_POSITION} m"),
            "rotation" => format!("|v| ≤ {MAX_ROTATION}°"),
            "scale" => format!("{MIN_SCALE} ≤ |v| ≤ {MAX_SCALE}"),
            _ => "position, rotation or scale".into(),
        };
        return Err(bad("E_OVERRIDES3D_VALUE", format!("{prop} {v:?} must be finite with {range}")));
    }
    Ok(())
}

pub fn validate(o: &Overrides) -> Result<()> {
    if o.len() > MAX_ENTRIES {
        return Err(bad("E_OVERRIDES3D_VALUE", format!("{} objects, at most {MAX_ENTRIES}", o.len())));
    }
    for (id, ov) in o {
        check_id(id)?;
        if ov.position.is_none() && ov.rotation.is_none() && ov.scale.is_none() {
            return Err(bad("E_OVERRIDES3D_VALUE", format!("{id} has no position, rotation or scale")));
        }
        for (prop, v) in [("position", &ov.position), ("rotation", &ov.rotation), ("scale", &ov.scale)] {
            if let Some(v) = v {
                check_value(prop, v)?;
            }
        }
    }
    Ok(())
}

/// Find and parse the block. `Ok(None)` when the scene has none; typed errors for a duplicate block, a block that
/// is not `type="application/json"`, malformed JSON, unknown fields, bad ids or out-of-range values.
pub fn find(html: &str) -> Result<Option<Block>> {
    // a block inside an HTML comment is inert for the browser, so it is not a block for mosio either
    let comments: Vec<(usize, usize)> = COMMENT.find_iter(html).map(|m| (m.start(), m.end())).collect();
    let live = |c: &regex::Captures| {
        let at = c.get(0).map_or(0, |m| m.start());
        !comments.iter().any(|(a, b)| (*a..*b).contains(&at))
    };
    let mut it = BLOCK.captures_iter(html).filter(live);
    let Some(c) = it.next() else { return Ok(None) };
    if it.next().is_some() {
        return Err(bad("E_OVERRIDES3D_JSON", format!("more than one {ATTR} block")));
    }
    let attrs = format!("{} {}", &c[1], &c[2]);
    if !Regex::new(r#"(?i)\btype\s*=\s*["']application/json["']"#).unwrap().is_match(&attrs) {
        return Err(bad("E_OVERRIDES3D_JSON", format!("the {ATTR} block must be <script type=\"application/json\">")));
    }
    let m = c.get(0).unwrap();
    let overrides: Overrides = serde_json::from_str(c[3].trim()).map_err(|e| bad("E_OVERRIDES3D_JSON", format!("{ATTR} block: {e}")))?;
    validate(&overrides)?;
    Ok(Some(Block { start: m.start(), end: m.end(), overrides }))
}

/// The block as written by mosio: sorted keys, compact, never contains `</` (ids and numbers only, `<` escaped).
pub fn render(o: &Overrides) -> String {
    let json = serde_json::to_string(o).expect("overrides serialise").replace('<', "\\u003c");
    format!("<script type=\"application/json\" {ATTR}>{json}</script>")
}

/// Parse "x,y,z" (finite numbers).
pub fn parse_vec(s: &str) -> Result<[f64; 3]> {
    let parts: Vec<f64> = s
        .split(',')
        .map(|p| p.trim().parse::<f64>())
        .collect::<std::result::Result<_, _>>()
        .map_err(|_| bad("E_OVERRIDES3D_VALUE", format!("{s:?} is not x,y,z")))?;
    match parts.as_slice() {
        [x, y, z] => Ok([*x, *y, *z]),
        _ => Err(bad("E_OVERRIDES3D_VALUE", format!("{s:?} is not x,y,z"))),
    }
}

/// Set (or with `value = None`, remove) one local property of one object in a scene's block. Writes the scene file
/// atomically; called inside the revision guard like every other edit op.
pub fn edit(dir: &Path, scene: &str, id: &str, prop: &str, value: Option<[f64; 3]>) -> Result<EditResult> {
    check_id(id)?;
    if !matches!(prop, "position" | "rotation" | "scale") {
        return Err(bad("E_OVERRIDES3D_VALUE", format!("unknown property {prop:?} (position, rotation or scale)")));
    }
    if let Some(v) = &value {
        check_value(prop, v)?;
    }
    let p = Project::load(dir)?;
    let s = p.scenes.iter().find(|s| s.id == scene).with_context(|| format!("E_UNKNOWN_SCENE: no scene {scene:?}"))?;
    let path = dir.join(&s.src);
    let html = read_scene(dir, &s.src)?;
    if !uses_mosio_three(&html) {
        bail!("E_OVERRIDES3D_SCENE: scene {scene} does not load mosio-three, so nothing would apply the override");
    }
    let block = find(&html)?;
    let mut o = block.as_ref().map(|b| b.overrides.clone()).unwrap_or_default();
    let entry = o.entry(id.to_string()).or_default();
    let slot = match prop {
        "position" => &mut entry.position,
        "rotation" => &mut entry.rotation,
        _ => &mut entry.scale,
    };
    *slot = value;
    if *entry == Override::default() {
        o.remove(id);
    }
    validate(&o)?;
    let new = match (&block, o.is_empty()) {
        (Some(b), true) => format!("{}{}", &html[..b.start], html[b.end..].strip_prefix('\n').unwrap_or(&html[b.end..])),
        (Some(b), false) => format!("{}{}{}", &html[..b.start], render(&o), &html[b.end..]),
        (None, true) => html,
        (None, false) => {
            let at = insertion_point(&html).context("E_OVERRIDES3D_SCENE: scene has no </head> or </body> to place the block before")?;
            format!("{}{}\n{}", &html[..at], render(&o), &html[at..])
        }
    };
    // nothing to change (e.g. reset of a pin that does not exist): leave the file alone
    if new.as_bytes() != std::fs::read(&path).unwrap_or_default().as_slice() {
        crate::revision::atomic_write(dir, &path, new.as_bytes())?;
    }
    Ok(EditResult { file: s.src.clone(), ids: vec![id.to_string()], scenes: vec![scene.to_string()] })
}

/// Read a scene file the way the other edit ops' writes are confined: project-relative path, no symlinks, size-capped.
fn read_scene(dir: &Path, src: &str) -> Result<String> {
    if !crate::safefs::plain_relative(Path::new(src)) {
        bail!("E_PATH: scene path {src:?} must be project-relative without '..'");
    }
    let bytes =
        crate::safefs::Root::open(dir)?.read(Path::new(src), 16 << 20)?.with_context(|| format!("E_SCENE_READ: {src} does not exist"))?;
    String::from_utf8(bytes).with_context(|| format!("E_SCENE_READ: {src} is not UTF-8"))
}

fn uses_mosio_three(html: &str) -> bool {
    html.contains("/_lib/mosio-three@")
}

fn insertion_point(html: &str) -> Option<usize> {
    let lower = html.to_ascii_lowercase();
    lower.find("</head>").or_else(|| lower.find("</body>"))
}

/// `mosio check` issues for every scene's block (kept in its own function so check stays easy to merge).
pub fn check_issues(p: &Project, dir: &Path) -> Vec<Issue> {
    let mut out = Vec::new();
    for s in &p.scenes {
        let Ok(html) = read_scene(dir, &s.src) else { continue };
        match find(&html) {
            Ok(None) => {}
            Ok(Some(_)) if !uses_mosio_three(&html) => out.push(Issue {
                code: "E_OVERRIDES3D_SCENE",
                message: format!("scene {} has a {ATTR} block but does not load mosio-three", s.id),
                fix: "remove the block or load /_lib/mosio-three@…".into(),
            }),
            Ok(Some(_)) => {}
            Err(e) => {
                let msg = format!("{e:#}");
                let code = ["E_OVERRIDES3D_JSON", "E_OVERRIDES3D_ID", "E_OVERRIDES3D_VALUE"]
                    .into_iter()
                    .find(|c| msg.starts_with(c))
                    .unwrap_or("E_OVERRIDES3D_JSON");
                out.push(Issue {
                    code,
                    message: format!("{}: {msg}", s.src),
                    fix: format!("fix or remove the {ATTR} block (mosio edit … transform3d writes it)"),
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(html: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("mosio-ov3d-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("scenes")).unwrap();
        std::fs::write(
            d.join("mosio.json"),
            r#"{"mosio":0,"name":"t","width":64,"height":64,"fps":30,"scenes":[{"id":"a","src":"scenes/a.html","frames":3}]}"#,
        )
        .unwrap();
        std::fs::write(d.join("scenes/a.html"), html).unwrap();
        d
    }
    const SCENE: &str = "<html><head><title>a</title></head><body><script type=\"module\">import \"/_lib/mosio-three@0.1.0/mosio-three.js\";</script></body></html>";

    #[test]
    fn no_block_is_none_and_edit_round_trips() {
        assert!(find(SCENE).unwrap().is_none());
        let d = project(SCENE);
        edit(&d, "a", "speaker/grille", "position", Some([0.0, 0.1, -0.2])).unwrap();
        edit(&d, "a", "speaker/grille", "rotation", Some([0.0, 90.0, 0.0])).unwrap();
        let html = std::fs::read_to_string(d.join("scenes/a.html")).unwrap();
        let b = find(&html).unwrap().unwrap();
        assert_eq!(b.overrides["speaker/grille"].position, Some([0.0, 0.1, -0.2]));
        assert_eq!(b.overrides["speaker/grille"].rotation, Some([0.0, 90.0, 0.0]));
        assert!(html.contains("</script>\n</head>"), "block placed before </head>: {html}");
        // removing every property removes the block and restores the original bytes
        edit(&d, "a", "speaker/grille", "position", None).unwrap();
        edit(&d, "a", "speaker/grille", "rotation", None).unwrap();
        assert_eq!(std::fs::read_to_string(d.join("scenes/a.html")).unwrap(), SCENE);
    }

    #[test]
    fn rejects_bad_ids_values_and_json() {
        let d = project(SCENE);
        for (id, prop, v) in [
            ("/assets/x", "position", [0.0; 3]),
            ("a</script>", "position", [0.0; 3]),
            ("ok", "position", [f64::NAN, 0.0, 0.0]),
            ("ok", "position", [1.0e5, 0.0, 0.0]),
            ("ok", "rotation", [0.0, 4000.0, 0.0]),
            ("ok", "scale", [0.0, 1.0, 1.0]),
            ("ok", "matrix", [0.0; 3]),
        ] {
            assert!(edit(&d, "a", id, prop, Some(v)).is_err(), "{id} {prop} {v:?}");
        }
        assert!(format!("{:#}", edit(&d, "zz", "ok", "position", Some([0.0; 3])).unwrap_err()).contains("E_UNKNOWN_SCENE"));
        let block = |j: &str| format!("<script type=\"application/json\" {ATTR}>{j}</script>");
        assert!(format!("{:#}", find(&block("{")).unwrap_err()).starts_with("E_OVERRIDES3D_JSON"));
        assert!(format!("{:#}", find(&block(r#"{"a":{"position":[0,0,0],"x":1}}"#)).unwrap_err()).starts_with("E_OVERRIDES3D_JSON"));
        assert!(format!("{:#}", find(&block(r#"{"a":{"scale":[1,1,1e9]}}"#)).unwrap_err()).starts_with("E_OVERRIDES3D_VALUE"));
        assert!(format!("{:#}", find(&block(r#"{"/x":{"scale":[1,1,1]}}"#)).unwrap_err()).starts_with("E_OVERRIDES3D_ID"));
        assert!(find(&format!("<script {ATTR}>{{}}</script>")).is_err(), "type must be application/json");
        assert!(find(&format!("{}{}", block("{}"), block("{}"))).is_err(), "one block only");
    }

    #[test]
    fn check_reports_typed_issues() {
        let d =
            project(&SCENE.replace(
                "</head>",
                &format!("<script type=\"application/json\" {ATTR}>{{\"a\":{{\"position\":[1e9,0,0]}}}}</script></head>"),
            ));
        let p = Project::load(&d).unwrap();
        let issues = check_issues(&p, &d);
        assert_eq!(issues.iter().map(|i| i.code).collect::<Vec<_>>(), ["E_OVERRIDES3D_VALUE"]);
        let plain = project("<html><head></head><body></body></html>");
        assert!(check_issues(&Project::load(&plain).unwrap(), &plain).is_empty());
        assert!(edit(&plain, "a", "x", "position", Some([0.0; 3])).is_err(), "scene without mosio-three");
    }

    #[test]
    fn block_matching_follows_the_browser() {
        let b = |attrs: &str| format!("<script type=\"application/json\" {attrs}>{{\"a\":{{\"scale\":[1,1,1]}}}}</script>");
        assert!(find(&b("data-mosio3d-overrides")).unwrap().is_some());
        assert!(find(&b("data-mosio3d-overrides=\"\"")).unwrap().is_some());
        assert!(find(&b("data-mosio3d-overrides-x")).unwrap().is_none(), "another attribute name");
        assert!(find(&format!("<!-- {} -->", b("data-mosio3d-overrides"))).unwrap().is_none(), "commented out");
        assert!(
            find(&format!("<!-- old {} -->{}", b("data-mosio3d-overrides"), b("data-mosio3d-overrides"))).unwrap().is_some(),
            "one live block"
        );
    }

    #[test]
    fn reset_of_a_missing_pin_does_not_rewrite_and_paths_are_confined() {
        let d = project(SCENE);
        let before = std::fs::metadata(d.join("scenes/a.html")).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        edit(&d, "a", "speaker/grille", "position", None).unwrap();
        assert_eq!(std::fs::metadata(d.join("scenes/a.html")).unwrap().modified().unwrap(), before);
        assert!(read_scene(&d, "../x.html").is_err());
        assert!(read_scene(&d, "/etc/passwd").is_err());
    }

    #[test]
    fn rendered_block_never_closes_the_script() {
        let mut o = Overrides::new();
        o.insert("a/b".into(), Override { position: Some([1.0, 2.0, 3.0]), ..Default::default() });
        let s = render(&o);
        assert_eq!(s.matches("</script>").count(), 1);
        assert_eq!(find(&s).unwrap().unwrap().overrides, o);
    }
}
