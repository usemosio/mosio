use super::*;

// ---------------------------------------------------------------------------------------------------------------
// Rules

#[cfg(test)]
pub(super) fn lint_scene(p: &Project, s: &Scene, files: &[(String, String)]) -> Vec<Finding> {
    lint_with(p, s, &scan(files))
}

pub(super) fn lint_with(p: &Project, s: &Scene, sc: &Scan) -> Vec<Finding> {
    if let Some(why) = &sc.skipped {
        return vec![skipped(&sc.files[0].0, why.clone())];
    }
    let mut out = nondeterministic_apis(sc);
    out.extend(replay_fallback(sc));
    out.extend(big_canvas(sc));
    out.extend(nested_svg_transforms(sc));
    out.extend(motion_blur_cost(sc, s.frames as f64 / p.fps.as_f64().max(1.0)));
    if sc.tweens.is_empty() && sc.tls.is_empty() && !sc.scripts.iter().any(|j| RANDOM_CALL.is_match(&j.skel)) {
        return out;
    }
    let fps = p.fps.as_f64().max(1.0);
    let scene_s = s.frames as f64 / fps;
    let mut add = |t_file: usize, line: usize, code: &'static str, message: String, fix: String| {
        out.push(Finding { code, file: sc.files[t_file].0.clone(), line, message, fix });
    };

    // --- GSAP ---------------------------------------------------------------------------------------------------
    for t in &sc.tweens {
        if t.repeat < 0 {
            let cycle = t.len_one();
            let fix = if cycle > EPS && scene_s > 0.0 {
                let left = scene_s - t.start.unwrap_or(0.0);
                let n = ((left / cycle).floor() as i64 - 1).max(0);
                format!("set repeat: {n} ({} cycles of {}s fit the {}s left in the scene)", n + 1, fmt_s(cycle), fmt_s(left))
            } else {
                "set a finite repeat that fits the scene length".into()
            };
            add(
                t.file,
                t.line,
                "W_GSAP_REPEAT_INFINITE",
                format!("{} on {} repeats forever (repeat: -1); the timeline's duration becomes infinite", t.method, t.label()),
                fix,
            );
        }
    }
    for (name, tl) in &sc.tls {
        if tl.vars.get("repeat").and_then(|v| num(v)).is_some_and(|r| r < 0.0) {
            let f = sc.scripts[tl.file].file;
            add(
                f,
                tl.line,
                "W_GSAP_REPEAT_INFINITE",
                format!("timeline '{name}' repeats forever (repeat: -1); its duration becomes infinite"),
                "set a finite repeat that fits the scene length".into(),
            );
        }
    }
    for (ji, js) in sc.scripts.iter().enumerate() {
        for m in RANDOM_CALL.find_iter(&js.skel) {
            add(
                js.file,
                sc.line(ji, m.start()),
                "W_GSAP_RANDOM",
                "random values in the animation: they change whenever tweens are added or reordered, so a small edit moves unrelated elements".into(),
                "write the values as literals (or compute them once from a fixed list) so the same edit always renders the same motion".into(),
            );
        }
    }
    // GSAP's "random(...)" string values, only where GSAP reads them: the values of a tween's vars
    for t in &sc.tweens {
        let random_str = |v: &String| string_lit(v).is_some_and(|x| x.trim_start().starts_with("random("));
        if t.from.values().chain(t.to.values()).any(random_str) {
            add(
                t.file,
                t.line,
                "W_GSAP_RANDOM",
                "random values in the animation: they change whenever tweens are added or reordered, so a small edit moves unrelated elements".into(),
                "write the values as literals (or compute them once from a fixed list) so the same edit always renders the same motion".into(),
            );
        }
    }
    for (i, t) in sc.tweens.iter().enumerate() {
        if t.method == "from"
            && let Some(op) = ["opacity", "autoAlpha"].iter().find(|k| t.from.contains_key(**k))
        {
            let hidden_css = t.els.as_ref().is_some_and(|e| !e.is_empty() && e.iter().all(|x| sc.dom.hidden(*x)));
            let hidden_set = sc.tweens[..i].iter().any(|o| {
                o.method == "set"
                    && o.same_target(t)
                    && ["opacity", "autoAlpha"].iter().any(|k| o.to.get(*k).and_then(|v| num(v)) == Some(0.0))
            });
            if hidden_css || hidden_set {
                let v = t.from.get(*op).cloned().unwrap_or_default();
                add(
                    t.file,
                    t.line,
                    "W_GSAP_FROM_HIDDEN",
                    format!(
                        "from() animates {op} of {} from {v} to its current value, but the element starts hidden, so it never becomes visible",
                        t.label()
                    ),
                    format!(
                        "use fromTo({}, {{ {op}: {v} }}, {{ {op}: 1, ... }}), or remove the initial opacity: 0 / visibility: hidden",
                        t.label().replace('\'', "\"")
                    ),
                );
            }
        }
    }
    for (i, b) in sc.tweens.iter().enumerate() {
        if b.tl == "gsap" {
            continue;
        }
        for a in &sc.tweens[..i] {
            if a.tl != b.tl || !a.same_target(b) {
                continue;
            }
            let (Some(sa), Some(ea), Some(sb), Some(eb)) = (a.start, a.end(), b.start, b.end()) else { continue };
            if ea - sa <= EPS || eb - sb <= EPS || sb >= ea - EPS || sa >= eb - EPS {
                continue;
            }
            let pa = a.props();
            let shared: Vec<&str> = b.props().into_iter().filter(|p| pa.contains(p)).collect();
            if shared.is_empty() {
                continue;
            }
            add(
                b.file,
                b.line,
                "W_GSAP_OVERLAP",
                format!(
                    "{} {} ({}s-{}s) and the {} at line {} ({}s-{}s) both animate {} at the same time; the later one overrides the earlier mid-way",
                    b.method,
                    b.label(),
                    fmt_s(sb),
                    fmt_s(eb),
                    a.method,
                    a.line,
                    fmt_s(sa),
                    fmt_s(ea),
                    shared.join(", ")
                ),
                format!("start it at {}s (when the earlier tween ends), or animate a different property", fmt_s(ea)),
            );
            break;
        }
    }
    if !sc.uses_delay_frame {
        for (name, tl) in &sc.tls {
            if !tl.registered {
                continue;
            }
            let late = sc.tweens.iter().find(|t| &t.tl == name && t.in_async);
            if tl.reg_async || late.is_some() {
                let (f, line) = late.map_or((sc.scripts[tl.file].file, tl.line), |t| (t.file, t.line));
                add(
                    f,
                    line,
                    "W_GSAP_LATE_TIMELINE",
                    format!(
                        "timeline '{name}' is built after an asynchronous step (await, then, a timer); the first frames can be captured before the tweens exist"
                    ),
                    format!(
                        "hold the frame until the build ends: const h = __mosio.delayFrame(\"build\"); ...build {name}...; __mosio.timeline({name}); h.done();"
                    ),
                );
            }
        }
    }
    for t in &sc.tweens {
        for (k, v) in t.from.iter().chain(t.to.iter()) {
            if !is_setting(k) && is_fn(v) {
                add(
                    t.file,
                    t.line,
                    "W_GSAP_FUNCTION_VALUE",
                    format!(
                        "{} on {} sets '{k}' with a function; it runs when the tween first renders and can read layout or state that differs between renders",
                        t.method,
                        t.label()
                    ),
                    format!(
                        "compute the '{k}' values before building the timeline and pass literals (one tween per element, or a stagger)"
                    ),
                );
                break;
            }
        }
    }

    // --- Motion (taste) -----------------------------------------------------------------------------------------
    let mut groups: BTreeMap<(String, i64), Vec<&Tween>> = BTreeMap::new();
    for t in sc.tweens.iter().filter(|t| t.entrance() && !t.stagger) {
        if let Some(st) = t.start {
            groups.entry((t.tl.clone(), (st * fps).round() as i64)).or_default().push(t);
        }
    }
    for ((_, frame), ts) in &groups {
        let n: usize = ts.iter().map(|t| t.count()).sum();
        if n >= 3 {
            let t0 = *frame as f64 / fps;
            let first = ts.iter().min_by_key(|t| t.order).unwrap();
            let times: Vec<String> = (0..n.min(4)).map(|k| fmt_s(t0 + STAGGER_S * k as f64)).collect();
            add(
                first.file,
                first.line,
                "W_MOTION_NO_STAGGER",
                format!("{n} elements start entering at {}s at once, with no stagger", fmt_s(t0)),
                format!(
                    "offset them by {STAGGER_S} s each (60-120 ms): stagger: {STAGGER_S}, or start times {}{}",
                    times.join(", "),
                    if n > 4 { ", ..." } else { "" }
                ),
            );
        }
    }
    for t in &sc.tweens {
        // only arrivals and departures: continuous moves (progress bars, marquees, drifts), fades, spins and
        // progress-like size changes are legitimately linear
        let mp: Vec<&str> = t
            .motion_props()
            .into_iter()
            .filter(|p| !p.starts_with("rotat") && !matches!(*p, "width" | "height" | "scaleX" | "scaleY"))
            .collect();
        if !(t.entrance() || t.exit())
            || t.repeat != 0
            || t.dur <= LINEAR_MIN_S
            || t.drift()
            || mp.is_empty()
            || !t.ease.as_deref().is_some_and(is_linear)
        {
            continue;
        }
        let (role, ease) = if t.exit() { ("an exit", "power2.in") } else { ("an entrance", "power3.out") };
        add(
            t.file,
            t.line,
            "W_MOTION_LINEAR_UI",
            format!(
                "{} on {} moves {} with a linear ease; linear motion on interface elements looks mechanical",
                t.method,
                t.label(),
                mp.join(", ")
            ),
            format!("use ease: \"{ease}\" for {role}"),
        );
    }
    let titles = |t: &Tween| match &t.els {
        Some(e) if !e.is_empty() => e.iter().all(|x| sc.dom.is_title(*x)),
        _ => t.selector.as_deref().is_some_and(|s| {
            let l = s.to_ascii_lowercase();
            l.contains("title") || l.contains("headline") || l == "h1" || l == "h2"
        }),
    };
    for (i, a) in sc.tweens.iter().enumerate() {
        if !a.entrance() || !titles(a) {
            continue;
        }
        let Some(landed) = a.end() else { continue };
        if let Some(b) = sc.tweens[i + 1..].iter().find(|b| {
            b.same_target(a) && b.repeat == 0 && !b.exit() && !b.motion_props().is_empty() && b.start.is_some_and(|s| s >= landed - EPS)
        }) {
            let span = match (b.start, b.end()) {
                (Some(s), Some(e)) => format!(" from {}s to {}s", fmt_s(s), fmt_s(e)),
                _ => String::new(),
            };
            add(
                b.file,
                b.line,
                "W_MOTION_TITLE_DRIFT",
                format!("title {} lands at {}s but keeps moving ({}){span}", a.label(), fmt_s(landed), b.motion_props().join(", ")),
                format!("hold the title still after {}s; give the drift to a background element, or remove this tween", fmt_s(landed)),
            );
        }
    }
    for (i, a) in sc.tweens.iter().enumerate() {
        if !a.entrance() || a.dur <= EPS {
            continue;
        }
        if let Some(b) = sc.tweens[i + 1..].iter().find(|b| b.exit() && b.same_target(a))
            && b.dur > a.dur * EXIT_MAX_RATIO + EPS
        {
            add(
                b.file,
                b.line,
                "W_MOTION_LONG_EXIT",
                format!(
                    "the exit of {} takes {}s against a {}s entrance; exits should take at most {EXIT_MAX_RATIO} x the entrance",
                    b.label(),
                    fmt_s(b.dur),
                    fmt_s(a.dur)
                ),
                format!("use duration: {} (about {EXIT_RATIO} x the entrance)", fmt_s(a.dur * EXIT_RATIO)),
            );
        }
    }
    for t in &sc.tweens {
        if t.repeat != 0 && titles(t) && !t.props().is_empty() {
            add(
                t.file,
                t.line,
                "W_MOTION_LOOP_TITLE",
                format!(
                    "title {} loops ({}, repeat: {}); a floating or pulsing title pulls the eye away from the message",
                    t.label(),
                    t.props().into_iter().collect::<Vec<_>>().join(", "),
                    t.repeat
                ),
                "remove the repeat on the title; loop only ambient elements (backgrounds, particles)".into(),
            );
        }
    }
    for t in sc.tweens.iter().filter(|t| t.entrance()) {
        if let Some(k) =
            ["scale", "scaleX", "scaleY"].iter().find(|k| t.from.get(**k).and_then(|v| num(v)) == Some(0.0) && !grows_from_edge(t, k))
        {
            add(
                t.file,
                t.line,
                "W_MOTION_SCALE_FROM_ZERO",
                format!("{} on {} enters from {k}: 0; growing from nothing reads as a pop, not an arrival", t.method, t.label()),
                format!("start from {k}: 0.85 together with opacity: 0"),
            );
        }
    }
    for t in &sc.tweens {
        let overshoot = t.ease.as_deref().is_some_and(|e| {
            let e = e.to_ascii_lowercase();
            e.contains("back") || e.contains("elastic")
        });
        if overshoot && t.els.as_ref().is_some_and(|e| !e.is_empty() && e.iter().all(|x| sc.dom.is_text(*x))) {
            add(
                t.file,
                t.line,
                "W_MOTION_OVERSHOOT_TEXT",
                format!(
                    "{} on {} uses an overshooting ease ({}); text that bounces past its place is harder to read",
                    t.method,
                    t.label(),
                    t.ease.clone().unwrap_or_default()
                ),
                "use ease: \"power3.out\" for text; keep back/elastic for small non-text marks".into(),
            );
        }
    }
    let ent: Vec<&Tween> = sc.tweens.iter().filter(|t| t.entrance()).collect();
    if ent.len() >= 3 {
        let sig = |t: &Tween| {
            let kv = |o: &Obj| o.iter().filter(|(k, _)| !is_setting(k)).map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(",");
            format!(
                "{}|{}|{}|{}|{}",
                t.method,
                kv(&t.from),
                if t.method == "fromTo" { kv(&t.to) } else { String::new() },
                t.ease.clone().unwrap_or_default(),
                fmt_s(t.dur)
            )
        };
        let s0 = sig(ent[0]);
        if ent.iter().all(|t| sig(t) == s0) {
            let roles: BTreeSet<String> = ent
                .iter()
                .flat_map(|t| match &t.els {
                    Some(e) if !e.is_empty() => e.iter().map(|x| sc.dom.role(*x)).collect::<Vec<_>>(),
                    _ => vec![t.label()],
                })
                .collect();
            if roles.len() >= 3 {
                add(
                    ent[0].file,
                    ent[0].line,
                    "W_MOTION_SAME_MOTION",
                    format!("all {} entrances use the same motion on {} different kinds of element ({})", ent.len(), roles.len(), roles.into_iter().collect::<Vec<_>>().join(", ")),
                    "give each role its own entrance (for example titles rise with y, cards slide with x, images scale in) and keep one ease family".into(),
                );
            }
        }
    }

    out.sort_by(|a, b| (&a.file, a.line, a.code).cmp(&(&b.file, b.line, b.code)));
    out.dedup();
    out
}

