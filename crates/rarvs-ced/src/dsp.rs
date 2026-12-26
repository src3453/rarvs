//! FIR の設計と、まとめて計算する畳み込み・三角関数。

use rarvs_core::simd::{x8, x8_kernel};
use std::f64::consts::TAU;

fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..30 {
        term *= (x / (2.0 * k as f64)).powi(2);
        sum += term;
    }
    sum
}

/// 周波数 [Hz] の関数 `h` (位相 0) を持つ FIR を周波数サンプリングで作る。
/// 返すのは (実部, 虚部)。虚部は正の周波数だけを残す解析信号フィルタのもの。
/// 並びは [`convolve`] に渡す順 (時間の早いサンプルから)。
pub fn design(half: usize, fs: f64, beta: f64, h: impl Fn(f64) -> f64) -> (Vec<f32>, Vec<f32>) {
    let n = 2 * half + 1;
    let grid = 8 * n;
    let gains: Vec<f64> = (0..grid).map(|i| h((i as f64 + 0.5) / grid as f64 * fs * 0.5)).collect();
    (0..n)
        .map(|k| {
            let t = half as f64 - k as f64;
            let w = bessel_i0(beta * (1.0 - (t / (half as f64 + 1.0)).powi(2)).sqrt()) / bessel_i0(beta);
            let (mut re, mut im) = (0.0, 0.0);
            for (i, g) in gains.iter().enumerate() {
                let (s, c) = (TAU * (i as f64 + 0.5) / (2 * grid) as f64 * t).sin_cos();
                re += g * c;
                im += g * s;
            }
            ((w * re / grid as f64) as f32, (w * im / grid as f64) as f32)
        })
        .unzip()
}

/// `f0` で 1、`f1` で 0 になる余弦の肩。
pub fn shoulder(f: f64, f0: f64, f1: f64) -> f64 {
    let t = ((f - f0) / (f1 - f0)).clamp(0.0, 1.0);
    0.5 + 0.5 * (std::f64::consts::PI * t).cos()
}

/// `out[i] = Σ taps[k]·src[at + i + k - half]`。範囲外は 0。
pub fn convolve(src: &[f32], at: usize, taps: &[f32], out: &mut [f32]) {
    if x8() { convolve_x8(src, at, taps, out) } else { convolve_impl(src, at, taps, out) }
}

x8_kernel! {
    fn convolve_x8(src: &[f32], at: usize, taps: &[f32], out: &mut [f32]) {
        convolve_impl(src, at, taps, out)
    }
}

#[inline(always)]
fn convolve_impl(src: &[f32], at: usize, taps: &[f32], out: &mut [f32]) {
    out.fill(0.0);
    let half = taps.len() / 2;
    let len = out.len();
    let mut k = 0;
    // 4 タップずつまとめて足す (全部が範囲内のとき)
    while k + 4 <= taps.len() && at + k >= half && at + k + 3 - half + len <= src.len() {
        let s = &src[at + k - half..at + k - half + len + 3];
        let (s0, s1, s2, s3) = (&s[..len], &s[1..len + 1], &s[2..len + 2], &s[3..len + 3]);
        let t = [taps[k], taps[k + 1], taps[k + 2], taps[k + 3]];
        for i in 0..len {
            out[i] += t[0] * s0[i] + t[1] * s1[i] + t[2] * s2[i] + t[3] * s3[i];
        }
        k += 4;
    }
    for (k, t) in taps.iter().enumerate().skip(k) {
        let first = at as isize + k as isize - half as isize;
        let a = (-first).clamp(0, len as isize) as usize;
        let b = (src.len() as isize - first).clamp(a as isize, len as isize) as usize;
        if a < b {
            let s = &src[(first + a as isize) as usize..(first + b as isize) as usize];
            for (o, x) in out[a..b].iter_mut().zip(s) {
                *o += t * x;
            }
        }
    }
}

/// `sin(2π x)` (0 <= x < 1)。誤差は 1e-6 程度。
#[inline(always)]
pub fn sin_cycles(x: f32) -> f32 {
    let y = if x >= 0.5 { x - 1.0 } else { x };
    let a = y.abs();
    let b = if a > 0.25 { 0.5 - a } else { a };
    let t = b * std::f32::consts::TAU;
    let t2 = t * t;
    let s = t * (1.0 + t2 * (-1.0 / 6.0 + t2 * (1.0 / 120.0 + t2 * (-1.0 / 5040.0 + t2 * (1.0 / 362_880.0)))));
    if y < 0.0 { -s } else { s }
}

/// `atan2(y, x)`。誤差は 2e-4 rad 以下。
#[inline(always)]
pub fn atan2(y: f32, x: f32) -> f32 {
    use std::f32::consts::{FRAC_PI_2, PI};
    let (ax, ay) = (x.abs(), y.abs());
    let (hi, lo) = if ax > ay { (ax, ay) } else { (ay, ax) };
    let a = lo / (hi + 1e-30);
    let s = a * a;
    let r = a
        * (0.999_977_26
            + s * (-0.332_623_47 + s * (0.193_543_46 + s * (-0.116_432_87 + s * (0.052_653_32 - s * 0.011_912_12)))));
    let r = if ay > ax { FRAC_PI_2 - r } else { r };
    let r = if x < 0.0 { PI - r } else { r };
    if y < 0.0 { -r } else { r }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_functions_match_std() {
        for i in 0..1000 {
            let x = i as f32 / 1000.0;
            let a = x * std::f32::consts::TAU;
            assert!((sin_cycles(x) - a.sin()).abs() < 5e-6, "{x}");
            let d = atan2(a.sin(), a.cos()) - a.sin().atan2(a.cos());
            assert!(d.abs() < 2.5e-4 || (d.abs() - std::f32::consts::TAU).abs() < 2.5e-4, "{x} {d}");
        }
    }

    #[test]
    fn convolution_handles_every_edge() {
        let src: Vec<f32> = (0..40).map(|i| (i * i % 17) as f32).collect();
        let taps: Vec<f32> = (0..11).map(|i| i as f32 - 3.0).collect();
        for (at, len) in [(0, 40), (3, 10), (20, 20), (30, 5)] {
            let mut out = vec![0.0; len];
            convolve(&src, at, &taps, &mut out);
            for (i, o) in out.iter().enumerate() {
                let want: f32 = (0..11)
                    .filter_map(|k| src.get((at + i + k).checked_sub(5)?).map(|x| taps[k] * x))
                    .sum();
                assert!((o - want).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn analytic_filter_keeps_only_positive_frequencies() {
        let fs = 100.0;
        let (re, im) = design(31, fs, 6.0, |f| shoulder(f, 30.0, 40.0) * (1.0 - shoulder(f, 5.0, 12.0)));
        let src: Vec<f32> = (0..200).map(|n| (TAU * 20.0 * n as f64 / fs).cos() as f32).collect();
        let (mut a, mut b) = (vec![0.0; 100], vec![0.0; 100]);
        convolve(&src, 50, &re, &mut a);
        convolve(&src, 50, &im, &mut b);
        for (i, (a, b)) in a.iter().zip(&b).enumerate() {
            let (s, c) = (TAU * 20.0 * (50 + i) as f64 / fs).sin_cos();
            assert!((*a as f64 - c).abs() < 0.01 && (*b as f64 - s).abs() < 0.01, "{a} {b} {c} {s}");
        }
    }
}
