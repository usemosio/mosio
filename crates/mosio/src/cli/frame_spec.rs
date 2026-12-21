//! `--frames` specs: `all`, `12`, `0,5,9` or `3..10` (the end is exclusive).

use super::*;

pub(crate) fn frame_number(s: &str) -> Result<u32> {
    s.trim().parse().map_err(|_| {
        anyhow::anyhow!("E_FRAME_RANGE: {:?} is not a frame number (use all, 12, 0,5,9 or 3..10; the end is exclusive)", s.trim())
    })
}

pub(crate) fn parse_frames(spec: &str, n: u32) -> Result<Vec<u32>> {
    if spec == "all" {
        return Ok((0..n).collect());
    }
    let mut v = Vec::new();
    for part in spec.split(',') {
        if let Some((a, b)) = part.split_once("..") {
            let (a, b) = (frame_number(a)?, frame_number(b)?);
            if a >= b {
                bail!("E_FRAME_RANGE: empty range {a}..{b} (the end is exclusive)");
            }
            v.extend(a..b);
        } else {
            v.push(frame_number(part)?);
        }
    }
    if let Some(bad) = v.iter().find(|&&f| f >= n) {
        bail!("E_FRAME_RANGE: frame {bad} outside 0..{n}");
    }
    Ok(v)
}
