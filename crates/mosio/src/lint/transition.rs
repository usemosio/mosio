use super::*;

// ---------------------------------------------------------------------------------------------------------------
// Scene changes: one transition family for most seams of a project (W_MOTION_SAME_TRANSITION).

/// How a scene visibly starts and ends, as far as a scene-level tween or a transition primitive shows it.
#[derive(Debug, Default, Clone, PartialEq)]
pub(super) struct SceneHints {
    /// a transition at the end of the scene (family or primitive name)
    pub(super) exit: Option<String>,
    /// a transition at the start of the scene
    pub(super) enter: Option<String>,
}

pub(super) static TRANSITION_PRIM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"MosioPrims\.(iris|zoomThrough|blurSwap|dipToColor)\s*\(").unwrap());
pub(super) static PRIM_MODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\bmode\s*:\s*['"](in|out|between)['"]"#).unwrap());

/// The family a transition name belongs to; kinds that look alike to a viewer share one.
pub(super) fn family(kind: &str) -> String {
    let k = kind.strip_prefix("mosio.").unwrap_or(kind);
    match k {
        "push-left" | "slide" => "slide",
        "wipe-left" | "wipe" => "wipe",
        "crossfade" | "fade" => "crossfade",
        "zoom-through" | "zoom" => "zoom",
        "blur-swap" | "blur" => "blur",
        other => other,
    }
    .to_string()
}

/// A scene-level tween named by what a viewer sees. None when it only moves small parts.
pub(super) fn tween_kind(t: &Tween) -> Option<&'static str> {
    let props = t.props();
    let has = |ks: &[&str]| props.iter().any(|p| ks.contains(p));
    if has(&["clipPath", "clip"]) {
        Some("wipe")
    } else if has(&["x", "xPercent", "y", "yPercent"]) {
        Some("slide")
    } else if has(&["scale", "scaleX", "scaleY"]) {
        Some("zoom")
    } else if has(&["filter"]) {
        Some("blur")
    } else if has(&["opacity", "autoAlpha"]) {
        Some("fade")
    } else {
        None
    }
}

/// True when the tween moves a whole scene (body, or an element or selector named "scene").
pub(super) fn scene_level(sc: &Scan, t: &Tween) -> bool {
    let named = |x: &str| {
        let x = x.to_ascii_lowercase();
        x == "body" || x == "html" || x.contains("scene")
    };
    match &t.els {
        Some(els) if !els.is_empty() => els.iter().any(|&i| {
            let e = &sc.dom.els[i];
            e.tag == "body"
                || e.tag == "html"
                || e.id.as_deref().is_some_and(named)
                || e.classes.iter().any(|c| named(c))
                || e.attrs.get("data-mosio-id").is_some_and(|v| v.to_ascii_lowercase().ends_with("/scene"))
        }),
        _ => t.selector.as_deref().is_some_and(named),
    }
}

pub(super) fn scene_hints(s: &Scene, fps: f64, sc: &Scan) -> SceneHints {
    let scene_s = s.frames as f64 / fps;
    let mut h = SceneHints::default();
    for t in &sc.tweens {
        let (Some(start), Some(kind)) = (t.start, tween_kind(t)) else { continue };
        if t.in_async || !scene_level(sc, t) {
            continue;
        }
        if h.exit.is_none() && (t.method == "to" || t.method == "fromTo") && start >= scene_s - SEAM_WINDOW_S - EPS && start < scene_s {
            h.exit = Some(kind.to_string());
        }
        if h.enter.is_none() && (t.method == "from" || t.method == "fromTo") && start <= SEAM_WINDOW_S * 0.5 + EPS {
            h.enter = Some(kind.to_string());
        }
    }
    // transition primitives in the scene's own page (not the shared bundle that defines them)
    let page = &sc.files[0].1;
    for m in TRANSITION_PRIM.captures_iter(page).take(MAX_TWEENS) {
        let at = m.get(0).map_or(0, |x| x.end());
        let mut end = (at + 400).min(page.len());
        while !page.is_char_boundary(end) {
            end -= 1;
        }
        let window = &page[at..end];
        let window = window.split(");").next().unwrap_or(window);
        let name = match &m[1] {
            "zoomThrough" => "zoom-through",
            "blurSwap" => "blur-swap",
            "dipToColor" => "dip-to-color",
            o => o,
        };
        match PRIM_MODE.captures(window).map(|c| c[1].to_string()).as_deref() {
            Some("in") => h.enter.get_or_insert_with(|| name.to_string()),
            _ => h.exit.get_or_insert_with(|| name.to_string()),
        };
    }
    h
}

