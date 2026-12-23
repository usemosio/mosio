//! Finishing runs: joining slices into a run entry, edge-only runs and transitions.

use super::*;

pub(crate) fn blend(effect: &str, a: &[u8], b: &[u8], w: u32, k: u32, n: u32) -> Vec<u8> {
    // progress in (0, 1): frame k of n
    let num = (k + 1) as u64;
    let den = (n + 1) as u64;
    match effect {
        "wipe-left" => {
            let edge = (w as u64 * (den - num) / den) as usize; // columns >= edge show b
            let mut o = a.to_vec();
            for (row_o, row_b) in o.chunks_exact_mut(w as usize * 4).zip(b.chunks_exact(w as usize * 4)) {
                row_o[edge * 4..].copy_from_slice(&row_b[edge * 4..]);
            }
            o
        }
        "push-left" => {
            let shift = (w as u64 * num / den) as usize;
            let wu = w as usize;
            let mut o = vec![0u8; a.len()];
            for ((row_o, row_a), row_b) in o.chunks_exact_mut(wu * 4).zip(a.chunks_exact(wu * 4)).zip(b.chunks_exact(wu * 4)) {
                row_o[..(wu - shift) * 4].copy_from_slice(&row_a[shift * 4..]);
                row_o[(wu - shift) * 4..].copy_from_slice(&row_b[..shift * 4]);
            }
            o
        }
        _ => {
            let wt = (num * 256 / den) as u32; // crossfade, integer math = deterministic
            // x * (256 - wt) + y * wt + 128 <= 255 * 256 + 128 < 65536: the sum fits u16, so the loop vectorizes (16 lanes)
            // and, with wrapping ops, carries no overflow checks (the release profile has them on)
            let (wa, wb) = (256 - wt as u16, wt as u16);
            a.iter()
                .zip(b)
                .map(|(&x, &y)| ((u16::from(x).wrapping_mul(wa).wrapping_add(u16::from(y).wrapping_mul(wb)).wrapping_add(128)) >> 8) as u8)
                .collect()
        }
    }
}

