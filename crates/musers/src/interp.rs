//! 補間・標本化周波数変換の部品（規格に記述なし。`reference` 実装）。
//!
//! 位置はすべて 97.2 MHz 格子の単位で扱う。

use std::f64::consts::PI;

/// Lanczos 窓の半幅（零交差の数）。
pub const LANCZOS_LOBES: f64 = 8.0;

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-9 { 1.0 } else { (PI * x).sin() / (PI * x) }
}

/// Lanczos 窓付き sinc。
pub fn lanczos(x: f64) -> f64 {
    if x.abs() >= LANCZOS_LOBES { 0.0 } else { sinc(x) * sinc(x / LANCZOS_LOBES) }
}

/// 等間隔の標本列（`first` + `period` × k の位置）を、帯域制限補間で任意位置 `pos` の値にする。
/// 範囲外は端の値を延長する。
pub fn eval_uniform(samples: &[f32], first: f64, period: f64, pos: f64) -> f32 {
    let t = (pos - first) / period;
    let k0 = (t - LANCZOS_LOBES).ceil() as isize;
    let k1 = (t + LANCZOS_LOBES).floor() as isize;
    let last = samples.len() as isize - 1;
    let mut s = 0.0f64;
    let mut wsum = 0.0f64;
    for k in k0..=k1 {
        let w = lanczos(t - k as f64);
        s += w * samples[k.clamp(0, last) as usize] as f64;
        wsum += w;
    }
    (s / wsum) as f32
}

/// 正規化遮断周波数 `cutoff`（標本化周波数に対する比、0〜0.5）の窓付き sinc 低域フィルタのタップ（奇数長、DC 利得 1）。
pub fn lowpass_taps(cutoff: f64, half: usize) -> Vec<f32> {
    let mut taps: Vec<f64> = (-(half as isize)..=half as isize)
        .map(|n| {
            let n = n as f64;
            2.0 * cutoff * sinc(2.0 * cutoff * n) * sinc(n / (half as f64 + 1.0))
        })
        .collect();
    let s: f64 = taps.iter().sum();
    taps.iter_mut().for_each(|t| *t /= s);
    taps.into_iter().map(|t| t as f32).collect()
}

/// 1 次元の FIR（端は値を延長）。
pub fn filter_1d(input: &[f32], taps: &[f32], out: &mut [f32]) {
    let half = (taps.len() / 2) as isize;
    let last = input.len() as isize - 1;
    for (i, o) in out.iter_mut().enumerate() {
        let mut s = 0.0;
        for (k, &t) in taps.iter().enumerate() {
            let j = (i as isize + k as isize - half).clamp(0, last);
            s += t * input[j as usize];
        }
        *o = s;
    }
}

/// 五の目（quincunx）格子の欠けた点を埋める。
///
/// `known(row, col)` が真の点は値をそのまま使い、偽の点を、ダイヤモンド形通過域
/// |ω_x| + |ω_y| ≤ π の補間核 h(m, n) = sinc((m+n)/2)·sinc((m−n)/2)（窓付き）で求める。
/// この核は既知の点の上で 0 になるので、既知の値は変わらない。
pub fn fill_quincunx(data: &mut [f32], width: usize, height: usize, known: impl Fn(usize, usize) -> bool + Sync) {
    const R: isize = 12;
    let mut kernel = Vec::new();
    for m in -R..=R {
        for n in -R..=R {
            if (m + n).rem_euclid(2) == 1 {
                let u = (m + n) as f64 / 2.0;
                let v = (m - n) as f64 / 2.0;
                // 回転座標で |u|, |v| < L の範囲に窓をかける
                let l = R as f64 / 2.0 + 0.5;
                if u.abs() >= l || v.abs() >= l {
                    continue;
                }
                let win = sinc(u / l) * sinc(v / l);
                kernel.push((m, n, (sinc(u) * sinc(v) * win) as f32));
            }
        }
    }
    let src = data.to_vec();
    for y in 0..height {
        for x in 0..width {
            if known(y, x) {
                continue;
            }
            let mut s = 0.0;
            let mut w = 0.0;
            for &(m, n, k) in &kernel {
                let yy = y as isize + m;
                let xx = x as isize + n;
                if yy < 0 || xx < 0 || yy >= height as isize || xx >= width as isize {
                    continue;
                }
                s += k * src[yy as usize * width + xx as usize];
                w += k;
            }
            data[y * width + x] = if w.abs() > 1e-6 { s / w } else { 0.0 };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eval_uniform_reproduces_samples_and_bandlimited_sine() {
        let period = 4.0;
        let f = 0.08; // 周期あたり 0.32 サイクル（< 0.5）
        let samples: Vec<f32> = (0..200).map(|k| (2.0 * PI * f * k as f64).sin() as f32).collect();
        assert!((eval_uniform(&samples, 2.0, period, 2.0 + 4.0 * 50.0) - samples[50]).abs() < 1e-6);
        for q in 300..500 {
            let pos = 2.0 + q as f64 * 1.37;
            let exact = (2.0 * PI * f * (pos - 2.0) / period).sin() as f32;
            assert!((eval_uniform(&samples, 2.0, period, pos) - exact).abs() < 2e-3, "pos {pos}");
        }
    }

    #[test]
    fn quincunx_fill_keeps_known_and_restores_smooth() {
        let (w, h) = (40, 30);
        let truth = |y: usize, x: usize| ((x as f32) * 0.3).sin() + ((y as f32) * 0.2).cos();
        let known = |y: usize, x: usize| (x + y).is_multiple_of(2);
        let mut d: Vec<f32> = (0..h).flat_map(|y| (0..w).map(move |x| if known(y, x) { truth(y, x) } else { 0.0 })).collect();
        fill_quincunx(&mut d, w, h, known);
        for y in 8..h - 8 {
            for x in 8..w - 8 {
                assert!((d[y * w + x] - truth(y, x)).abs() < 0.02, "({x},{y}) {} vs {}", d[y * w + x], truth(y, x));
            }
        }
    }
}