/// `W_MOTION_SAME_TRANSITION`: one transition family on most scene changes. Hard cuts are the default and plain
/// crossfades are the neutral seam; neither counts as the repeated family (both still count as scene changes). Linear in the number of scenes.
pub(super) fn same_transition(p: &Project, hints: &BTreeMap<String, SceneHints>) -> Vec<Issue> {
    let changes = p.scenes.len().saturating_sub(1);
    if changes < SAME_TRANSITION_MIN {
        return Vec::new();
    }
    let mut by_pair: BTreeMap<(&str, &str), &str> = BTreeMap::new();
    for t in &p.transitions {
        by_pair.entry((t.from.as_str(), t.to.as_str())).or_insert_with(|| t.effect());
    }
    let mut fam: BTreeMap<String, usize> = BTreeMap::new();
    let mut raw: BTreeMap<String, usize> = BTreeMap::new();
    for w in p.scenes.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        let kind = by_pair
            .get(&(a.id.as_str(), b.id.as_str()))
            .map(|k| k.to_string())
            .or_else(|| hints.get(&a.id).and_then(|h| h.exit.clone()))
            .or_else(|| hints.get(&b.id).and_then(|h| h.enter.clone()));
        if let Some(k) = kind {
            *fam.entry(family(&k)).or_default() += 1;
            *raw.entry(k).or_default() += 1;
        }
    }
    // a plain dissolve is the neutral seam (viewers do not read it as an effect), so it is never the family that repeats
    fam.remove("crossfade");
    let Some((top, &n)) = fam.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))) else { return Vec::new() };
    if n < SAME_TRANSITION_MIN || n * 10 <= SAME_TRANSITION_TENTHS * changes {
        return Vec::new();
    }
    let detail = raw.iter().filter(|(k, _)| family(k) == *top).map(|(k, c)| format!("{k} x{c}")).collect::<Vec<_>>().join(", ");
    vec![Issue {
        code: "W_MOTION_SAME_TRANSITION",
        message: format!("project: {n} of {changes} scene changes use the same transition, '{top}' ({detail})"),
        fix: "keep a hard cut by default and add a soft transition only where the story changes; vary the kind: crossfade for a gentle change, \
              wipe-left for a section turn, iris, zoom-through, blur-swap or dip-to-color (a chapter break) from the primitives"
            .into(),
    }]
}

// ---------------------------------------------------------------------------------------------------------------
// A 3D scene joined by a flat slide or wipe (W_3D_2D_TRANSITION).

/// A `webgl` / `webgl2` canvas context, spaced any way.
static WEBGL_CONTEXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"getContext\s*\(\s*["'`]webgl"#).unwrap());

/// Whether scene code draws with WebGL: three.js or a `webgl` canvas context.
pub(super) fn draws_3d(code: &str) -> bool {
    ["WebGLRenderer", "/_lib/three@", "THREE."].iter().any(|s| code.contains(s)) || WEBGL_CONTEXT.is_match(code)
}

/// A `push-left` or `wipe-left` (a flat 2D move) at a seam where a scene drawn in 3D starts or ends: the renderer slides a
/// still-looking picture of the world across the frame, which reads as a slideshow rather than one camera (Gemini CLI
/// feedback, 2026-12-20). One finding per such seam.
pub(super) fn flat_seam_on_3d(p: &Project, webgl: &BTreeSet<String>) -> Vec<Issue> {
    // the first entry of a seam is the one rendered (as in `same_transition`)
    let mut seen: BTreeSet<(&str, &str)> = BTreeSet::new();
    p.transitions
        .iter()
        .filter(|t| seen.insert((t.from.as_str(), t.to.as_str())))
        .filter(|t| matches!(family(t.effect()).as_str(), "slide" | "wipe"))
        .filter_map(|t| {
            let world = [&t.from, &t.to].into_iter().find(|id| webgl.contains(id.as_str()))?;
            Some(Issue {
                code: "W_3D_2D_TRANSITION",
                message: format!(
                    "project: the {} from '{}' to '{}' slides a flat picture of a 3D scene ('{world}' draws with WebGL)",
                    t.effect(),
                    t.from,
                    t.to
                ),
                fix:
                    "remove this transition (`transitions: []`, or drop this seam's entry) and hand the camera over instead: the outgoing \
                      scene ends on a camera move the next one continues in the same direction (or one shared world and timeline); \
                      otherwise keep a hard cut"
                        .into(),
            })
        })
        .collect()
}
