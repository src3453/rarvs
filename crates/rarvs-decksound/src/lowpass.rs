//! 動作音の高い音を抑えるローパス (12 dB/oct)。鳴らしたまま周波数を変えられる。

use crate::SAMPLE_RATE;
use std::f32::consts::{PI, SQRT_2};

/// 周波数と掛かり具合をならす時定数 [秒]
const SMOOTH_S: f32 = 0.02;
const FS: f32 = SAMPLE_RATE as f32;

/// 係数を動かしても音が跳ねない、状態変数型の 2 次バターワース
#[derive(Default)]
pub struct LowPass {
    hz: f32,
    /// 掛かり具合。0 なら入力をそのまま返す
    wet: f32,
    s: [f32; 2],
}

impl LowPass {
    /// `hz` が 0 以下なら掛けない
    pub fn process(&mut self, hz: f32, out: &mut [f32]) {
        let on = hz > 0.0;
        if self.wet == 0.0 {
            if !on {
                return;
            }
            (self.hz, self.s) = (hz, [0.0; 2]);
        }
        if on {
            self.hz += (hz - self.hz) * (1.0 - (-(out.len() as f32) / (SMOOTH_S * FS)).exp());
        }
        let k = 1.0 - (-1.0 / (SMOOTH_S * FS)).exp();
        let g = (PI * self.hz.clamp(20.0, 0.45 * FS) / FS).tan();
        let h = 1.0 / (1.0 + g * (g + SQRT_2));
        for o in &mut *out {
            let v = h * (self.s[0] + g * (*o - self.s[1]));
            let low = self.s[1] + g * v;
            self.s = [2.0 * v - self.s[0], 2.0 * low - self.s[1]];
            self.wet += (on as u8 as f32 - self.wet) * k;
            *o += (low - *o) * self.wet;
        }
        if !on && self.wet < 1e-4 {
            self.wet = 0.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f32, n: usize) -> Vec<f32> {
        (0..n).map(|i| (2.0 * PI * hz * i as f32 / FS).sin()).collect()
    }

    /// 落ち着いた後の、`hz` の正弦波の通り具合 [dB]
    fn response(cutoff: f32, hz: f32) -> f32 {
        let mut x = sine(hz, 48_000);
        let mut f = LowPass::default();
        x.chunks_mut(64).for_each(|b| f.process(cutoff, b));
        10.0 * (2.0 * x[24_000..].iter().map(|v| v * v).sum::<f32>() / 24_000.0).log10()
    }

    #[test]
    fn attenuates_above_the_cutoff() {
        for cutoff in [200.0, 1000.0, 8000.0] {
            let (pass, edge) = (response(cutoff, cutoff / 4.0), response(cutoff, cutoff));
            assert!(pass.abs() < 0.1 && (edge + 3.0).abs() < 0.2, "{cutoff}: {pass} {edge}");
        }
        let stop = response(1000.0, 4000.0);
        assert!((-26.0..-23.0).contains(&stop), "{stop}");
    }

    #[test]
    fn off_is_exact_and_switching_does_not_click() {
        let x = sine(300.0, 48_000);
        let mut f = LowPass::default();
        let mut y = x.clone();
        y.chunks_mut(64).for_each(|b| f.process(0.0, b));
        assert_eq!(x, y);
        // 切り替えと周波数の変更を続けても、段差は元の波形の傾きと同じ程度
        for (i, b) in y.chunks_mut(64).enumerate() {
            f.process([0.0, 200.0, 8000.0, 0.0, 1000.0][i / 150 % 5], b);
        }
        let slope = |x: &[f32]| x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(slope(&y) < 1.2 * slope(&x), "{} {}", slope(&y), slope(&x));
        // 切った後は元の音に戻る
        let mut z = x.clone();
        z.chunks_mut(64).for_each(|b| f.process(0.0, b));
        assert_eq!(x[24_000..], z[24_000..]);
    }
}
