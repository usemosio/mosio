use super::*;

// ---- time -----------------------------------------------------------------------------------------------------

/// `YYYY-MM-DDTHH:MM:SSZ` of a Unix time.
pub fn iso(unix: u64) -> String {
    let (days, rem) = ((unix / 86_400) as i64, unix % 86_400);
    // civil-from-days (H. Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

pub(super) fn now() -> String {
    iso(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0))
}

/// Seconds to a frame of the project: `floor(s * num / den + 1/2)` (PROJECT-FORMAT, Time).
pub fn seconds_to_frame(s: f64, fps: crate::project::Fps) -> Result<u64> {
    ensure!((0.0..=1.0e9).contains(&s), "E_NOTE_TIME: a time must be a finite number of seconds >= 0");
    // exact on the decimal the caller typed (0.58 s at 25 fps is 14.5 frames, which rounds up); a float product alone
    // lands on 14.499999... for some of these. A value with more digits than a Rational takes falls back to the float.
    if let Ok(r) = crate::media::Rational::parse(&s.to_string()) {
        let f = r.mul(crate::media::Rational::new(i128::from(fps.num), i128::from(fps.den.max(1)))).round();
        if let Ok(f) = u64::try_from(f) {
            return Ok(f);
        }
    }
    Ok((s * fps.num as f64 / fps.den.max(1) as f64 + 0.5).floor() as u64)
}

pub fn frame_to_seconds(frame: u64, fps: crate::project::Fps) -> f64 {
    ((frame as f64 * fps.den.max(1) as f64 / fps.num.max(1) as f64) * 1.0e6).round() / 1.0e6
}

/// First frame of each scene on the project timeline (a transition overlaps the end of `from` and the start of `to`).
pub fn scene_starts(p: &Project) -> Vec<u64> {
    let mut starts = Vec::with_capacity(p.scenes.len());
    let mut at = 0u64;
    for (i, s) in p.scenes.iter().enumerate() {
        if i > 0 {
            let prev = &p.scenes[i - 1];
            let overlap = p.transitions.iter().find(|t| t.from == prev.id && t.to == s.id).map_or(0, |t| u64::from(t.frames));
            at = at.saturating_sub(overlap);
        }
        starts.push(at);
        at += u64::from(s.frames);
    }
    starts
}

/// Recompute the global time of every note that is anchored to a scene from the scene's current start and the note's
/// scene-local frame, so a note follows its scene after a reorder or a retime. The length of a range is kept. With
/// `clamp` (a scene edit), a note frame past the end of a shortened scene is pulled back inside it and the range is cut
/// at the scene's end; a read keeps the range as stored. Returns `(moved, orphaned)`: `moved` is `{id, scene, from, to}`
/// for each note whose start frame changed, `orphaned` is `{id, scene}` for notes whose scene no longer exists (their
/// absolute time is left as it is).
pub fn reanchor(doc: &mut Doc, p: &Project, clamp: bool) -> (Vec<Value>, Vec<Value>) {
    let starts = scene_starts(p);
    let (mut moved, mut orphaned) = (Vec::new(), Vec::new());
    for n in &mut doc.notes {
        let Some(sr) = n.scene.as_mut() else { continue };
        let Some(i) = p.scenes.iter().position(|s| s.id == sr.id) else {
            orphaned.push(json!({ "id": n.id, "scene": sr.id }));
            continue;
        };
        let (start, frames) = (starts[i], u64::from(p.scenes[i].frames));
        if clamp && frames > 0 {
            sr.frame = sr.frame.min((frames - 1) as u32);
        }
        let frame = start + u64::from(sr.frame);
        let from = n.time.frame;
        if let Some(e) = n.time.end_frame {
            let len = e.saturating_sub(from).max(1);
            let mut end = frame + len;
            if clamp {
                end = end.min(start + frames).max(frame + 1);
            }
            n.time.end_frame = Some(end);
            n.time.end_time_s = Some(frame_to_seconds(end, p.fps));
        }
        n.time.frame = frame;
        n.time.time_s = frame_to_seconds(frame, p.fps);
        if frame != from {
            moved.push(json!({ "id": n.id, "scene": sr.id, "from": from, "to": frame }));
        }
    }
    (moved, orphaned)
}

/// The scene (index) and scene-local frame a global frame falls in; the incoming scene inside a transition overlap.
pub fn locate(p: &Project, frame: u64) -> Option<(usize, u32)> {
    let starts = scene_starts(p);
    let mut hit = None;
    for (i, s) in p.scenes.iter().enumerate() {
        if frame >= starts[i] && frame < starts[i] + u64::from(s.frames) {
            hit = Some((i, (frame - starts[i]) as u32));
        }
    }
    hit
}

/// Which element a region is about. A box prefers the element it overlaps most (IoU >= 0.25); anything else, and a box
/// without such an overlap, takes the smallest visible element that contains the anchor point.
pub fn resolve_element<'a>(boxes: &'a [ElementBox], shape: &Shape) -> Option<&'a ElementBox> {
    let area = |r: &Rect| r.width.max(0.0) * r.height.max(0.0);
    if let Shape::Box { rect } = shape
        && area(rect) > 0.0
    {
        let best = boxes
            .iter()
            .filter(|e| e.visible && area(&e.rect) > 0.0)
            .map(|e| {
                let w = (rect.x + rect.width).min(e.rect.x + e.rect.width) - rect.x.max(e.rect.x);
                let h = (rect.y + rect.height).min(e.rect.y + e.rect.height) - rect.y.max(e.rect.y);
                let inter = if w > 0.0 && h > 0.0 { w * h } else { 0.0 };
                (e, inter / (area(rect) + area(&e.rect) - inter))
            })
            .filter(|(_, iou)| *iou >= 0.25)
            .max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((e, _)) = best {
            return Some(e);
        }
    }
    let a = shape.anchor();
    boxes
        .iter()
        .filter(|e| {
            e.visible
                && area(&e.rect) > 0.0
                && a.x >= e.rect.x
                && a.x <= e.rect.x + e.rect.width
                && a.y >= e.rect.y
                && a.y <= e.rect.y + e.rect.height
        })
        .min_by(|a, b| area(&a.rect).total_cmp(&area(&b.rect)))
}