/// `W_GSAP_NESTED_SVG`: a transform tween on an `<svg>` inside another `<svg>`. A nested `<svg>` is a viewport, not a
/// group: browsers place its transform about a different origin than the one GSAP computes, so it lands far off
/// (hundreds of px) while nothing errors.
fn nested_svg_transforms(sc: &Scan) -> Vec<Finding> {
    let mut out = Vec::new();
    for t in &sc.tweens {
        let moves: Vec<&str> = t.motion_props().into_iter().filter(|p| !matches!(*p, "left" | "top" | "right" | "bottom")).collect();
        let Some(els) = &t.els else { continue };
        if moves.is_empty() {
            continue;
        }
        let nested = els.iter().any(|&i| {
            sc.dom.els[i].tag == "svg" && {
                let mut cur = sc.dom.els[i].parent;
                let mut hit = false;
                while let Some(p) = cur {
                    if sc.dom.els[p].tag == "svg" {
                        hit = true;
                        break;
                    }
                    cur = sc.dom.els[p].parent;
                }
                hit
            }
        });
        if nested {
            out.push(Finding {
                code: "W_GSAP_NESTED_SVG",
                file: sc.files[t.file].0.clone(),
                line: t.line,
                message: format!("{} on {} moves a <svg> nested in another <svg> ({}); its transform is placed about another origin and lands off", t.method, t.label(), moves.join(", ")),
                fix: "wrap its content in a <g> and animate the <g>, or make it a top-level <svg> inside an HTML element and animate that element".into(),
            });
        }
    }
    out
}

/// A bar or line that grows along one axis from its own edge (`scaleY: 0` with `transformOrigin: "50% 100%"`, a bar
/// rising from the chart's baseline; `scaleX: 0` from `"0% 50%"` or `"left center"`, a progress line) is how a chart
/// draws its value, not an element popping out of nothing: `W_MOTION_SCALE_FROM_ZERO` leaves it alone.
fn grows_from_edge(t: &super::scan::Tween, axis: &str) -> bool {
    let origin = t.from.get("transformOrigin").or_else(|| t.to.get("transformOrigin")).and_then(|v| super::js::string_lit(v));
    let Some(origin) = origin else { return false };
    let words: Vec<&str> = origin.split_whitespace().collect();
    let edge = |w: &str, a: &str, b: &str| w == "0%" || w == "100%" || w == "0" || w == a || w == b;
    match axis {
        // the vertical position is the second word; a lone `top`/`bottom` names it too
        "scaleY" => match words.as_slice() {
            [_, y, ..] => edge(y, "top", "bottom"),
            [one] => matches!(*one, "top" | "bottom"),
            [] => false,
        },
        "scaleX" => words.first().is_some_and(|x| edge(x, "left", "right")),
        _ => false,
    }
}
