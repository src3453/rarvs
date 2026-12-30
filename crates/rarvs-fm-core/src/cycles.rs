//! 位相を周 (0..1) で数える FM の変調と、解析信号からの弁別。

use rarvs_core::simd::{x8, x8_kernel};

/// 周波数変調した搬送波 sin を作る。`buf` は入ってきたレベルを搬送波で置き換える。
/// `phase` は先頭の位相 [周]、1 サンプルで進む量は `base + per_unit * レベル` [周] (0 以上 1 未満)
pub fn modulate(buf: &mut [f32], phase: f32, base: f32, per_unit: f32) {
    let mut ph = phase;
    for v in buf.iter_mut() {
        let x = *v;
        *v = ph;
        ph += base + per_unit * x;
        ph -= (ph >= 1.0) as u32 as f32;
    }
    for v in buf.iter_mut() {
        *v = sin_cycles(*v);
    }
}

/// 解析信号 (実部 `a`、虚部 `b`。出力より 1 つ長い) から振幅 `env` と、次のサンプルまでに進む位相 `freq` [周] を求める。
pub fn discriminate(a: &[f32], b: &[f32], freq: &mut [f32], env: &mut [f32]) {
    if x8() { discriminate_x8(a, b, freq, env) } else { discriminate_impl(a, b, freq, env) }
}

x8_kernel! {
    fn discriminate_x8(a: &[f32], b: &[f32], freq: &mut [f32], env: &mut [f32]) {
        discriminate_impl(a, b, freq, env)
    }
}

#[inline(always)]
fn discriminate_impl(a: &[f32], b: &[f32], freq: &mut [f32], env: &mut [f32]) {
    let n = freq.len();
    let (a0, a1, b0, b1, env) = (&a[..n], &a[1..n + 1], &b[..n], &b[1..n + 1], &mut env[..n]);
    for m in 0..n {
        let re = a1[m] * a0[m] + b1[m] * b0[m];
        let im = b1[m] * a0[m] - a1[m] * b0[m];
        freq[m] = atan2(im, re) * (1.0 / std::f32::consts::TAU);
        env[m] = (a0[m] * a0[m] + b0[m] * b0[m]).sqrt();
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

    /// 変調した解析信号を弁別すると、進めた位相に戻る
    #[test]
    fn discriminate_recovers_the_frequency() {
        let level: Vec<f32> = (0..200).map(|i| (i as f32 * 0.1).sin()).collect();
        let (mut im, mut re) = (level.clone(), level.clone());
        modulate(&mut im, 0.0, 0.2, 0.05);
        modulate(&mut re, 0.25, 0.2, 0.05);
        let (mut freq, mut env) = (vec![0.0; 199], vec![0.0; 199]);
        discriminate(&re, &im, &mut freq, &mut env);
        for i in 0..199 {
            assert!((freq[i] - (0.2 + 0.05 * level[i])).abs() < 1e-4 && (env[i] - 1.0).abs() < 1e-4, "{i}");
        }
    }
}
