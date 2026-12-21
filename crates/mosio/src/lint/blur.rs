use super::*;

// ---------------------------------------------------------------------------------------------------------------
// Motion blur cost (W_MOTION_BLUR_COST). `__mosio.motionBlur` makes every covered frame `samples` captures (a frame
// that did not change over its shutter costs two), so blur belongs on the fast beats, given as `ranges`. Reported when
// a call has no `ranges` (the whole scene is covered) or its literal ranges cover more than half of the scene.

static BLUR_CALL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"__mosio\s*\.\s*motionBlur\s*\(").unwrap());
static SAMPLES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bsamples\s*:\s*(\d+)").unwrap());
static RANGES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\branges\s*:").unwrap());
static PAIR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\s*(-?\d+(?:\.\d+)?)\s*,\s*(-?\d+(?:\.\d+)?)\s*\]").unwrap());

/// Share of the scene above which blur is reported as too costly.
const BLUR_MAX_SHARE: f64 = 0.5;

/// The text of the call's argument list (up to the matching parenthesis), from the blanked script.
fn args(skel: &str, open: usize) -> &str {
    let mut depth = 0usize;
    for (i, c) in skel[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return &skel[open + 1..open + i];
                }
            }
            _ => {}
        }
    }
    &skel[open + 1..]
}

/// Seconds of `[0, scene_s]` covered by the union of `ranges`.
pub(super) fn covered(ranges: &[(f64, f64)], scene_s: f64) -> f64 {
    let mut r: Vec<(f64, f64)> = ranges.iter().map(|&(a, b)| (a.max(0.0), b.min(scene_s))).filter(|(a, b)| b > a).collect();
    r.sort_by(|x, y| x.0.total_cmp(&y.0));
    let (mut total, mut end) = (0.0, f64::NEG_INFINITY);
    for (a, b) in r {
        let a = a.max(end);
        if b > a {
            total += b - a;
            end = b;
        }
    }
    total
}

pub(super) fn motion_blur_cost(sc: &Scan, scene_s: f64) -> Vec<Finding> {
    let mut out = Vec::new();
    for (ji, js) in sc.scripts.iter().enumerate() {
        for m in BLUR_CALL.find_iter(&js.skel) {
            let a = args(&js.skel, m.end() - 1);
            let samples = SAMPLES.captures(a).and_then(|c| c[1].parse::<u32>().ok()).unwrap_or(8);
            let share = if RANGES.is_match(a) {
                let pairs: Vec<(f64, f64)> = PAIR.captures_iter(a).filter_map(|c| Some((c[1].parse().ok()?, c[2].parse().ok()?))).collect();
                if pairs.is_empty() || scene_s <= 0.0 {
                    continue; // computed ranges: not guessed
                }
                covered(&pairs, scene_s) / scene_s
            } else {
                1.0
            };
            if share <= BLUR_MAX_SHARE {
                continue;
            }
            let what = if share >= 1.0 - 1e-9 && !RANGES.is_match(a) {
                "the whole scene (no `ranges`)".to_string()
            } else {
                format!("{}% of the scene", (share * 100.0).round())
            };
            out.push(Finding {
                code: "W_MOTION_BLUR_COST",
                file: sc.files[js.file].0.clone(),
                line: sc.line(ji, m.start()),
                message: format!(
                    "motion blur covers {what}: each moving frame there costs {samples} captures, so this scene renders up to about {samples}x slower"
                ),
                fix: "give `ranges` around the fast moves only (a whip, a strike, a slam: usually 0.2 to 0.8 s each); held and slow frames look the same without blur".into(),
            });
        }
    }
    out
}
