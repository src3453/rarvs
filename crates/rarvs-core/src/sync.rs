//! Shared horizontal sync edge detection.

use crate::timing::Standard;

pub fn find_sync_edge(line: &[f32], s: &Standard) -> Option<f32> {
    const R: usize = 4;
    let thr = s.ire.sync / 2.0;
    let mut acc: f32 = line[..2 * R + 1].iter().sum();
    let norm = 1.0 / (2 * R + 1) as f32;
    let mut prev = acc * norm;
    let mut low_run = 0;
    for n in (R + 1)..(s.active_start - 10) {
        acc += line[n + R] - line[n - R - 1];
        let cur = acc * norm;
        if prev < thr {
            low_run += 1;
        } else {
            low_run = 0;
        }
        if low_run >= 16 && prev < thr && cur >= thr {
            let t = (thr - prev) / (cur - prev);
            return Some(n as f32 - 1.0 + t);
        }
        prev = cur;
    }
    None
}

