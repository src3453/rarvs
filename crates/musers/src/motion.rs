//! 動きの扱い（Phase 2）。規格に記述がないため `reference` 実装。
//!
//! BO.786 の役割分担:
//! - エンコーダは **画面全体で 1 つ** の動きベクトル（水平 −8〜+7 クロック @32.4 MHz、垂直 −4〜+3 ライン）と、
//!   動き情報（b16–b18）、検出感度（b14）、2 フレーム検出禁止（b15）を制御信号で送る。
//! - 局所的な動きは送られない。デコーダがフレーム間差分から自分で検出する。
//!
//! 動きベクトルの向き: 前フレームの位置 p の内容が、現フレームでは p + d に見える（右・下が正）。
//! 水平の単位は 32.4 MHz の 1 クロック（97.2 MHz 格子の 3 単位、48.6 MHz 格子の 1.5 列）、
//! 垂直の単位はフレームの 1 ライン（処理格子の 1 行）とした（TODO(spec): 「1 ライン」がフレームかフィールドか）。

use crate::format::level;
use rayon::prelude::*;

/// 水平ベクトルの範囲（4 ビット 2 の補数）。
pub const H_RANGE: std::ops::RangeInclusive<i8> = -8..=7;
/// 垂直ベクトルの範囲（3 ビット 2 の補数）。
pub const V_RANGE: std::ops::RangeInclusive<i8> = -4..=3;

/// 動き情報（b16–b18）。
pub mod info {
    /// 通常。
    pub const NORMAL: u8 = 0;
    /// 完全静止。
    pub const STILL: u8 = 1;
    /// わずかに動き。
    pub const SLIGHT: u8 = 2;
    /// シーンチェンジ。
    pub const SCENE_CHANGE: u8 = 3;
}

/// 全体動きベクトル（水平は 32.4 MHz クロック、垂直はフレームライン）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Vector {
    /// 水平（右が正）。
    pub h: i8,
    /// 垂直（下が正）。
    pub v: i8,
}

/// 処理格子（48.6 MHz 相当）の平面を、行 `y`、列位置 `x`（小数）で線形補間して読む。範囲外は端の値。
fn sample(plane: &[f32], w: usize, h: usize, x: f32, y: isize) -> f32 {
    let y = y.clamp(0, h as isize - 1) as usize;
    let x = x.clamp(0.0, (w - 1) as f32);
    let x0 = x.floor() as usize;
    let x1 = (x0 + 1).min(w - 1);
    let t = x - x0 as f32;
    plane[y * w + x0] * (1.0 - t) + plane[y * w + x1] * t
}

/// 前フレームと現フレームの線形 YM 平面から、全体動きベクトルを探索する（全探索、間引いた点で SAD）。
///
/// どのベクトルもゼロベクトルより 2% 以上良くならなければゼロを返す（雑音で揺れないように）。
pub fn estimate_global_vector(prev: &[f32], cur: &[f32], w: usize, h: usize) -> Vector {
    let margin_x = 24usize;
    let margin_y = 16usize;
    let sad = |d: Vector| -> f32 {
        let dx = 1.5 * d.h as f32;
        let mut s = 0.0;
        for y in (margin_y..h - margin_y).step_by(4) {
            for x in (margin_x..w - margin_x).step_by(3) {
                let p = sample(prev, w, h, x as f32 - dx, y as isize - d.v as isize);
                s += (cur[y * w + x] - p).abs();
            }
        }
        s
    };
    // 候補ごとの SAD は並列に求め、選ぶのは逐次版と同じ順で行う（同点のときの結果を変えない）
    let candidates: Vec<Vector> = V_RANGE.flat_map(|v| H_RANGE.map(move |h| Vector { h, v })).collect();
    let sads: Vec<f32> = candidates.par_iter().map(|&d| sad(d)).collect();
    let zero = sads[candidates.iter().position(|&d| d == Vector::default()).expect("zero vector in range")];
    let mut best = (zero, Vector::default());
    for (&d, &s) in candidates.iter().zip(&sads) {
        if d != Vector::default() && s < best.0 {
            best = (s, d);
        }
    }
    if best.0 < 0.98 * zero { best.1 } else { Vector::default() }
}

/// 前フレームとの差から動き情報（b16–b18）を決める。差は YM の符号値（白 − 黒 = 223）の平均絶対値。
pub fn classify_motion(prev: &[f32], cur: &[f32]) -> u8 {
    let scale = level::YM_WHITE - level::YM_BLACK;
    let mad = prev.iter().zip(cur).map(|(a, b)| (a - b).abs()).sum::<f32>() / cur.len() as f32 * scale;
    if mad < 0.01 {
        info::STILL
    } else if mad < 0.3 {
        info::SLIGHT
    } else if mad > 20.0 {
        info::SCENE_CHANGE
    } else {
        info::NORMAL
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn textured(w: usize, h: usize, shift_x: f32, shift_y: isize) -> Vec<f32> {
        let mut v = vec![0.0; w * h];
        for y in 0..h {
            for x in 0..w {
                let xs = x as f32 - shift_x;
                let ys = (y as isize - shift_y) as f32;
                v[y * w + x] = 0.5 + 0.2 * (xs * 0.11).sin() * (ys * 0.07).cos() + 0.1 * (xs * 0.031 + ys * 0.05).sin();
            }
        }
        v
    }

    #[test]
    fn finds_pan_vector() {
        let (w, h) = (300, 200);
        let prev = textured(w, h, 0.0, 0);
        for (hh, vv) in [(2i8, 0i8), (-4, 2), (6, -3)] {
            let cur = textured(w, h, 1.5 * hh as f32, vv as isize);
            assert_eq!(estimate_global_vector(&prev, &cur, w, h), Vector { h: hh, v: vv });
        }
        assert_eq!(estimate_global_vector(&prev, &prev, w, h), Vector::default());
    }

    #[test]
    fn classifies_still_and_scene_change() {
        let a = vec![0.3f32; 1000];
        let b: Vec<f32> = (0..1000).map(|i| if i % 2 == 0 { 0.0 } else { 1.0 }).collect();
        assert_eq!(classify_motion(&a, &a), info::STILL);
        assert_eq!(classify_motion(&a, &b), info::SCENE_CHANGE);
    }
}
