//! 線形・非線形エンファシス（§5.7, Fig.14）。
//!
//! 受信側の処理順は「非線形ディエンファシス → 線形ディエンファシス」なので、送信側はその逆順
//! （線形エンファシス → 非線形エンファシス）で作る。
//!
//! 線形ディエンファシスは 16.2 MHz の 7 タップ対称 FIR
//! D(f) = 1/2 + (5/16)cos ωT + (1/8)cos 2ωT + (1/16)cos 3ωT で、C 区間と YM 区間に別々にかける
//! （区間の外は 128 として読む。実信号で確かめられた扱い）。エンファシス E = 1/D は無限長になるので、
//! 送信側では区間ごとに **D を掛けると目標値に戻る列を連立方程式で解く**。こうすると受信側の FIR と厳密に逆になる。

use crate::format::level;

/// 線形ディエンファシス FIR のタップ（中心、±1、±2、±3）。
pub const DEEMPHASIS_TAPS: [f32; 4] = [0.5, 5.0 / 32.0, 1.0 / 16.0, 1.0 / 32.0];

/// 区間に線形ディエンファシスをかける。`left`・`right` は区間外の値（近い順に 3 つ）。
pub fn deemphasize_section(section: &[f32], left: [f32; 3], right: [f32; 3], out: &mut [f32]) {
    let n = section.len();
    debug_assert_eq!(out.len(), n);
    let at = |i: isize| -> f32 {
        if i < 0 {
            left[(-i - 1) as usize]
        } else if i as usize >= n {
            right[i as usize - n]
        } else {
            section[i as usize]
        }
    };
    for (i, o) in out.iter_mut().enumerate() {
        let i = i as isize;
        *o = DEEMPHASIS_TAPS[0] * at(i)
            + (1..4).map(|k| DEEMPHASIS_TAPS[k] * (at(i - k as isize) + at(i + k as isize))).sum::<f32>();
    }
}

/// 線形エンファシス: [`deemphasize_section`] をかけると `target` に戻る列を求める。
///
/// 係数行列は対称な帯行列（半帯幅 3）で、記号 D(f) が常に 1/4 以上なので正定値。ピボットなしの
/// 帯ガウス消去で解ける。
pub fn emphasize_section(target: &[f32], left: [f32; 3], right: [f32; 3], out: &mut [f32]) {
    let n = target.len();
    debug_assert_eq!(out.len(), n);
    const W: usize = 3;
    // band[i][W + d] = A[i][i + d]（d = −3..=3）
    let mut band = vec![[0.0f64; 2 * W + 1]; n];
    let mut rhs: Vec<f64> = target.iter().map(|&v| v as f64).collect();
    for i in 0..n {
        for d in -(W as isize)..=(W as isize) {
            let c = DEEMPHASIS_TAPS[d.unsigned_abs()] as f64;
            let j = i as isize + d;
            if j < 0 {
                rhs[i] -= c * left[(-j - 1) as usize] as f64;
            } else if j as usize >= n {
                rhs[i] -= c * right[j as usize - n] as f64;
            } else {
                band[i][(d + W as isize) as usize] = c;
            }
        }
    }
    // 前進消去
    for k in 0..n {
        let pivot = band[k][W];
        for i in k + 1..(k + W + 1).min(n) {
            let f = band[i][W + k - i] / pivot;
            if f == 0.0 {
                continue;
            }
            for j in k..(k + W + 1).min(n) {
                band[i][W + j - i] -= f * band[k][W + j - k];
            }
            rhs[i] -= f * rhs[k];
        }
    }
    // 後退代入
    for i in (0..n).rev() {
        let mut s = rhs[i];
        for j in i + 1..(i + W + 1).min(n) {
            s -= band[i][W + j - i] * out[j] as f64;
        }
        out[i] = (s / band[i][W]) as f32;
    }
}

/// 非線形特性の点 A の入力（グレー 0、白クリップ 224 の尺度 = 符号値の偏差 × 2）。
pub const NL_A: f32 = 224.0;
/// 点 B の入力。
pub const NL_B_IN: f32 = 1024.0;
/// 点 B の出力。
pub const NL_B_OUT: f32 = 512.0;

