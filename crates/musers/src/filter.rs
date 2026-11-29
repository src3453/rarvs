//! 参照フィルタ（Table 2）。
//!
//! 97.2 MHz で定義された 31 タップの対称 FIR（直流利得 3）。
//!
//! 係数を調べると、3 相・2 相の多相成分の和がそれぞれ 1・1.5 で揃っており、32.4 MHz と 48.6 MHz の
//! 整数倍に零点を持つ。つまり 32.4 → 97.2 MHz（×3）と 48.6 → 97.2 MHz（×2）の両方で使える **補間フィルタ** で、
//! 元の標本値を保つ（中心以外の 3 相目の係数の和が 0）。
//!
//! 一方、振幅特性は 8 MHz 付近で約 +3.2 dB 盛り上がり、12.15 MHz では 2.61（−1.2 dB）で、
//! 計画にある「12.15 MHz で −6 dB のロールオフ」そのものではない。総合特性との関係（プリフィルタとの
//! 組み合わせで決まるのか、係数の読み取りが違うのか）は TODO(spec): 原典で確認する。

use crate::clock::F_97_2;

/// Table 2 のタップ 0〜15（タップ 0 が中心）。
pub const REFERENCE_FILTER_HALF: [f64; 16] = [
    1.05194, 0.86489, 0.43802, 0.09126, -0.09500, -0.20629, -0.25266, -0.17670, 0.02178, 0.14519, 0.12800,
    0.04417, -0.01207, -0.01473, -0.00396, 0.00214,
];

/// 参照フィルタの直流利得。
pub const REFERENCE_FILTER_DC_GAIN: f64 = 3.0;

/// 31 タップの係数列（タップ −15〜+15）。
pub fn reference_filter_taps() -> [f64; 31] {
    let mut taps = [0.0; 31];
    for (k, &c) in REFERENCE_FILTER_HALF.iter().enumerate() {
        taps[15 + k] = c;
        taps[15 - k] = c;
    }
    taps
}

/// 参照フィルタの振幅特性（零位相）。`f_hz` は周波数 [Hz]。
pub fn reference_filter_response(f_hz: f64) -> f64 {
    let w = 2.0 * std::f64::consts::PI * f_hz / F_97_2.hz() as f64;
    REFERENCE_FILTER_HALF[0]
        + 2.0 * REFERENCE_FILTER_HALF[1..].iter().enumerate().map(|(i, &c)| c * (w * (i + 1) as f64).cos()).sum::<f64>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dc_gain_is_three() {
        assert!((reference_filter_taps().iter().sum::<f64>() - REFERENCE_FILTER_DC_GAIN).abs() < 1e-4);
        assert!((reference_filter_response(0.0) - REFERENCE_FILTER_DC_GAIN).abs() < 1e-4);
    }

    /// ×3 補間: 32.4 MHz の整数倍（標本化の像）で零になる。
    #[test]
    fn nulls_at_multiples_of_32_4_and_48_6_mhz() {
        for f in [32.4e6, 48.6e6] {
            let h = reference_filter_response(f);
            assert!(h.abs() < 1e-3, "H({f}) = {h}");
        }
    }

    /// 多相成分の和が揃う（×3 で各 1、×2 で各 1.5）。補間後も元の標本の直流が保たれる。
    #[test]
    fn polyphase_sums_are_flat() {
        let taps = reference_filter_taps();
        for (m, expected) in [(3usize, 1.0), (2, 1.5)] {
            for phase in 0..m {
                let s: f64 = taps.iter().skip(phase).step_by(m).sum();
                assert!((s - expected).abs() < 1e-3, "M={m} phase={phase}: {s}");
            }
        }
    }
}
