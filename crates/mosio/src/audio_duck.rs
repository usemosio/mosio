//! Ducking: an audio track (a music bed) goes down by `db` while another track (the voice) is sounding.
//!
//! The mix is offline, so the key is known in advance: the reduction starts `attack_ms` before the voice and is at full
//! depth when it starts, and comes back over `release_ms` after it stops. Activity is measured on the key track's own
//! mixed samples in 10 ms blocks (RMS over both channels above `threshold_db` dBFS), and gaps shorter than
//! [`HOLD_MS`] between active blocks are closed, so the bed does not pump between words. Ramps are linear in dB. Every
//! value comes from the samples alone, so the curve (and the mix) is the same on every run.

use crate::audio::RATE;
use crate::project::Duck;

/// Pauses shorter than this inside speech keep the bed down.
pub const HOLD_MS: u64 = 250;
const BLOCK: u64 = RATE as u64 / 100;

/// Linear gain per output sample (`total` samples) for a track ducked under `key` (stereo interleaved).
pub fn gain_curve(key: &[f64], total: u64, d: &Duck) -> Vec<f32> {
    let runs = active_runs(key, total, d.threshold_db);
    let ms = |m: u32| u64::from(m) * RATE as u64 / 1000;
    let (attack, release) = (ms(d.attack_ms), ms(d.release_ms));
    let mut g_db = vec![0f64; total as usize];
    for (s, e) in runs {
        let from = s.saturating_sub(attack);
        for i in from..s {
            let v = d.db * ((i - from + 1) as f64 / (s - from) as f64);
            g_db[i as usize] = g_db[i as usize].min(v);
        }
        for v in &mut g_db[s as usize..e as usize] {
            *v = v.min(d.db);
        }
        let to = (e + release).min(total);
        for i in e..to {
            let v = d.db * (1.0 - (i - e + 1) as f64 / (release + 1) as f64);
            g_db[i as usize] = g_db[i as usize].min(v);
        }
    }
    g_db.into_iter().map(|x| if x == 0.0 { 1.0 } else { crate::audio::db(x) as f32 }).collect()
}

/// Sample ranges `[start, end)` where the key sounds, gaps under [`HOLD_MS`] closed.
fn active_runs(key: &[f64], total: u64, threshold_db: f64) -> Vec<(u64, u64)> {
    let thr = crate::audio::db(threshold_db);
    let hold = HOLD_MS * RATE as u64 / 1000;
    let mut runs: Vec<(u64, u64)> = Vec::new();
    let mut b = 0u64;
    while b < total {
        let e = (b + BLOCK).min(total);
        let (mut sum, mut n) = (0f64, 0u64);
        for i in b..e {
            let k = i as usize * 2;
            if k + 1 < key.len() {
                sum += key[k] * key[k] + key[k + 1] * key[k + 1];
            }
            n += 2;
        }
        if n > 0 && (sum / n as f64).sqrt() > thr {
            match runs.last_mut() {
                Some(r) if b <= r.1 + hold => r.1 = e,
                _ => runs.push((b, e)),
            }
        }
        b = e;
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn duck() -> Duck {
        Duck { under: "vo".into(), db: -12.0, attack_ms: 100, release_ms: 200, threshold_db: -45.0 }
    }

    /// A key that is silent, then speaks from 1.0 s to 2.0 s, with a 0.1 s pause at 1.5 s.
    fn key(total: u64) -> Vec<f64> {
        let mut k = vec![0f64; total as usize * 2];
        let r = RATE as u64;
        for i in (r..r * 2).filter(|i| !(r * 3 / 2..r * 3 / 2 + r / 10).contains(i)) {
            k[i as usize * 2] = 0.3;
            k[i as usize * 2 + 1] = 0.3;
        }
        k
    }

    #[test]
    fn ducks_ahead_of_the_voice_holds_through_pauses_and_releases() {
        let total = RATE as u64 * 3;
        let g = gain_curve(&key(total), total, &duck());
        let r = RATE as usize;
        let full = crate::audio::db(-12.0) as f32;
        assert_eq!(g[r / 2], 1.0, "untouched well before the voice");
        assert!(g[r - r / 20] < 1.0 && g[r - r / 20] > full, "ramping down 50 ms before the voice");
        assert_eq!(g[r], full, "full depth on the first word");
        assert_eq!(g[r * 3 / 2 + r / 20], full, "a 0.1 s pause keeps the bed down");
        assert!(g[r * 2 + r / 10] > full && g[r * 2 + r / 10] < 1.0, "releasing after the voice");
        assert_eq!(g[r * 2 + r / 2], 1.0, "back up after the release");
        // the same input gives the same curve
        assert_eq!(g, gain_curve(&key(total), total, &duck()));
    }

    #[test]
    fn a_silent_key_changes_nothing() {
        let total = RATE as u64;
        assert!(gain_curve(&vec![0.0; total as usize * 2], total, &duck()).iter().all(|&x| x == 1.0));
    }
}