/// 非線形エンファシス（Fig.14）。`x` はエンファシス前の偏差（Fig.14 の尺度）、戻り値は伝送側。
///
/// 0〜A は傾き 1、A〜B は B で傾き 1/5 になる楕円
/// y = 128 + √(393216 − (3/125)(x − 4224)²)（規格に式がないため、4 条件から解いた仮定。TODO(spec)）、
/// B より先は傾き 1/5 の直線。原点対称。
pub fn nonlinear_emphasis(x: f32) -> f32 {
    let a = x.abs() as f64;
    let y = if a <= NL_A as f64 {
        a
    } else if a <= NL_B_IN as f64 {
        let d = a - 4224.0;
        128.0 + (393216.0 - 3.0 / 125.0 * d * d).max(0.0).sqrt()
    } else {
        NL_B_OUT as f64 + (a - NL_B_IN as f64) / 5.0
    };
    (y as f32).copysign(x)
}

/// [`nonlinear_emphasis`] の逆（受信側の非線形ディエンファシス）。
pub fn nonlinear_deemphasis(y: f32) -> f32 {
    let a = y.abs() as f64;
    let x = if a <= NL_A as f64 {
        a
    } else if a <= NL_B_OUT as f64 {
        let d = a - 128.0;
        4224.0 - ((393216.0 - d * d) * 125.0 / 3.0).max(0.0).sqrt()
    } else {
        NL_B_IN as f64 + (a - NL_B_OUT as f64) * 5.0
    };
    (x as f32).copysign(y)
}

/// 符号値に非線形エンファシスをかける（偏差 × 2 の尺度に直して適用）。
pub fn nonlinear_emphasis_code(code: f32) -> f32 {
    level::GRAY + nonlinear_emphasis((code - level::GRAY) * 2.0) / 2.0
}

/// 符号値に非線形ディエンファシスをかける。
pub fn nonlinear_deemphasis_code(code: f32) -> f32 {
    level::GRAY + nonlinear_deemphasis((code - level::GRAY) * 2.0) / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deemphasis_has_unit_dc_gain_and_quarter_at_nyquist() {
        let dc: f32 = DEEMPHASIS_TAPS[0] + 2.0 * DEEMPHASIS_TAPS[1..].iter().sum::<f32>();
        assert!((dc - 1.0).abs() < 1e-6);
        let ny = DEEMPHASIS_TAPS[0] - 2.0 * DEEMPHASIS_TAPS[1] + 2.0 * DEEMPHASIS_TAPS[2] - 2.0 * DEEMPHASIS_TAPS[3];
        assert!((ny - 0.25).abs() < 1e-6);
    }

    #[test]
    fn emphasis_inverts_deemphasis_exactly() {
        let target: Vec<f32> = (0..374).map(|i| 128.0 + 80.0 * ((i as f32) * 0.9).sin() + if i % 37 < 5 { 60.0 } else { 0.0 }).collect();
        let left = [192.0, 192.0, 160.0];
        let right = [128.0; 3];
        let mut emph = vec![0.0; target.len()];
        emphasize_section(&target, left, right, &mut emph);
        let mut back = vec![0.0; target.len()];
        deemphasize_section(&emph, left, right, &mut back);
        for (a, b) in target.iter().zip(&back) {
            assert!((a - b).abs() < 1e-3, "{a} {b}");
        }
    }

    #[test]
    fn nonlinear_curve_passes_a_and_b() {
        assert!((nonlinear_emphasis(224.0) - 224.0).abs() < 1e-3);
        assert!((nonlinear_emphasis(1024.0) - 512.0).abs() < 1e-3);
        assert!((nonlinear_emphasis(-1024.0) + 512.0).abs() < 1e-3);
        // A で傾き 1、B で傾き 1/5
        let s = |x: f32| (nonlinear_emphasis(x + 0.01) - nonlinear_emphasis(x - 0.01)) / 0.02;
        assert!((s(224.5) - 1.0).abs() < 0.01);
        assert!((s(1023.5) - 0.2).abs() < 0.01);
        for i in -3000..=3000 {
            let x = i as f32 * 0.5;
            assert!((nonlinear_deemphasis(nonlinear_emphasis(x)) - x).abs() < 1e-2, "{x}");
        }
    }
}