/// Join the slices of a scene run into its cache entry: one segment (its pieces joined by stream copy), the frame
/// hashes in order, the edge frames, and the determinism checks. Each slice that started on a replayed page is compared with
/// the same frame rendered sequentially by the previous slice's page; a run without such a boundary gets the classic
/// canary (one body frame again on a fresh page, replayed from frame 0).
pub(super) fn finish_run(
    sh: &Shared,
    seg_idx: usize,
    outs: Vec<SliceOut>,
    pieces: Vec<PieceSlot>,
    b: &Browser,
    local: &mut Profile,
) -> Result<Entry> {
    let seg = &sh.plan.segments[seg_idx];
    let SegKind::Body { scene, start, end } = seg.kind.clone() else { bail!("not a scene run") };
    let ctx = sh.plan.ctxs[scene].clone();
    let (first, last) = sh.plan.roles(seg_idx);
    let slices = run_slices_in(start, end, sh.plan.scene_frames[scene], sh.plan.capture_frames, first, last);
    if sh.canary {
        let t = Instant::now();
        let mut checked = false;
        for k in 1..outs.len() {
            let (Some(fresh), Some(run)) = (&outs[k].replayed_first, &outs[k - 1].next_first) else { continue };
            let f = slices[k].0;
            let rec = crate::canary::compare(
                &sh.policy,
                &crate::canary::At { scene: &ctx.id, frame: f, size: sh.out_size(), dir: &sh.diag_dir },
                run,
                fresh,
                || {
                    let mut p = ScenePage::open(b, &sh.origin, ctx.clone()).ok()?;
                    p.fast_replay();
                    let h = p.frame(f).ok().map(|x| blake3::hash(&x.rgba).to_hex().to_string());
                    p.close();
                    h
                },
            );
            sh.canary_log.lock_or_recover().push(rec?);
            checked = true;
        }
        if !checked && let Some(run) = outs.iter().find_map(|o| o.canary.as_ref()) {
            let f = (start + 10).min(end - 1);
            let mut fresh = ScenePage::open(b, &sh.origin, ctx.clone())?;
            // the frames before the canary frame are replayed without screenshots, as every slice that starts on a
            // fresh page does (the frame itself is a full capture): the check is the one the slices rely on
            fresh.fast_replay();
            let fr = fresh.frame(f);
            fresh.close();
            let fr = fr?;
            let rec = crate::canary::compare(
                &sh.policy,
                &crate::canary::At { scene: &ctx.id, frame: f, size: sh.out_size(), dir: &sh.diag_dir },
                run,
                &fr,
                || {
                    let mut p = ScenePage::open(b, &sh.origin, ctx.clone()).ok()?;
                    p.fast_replay();
                    let h = p.frame(f).ok().map(|x| blake3::hash(&x.rgba).to_hex().to_string());
                    p.close();
                    h
                },
            );
            sh.canary_log.lock_or_recover().push(rec?);
        }
        local.canary_ms += t.elapsed().as_secs_f64() * 1000.0;
    }
    let n = pieces.len();
    let (mut hashes, mut head, mut tail, mut stateful, mut files) = (Vec::new(), Vec::new(), Vec::new(), false, Vec::new());
    for mut o in outs {
        head.append(&mut o.head);
        tail.append(&mut o.tail);
        stateful |= o.stateful;
    }
    for p in &pieces {
        let mut d = match std::mem::replace(&mut *p.lock_or_recover(), Piece::Idle) {
            Piece::Done(d) => d,
            Piece::Open(e) => {
                let d = finish_piece(e, local)?;
                PieceFile { file: d.file, hashes: d.hashes }
            }
            Piece::Idle => bail!("E_INTERNAL: piece without encoder"),
        };
        files.push(d.file);
        hashes.append(&mut d.hashes);
    }
    let out = if n == 1 {
        files.pop().context("E_INTERNAL: run without slices")?
    } else {
        let t = Instant::now();
        let dir = sh.work.join(format!("join-{}", seg.key));
        std::fs::create_dir_all(&dir)?;
        let joined = sh.work.join(format!("{}.{}", seg.key, sh.plan.preset.container()));
        encode::concat_mux(&files, None, &sh.plan.preset, &joined, &dir, &sh.job)?;
        for f in &files {
            let _ = std::fs::remove_file(f);
        }
        let _ = std::fs::remove_dir_all(&dir);
        local.slice_join_ms += t.elapsed().as_secs_f64() * 1000.0;
        joined
    };
    let t = Instant::now();
    let blob = sh.cache.put_file(&out)?;
    let _ = std::fs::remove_file(&out);
    let e = Entry { schema: KEY_SCHEMA.into(), blob, frames: hashes, stateful, inputs: seg.inputs.clone(), head, tail };
    sh.cache.put(&seg.key, &e)?;
    drop_pieces(sh.cache, seg, n);
    local.cache_store_ms += t.elapsed().as_secs_f64() * 1000.0;
    Ok(e)
}

