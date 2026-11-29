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

/// [`eval_uniform`] を同じ出力位置の並びで何度も使うときの、重みを前計算した版。
///
/// 結果は [`eval_uniform`] とビット単位で一致する（同じ重みを同じ順に f64 で足す）。
#[derive(Debug, Clone)]
pub struct UniformResampler {
    n_in: usize,
    /// 出力 j のタップは `taps[span[j].0..span[j].1]`。
    span: Vec<(u32, u32)>,
    /// (入力の添字, 重み)。
    taps: Vec<(u32, f64)>,
    /// 出力ごとの重みの和。
    wsum: Vec<f64>,
}

impl UniformResampler {
    /// 長さ `n_in` の等間隔の標本列（`first` + `period` × k）から、`positions` の各位置を求める補間器。
    pub fn new(n_in: usize, first: f64, period: f64, positions: impl IntoIterator<Item = f64>) -> Self {
        let last = n_in as isize - 1;
        let (mut span, mut taps, mut wsum) = (Vec::new(), Vec::new(), Vec::new());
        for pos in positions {
            let t = (pos - first) / period;
            let k0 = (t - LANCZOS_LOBES).ceil() as isize;
            let k1 = (t + LANCZOS_LOBES).floor() as isize;
            let start = taps.len() as u32;
            let mut ws = 0.0f64;
            for k in k0..=k1 {
                let w = lanczos(t - k as f64);
                taps.push((k.clamp(0, last) as u32, w));
                ws += w;
            }
            span.push((start, taps.len() as u32));
            wsum.push(ws);
        }
        Self { n_in, span, taps, wsum }
    }

    /// 出力の数。
    pub fn len(&self) -> usize {
        self.span.len()
    }

    /// 出力が無い。
    pub fn is_empty(&self) -> bool {
        self.span.is_empty()
    }

    /// 出力 `j` の値。
    #[inline]
    pub fn eval(&self, samples: &[f32], j: usize) -> f32 {
        debug_assert_eq!(samples.len(), self.n_in);
        let (a, b) = self.span[j];
        let mut s = 0.0f64;
        for &(k, w) in &self.taps[a as usize..b as usize] {
            s += w * samples[k as usize] as f64;
        }
        (s / self.wsum[j]) as f32
    }

    /// すべての出力を `out` に書く。
    pub fn apply(&self, samples: &[f32], out: &mut [f32]) {
        for (j, o) in out.iter_mut().enumerate() {
            *o = self.eval(samples, j);
        }
    }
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
    use rayon::prelude::*;
    let kernel = quincunx_kernel();
    // 核の届く範囲（範囲外の点を飛ばす判定が要らない内側の判定用）
    let reach_m = kernel.iter().map(|k| k.0.unsigned_abs()).max().unwrap_or(0);
    let reach_n = kernel.iter().map(|k| k.1.unsigned_abs()).max().unwrap_or(0);
    // 内側用: 行内の相対位置に直した核
    let flat: Vec<(isize, f32)> = kernel.iter().map(|&(m, n, k)| (m * width as isize + n, k)).collect();
    let src = data.to_vec();
    let src = &src[..];
    data.par_chunks_mut(width).enumerate().for_each(|(y, row)| {
        let inner_y = y >= reach_m && y + reach_m < height;
        for (x, out) in row.iter_mut().enumerate() {
            if known(y, x) {
                continue;
            }
            let mut s = 0.0;
            let mut w = 0.0;
            if inner_y && x >= reach_n && x + reach_n < width {
                let c = (y * width + x) as isize;
                for &(off, k) in &flat {
                    s += k * src[(c + off) as usize];
                    w += k;
                }
            } else {
                for &(m, n, k) in &kernel {
                    let yy = y as isize + m;
                    let xx = x as isize + n;
                    if yy < 0 || xx < 0 || yy >= height as isize || xx >= width as isize {
                        continue;
                    }
                    s += k * src[yy as usize * width + xx as usize];
                    w += k;
                }
            }
            *out = if w.abs() > 1e-6 { s / w } else { 0.0 };
        }
    });
}

/// [`fill_quincunx`] の補間核 (行のずれ m, 列のずれ n, 係数)。この順に足す（GPU 版もこの値と順を使う）。
pub fn quincunx_kernel() -> Vec<(isize, isize, f32)> {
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
    kernel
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
    fn resampler_matches_eval_uniform_bitwise() {
        let samples: Vec<f32> = (0..300).map(|k| ((k as f32) * 0.37).sin() + 0.01 * k as f32).collect();
        for (first, period) in [(2.0, 3.0), (0.0, 12.0), (4.0, 4.0)] {
            let pos: Vec<f64> = (0..500).map(|i| -20.0 + i as f64 * 2.0).collect();
            let r = UniformResampler::new(samples.len(), first, period, pos.iter().copied());
            for (j, &p) in pos.iter().enumerate() {
                assert_eq!(r.eval(&samples, j).to_bits(), eval_uniform(&samples, first, period, p).to_bits());
            }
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