/// A part's halo: the neighbouring scene's head and tail frames that a transition of this part blends, without its
/// body. Nothing is cached under the scene run's key (the entry has no encoded body), so a later full run is unaffected.
pub(super) fn render_edge_run(sh: &Shared, seg_idx: usize, b: &Browser, local: &mut Profile) -> Result<Entry> {
    let seg = &sh.plan.segments[seg_idx];
    let SegKind::Body { scene, start, end } = seg.kind.clone() else { bail!("not a scene run") };
    let ctx = sh.plan.ctxs[scene].clone();
    let total = sh.plan.scene_frames[scene];
    let (mut head, mut tail) = (Vec::new(), Vec::new());
    let mut page = ScenePage::open(b, &sh.origin, ctx)?;
    let r = (|| -> Result<()> {
        let (first, last) = sh.plan.roles(seg_idx);
        let head_r = if first { 0..start } else { 0..0 };
        let tail_r = if last { end..total } else { 0..0 };
        for f in head_r.chain(tail_r) {
            sh.job.check("frame")?;
            let fr = page.frame(f)?;
            let t = Instant::now();
            let d = sh.cache.put_bytes(&fr.png)?;
            local.cache_store_ms += t.elapsed().as_secs_f64() * 1000.0;
            if f < start { head.push(d) } else { tail.push(d) }
        }
        Ok(())
    })();
    local.stages.add(&page.times);
    let stateful = !page.why.is_empty();
    page.close();
    r?;
    Ok(Entry { schema: KEY_SCHEMA.into(), blob: String::new(), frames: Vec::new(), stateful, inputs: seg.inputs.clone(), head, tail })
}

pub(super) fn edge_frames(sh: &Shared, digests: &[String], what: &str) -> Result<Vec<Vec<u8>>> {
    digests
        .iter()
        .map(|d| {
            let p = sh.cache.verified_blob(d).ok_or_else(|| anyhow!("E_CACHE: {what} edge frame {d} missing or corrupt"))?;
            Ok(crate::render::decode_image(&std::fs::read(p)?)?.0)
        })
        .collect()
}

/// Phase 2 unit: blend the stored tail of scene a with the stored head of scene b.
pub(super) fn render_transition(sh: &Shared, seg_idx: usize, runs: &HashMap<usize, Entry>, local: &mut Profile) -> Result<Entry> {
    let seg = &sh.plan.segments[seg_idx];
    let SegKind::Transition { a, b, effect, frames, .. } = seg.kind.clone() else { bail!("not a transition") };
    let run = |idx: usize| -> Result<Entry> {
        match runs.get(&idx) {
            Some(e) => Ok(e.clone()),
            None => sh
                .cache
                .get(&sh.plan.segments[idx].key)
                .map(|x| x.0)
                .ok_or_else(|| anyhow!("E_CACHE: scene run {} unavailable", sh.plan.segments[idx].id)),
        }
    };
    let (ra, rb) = (run(sh.plan.last_body(a))?, run(sh.plan.first_body(b))?);
    if ra.tail.len() != frames as usize || rb.head.len() != frames as usize {
        bail!("E_CACHE: edge frames do not match transition length for {}", seg.id);
    }
    let (fa, fb) = (edge_frames(sh, &ra.tail, "tail")?, edge_frames(sh, &rb.head, "head")?);
    let tmp = sh.work.join(format!("{}.{}", seg.key, sh.plan.preset.container()));
    let (w, hgt) = sh.out_size();
    let mut enc = SegmentEncoder::start(&tmp, w, hgt, sh.fps, &sh.plan.preset, sh.job.clone())?;
    let mut hashes = Vec::new();
    for k in 0..frames {
        sh.job.check("transition")?;
        let t = Instant::now();
        let o = blend(&effect, &fa[k as usize], &fb[k as usize], w, k, frames);
        local.transition_blend_ms += t.elapsed().as_secs_f64() * 1000.0;
        hashes.push(blake3::hash(&o).to_hex().to_string());
        let t = Instant::now();
        enc.write(&o)?;
        local.encode_write_ms += t.elapsed().as_secs_f64() * 1000.0;
        sh.tick(seg_idx, 1, false);
    }
    let t = Instant::now();
    let out = enc.finish()?;
    local.encode_finish_ms += t.elapsed().as_secs_f64() * 1000.0;
    let blob = sh.cache.put_file(&out)?;
    let _ = std::fs::remove_file(&out);
    let e =
        Entry { schema: KEY_SCHEMA.into(), blob, frames: hashes, stateful: false, inputs: seg.inputs.clone(), head: vec![], tail: vec![] };
    sh.cache.put(&seg.key, &e)?;
    Ok(e)
}
