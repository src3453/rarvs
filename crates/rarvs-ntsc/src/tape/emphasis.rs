//! 長時間モード (NTSC の EP、PAL の LP) の非線形エンファシス。
//!
//! 記録では、入力の高域 `h` に、振幅が小さいほど大きい倍率を掛けて足す: `v = x + g(h)`。
//! 再生では同じ回路を帰還に入れて `y = v - g(h(y))` とし、記録の逆にする。小さい振幅の高域 (ほとんどが雑音) は約 7 dB 下がり、
//! 大きい輪郭は約 2 dB しか変わらない。録画と再生で特性が同じなら、雑音がなければ元の波形に戻る。
//!
//! `g(u) = u (a0 + a / (1 + |u| / c))` にしたので、再生側の式は 2 次方程式になり、反復なしで解ける。
//! 定数は、JVC の技術ガイド VTG82063 の図 3-2-4 (入力 0〜-20 dB の 5 本の特性) に当てはめた (差の rms 0.4 dB、最大 0.8 dB)。
//! 図の 0 dB は、シンクチップからホワイトピークまでの 140 IRE とした (資料に書かれていないので仮定)

use crate::filter::Biquad;
use crate::simd::{F32x8, LANES};

const CENTER_HZ: f32 = 1.216e6;
const Q: f32 = 0.5;
const A0: f32 = 0.0155;
const A: f32 = 2.646;
const C_IRE: f32 = 5.52;

/// 全ラインで共通の係数
#[derive(Clone, Copy, Debug)]
pub(super) struct NonlinearEmphasis {
    /// 高域を取り出すバンドパス [b0, b1, b2, a1, a2]
    pub bp: [f32; 5],
    pub a0: f32,
    pub a: f32,
    pub c: f32,
}

/// 1 サンプルの計算の結果: 出力と、次の状態
type Step = (f32, f32, f32);

impl NonlinearEmphasis {
    pub fn new(fs: f32) -> Self {
        Self { bp: Biquad::bandpass_at(CENTER_HZ, Q, fs).coefficients(), a0: A0, a: A, c: C_IRE }
    }

    #[inline(always)]
    fn boost(&self, u: f32) -> f32 {
        u * (self.a0 + self.a / (1.0 + u.abs() / self.c))
    }

    #[inline(always)]
    fn advance(&self, x: f32, u: f32, z2: f32) -> (f32, f32) {
        let [_, b1, b2, a1, a2] = self.bp;
        (b1 * x - a1 * u + z2, b2 * x - a2 * u)
    }

    #[inline(always)]
    fn record_step(&self, x: f32, z1: f32, z2: f32) -> Step {
        let u = self.bp[0] * x + z1;
        let (z1, z2) = self.advance(x, u, z2);
        (x + self.boost(u), z1, z2)
    }

    #[inline(always)]
    fn play_step(&self, v: f32, z1: f32, z2: f32) -> Step {
        // u = b0 y + z1 と y = v - g(u) から、|u| の 2 次方程式 (k/c) U² + b U - W = 0
        let b0 = self.bp[0];
        let w = b0 * v + z1;
        let wa = w.abs();
        let k = 1.0 + b0 * self.a0;
        let b = k + b0 * self.a - wa / self.c;
        let root = (b * b + 4.0 * k * wa / self.c).sqrt();
        // 桁落ちしないほうの解の式を使う
        let ua = if b > 0.0 { 2.0 * wa / (b + root) } else { (root - b) * self.c / (2.0 * k) };
        let u = if w < 0.0 { -ua } else { ua };
        let y = v - self.boost(u);
        let (z1, z2) = self.advance(y, u, z2);
        (y, z1, z2)
    }
}

/// 1 ラインぶんの状態。`e` が None なら何もしない
#[derive(Clone, Copy)]
pub(super) struct Emphasis {
    e: Option<NonlinearEmphasis>,
    z1: f32,
    z2: f32,
}

impl Emphasis {
    pub fn new(e: Option<NonlinearEmphasis>) -> Self {
        Self { e, z1: 0.0, z2: 0.0 }
    }

    #[inline(always)]
    pub fn record(&mut self, x: f32) -> f32 {
        let Some(e) = &self.e else { return x };
        let (y, z1, z2) = e.record_step(x, self.z1, self.z2);
        (self.z1, self.z2) = (z1, z2);
        y
    }

    #[inline(always)]
    pub fn play(&mut self, x: f32) -> f32 {
        let Some(e) = &self.e else { return x };
        let (y, z1, z2) = e.play_step(x, self.z1, self.z2);
        (self.z1, self.z2) = (z1, z2);
        y
    }
}

/// [`Emphasis`] の 8 ライン版。レーンごとに同じ演算なのでスカラー版とビット単位で一致する
#[derive(Clone, Copy)]
pub(super) struct EmphasisX8 {
    e: Option<NonlinearEmphasis>,
    z1: F32x8,
    z2: F32x8,
}

impl EmphasisX8 {
    #[inline(always)]
    pub fn new(e: Option<NonlinearEmphasis>) -> Self {
        Self { e, z1: F32x8::splat(0.0), z2: F32x8::splat(0.0) }
    }

    #[inline(always)]
    pub fn record(&mut self, x: F32x8) -> F32x8 {
        let Some(e) = self.e else { return x };
        let mut y = x;
        for l in 0..LANES {
            (y.0[l], self.z1.0[l], self.z2.0[l]) = e.record_step(x.0[l], self.z1.0[l], self.z2.0[l]);
        }
        y
    }

    #[inline(always)]
    pub fn play(&mut self, x: F32x8) -> F32x8 {
        let Some(e) = self.e else { return x };
        let mut y = x;
        for l in 0..LANES {
            (y.0[l], self.z1.0[l], self.z2.0[l]) = e.play_step(x.0[l], self.z1.0[l], self.z2.0[l]);
        }
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f32 = 14_318_182.0;

    /// 記録の特性が JVC の図 3-2-4 と 1 dB 以内で合う
    #[test]
    fn record_matches_the_published_curves() {
        for (level, want) in [(-20.0f32, [6.1f32, 7.05, 6.5]), (-10.0, [2.55, 4.5, 4.65]), (0.0, [1.2, 2.1, 2.1])] {
            for (f, want) in [0.5e6f32, 1e6, 2e6].into_iter().zip(want) {
                let mut e = Emphasis::new(Some(NonlinearEmphasis::new(FS)));
                let amp = 70.0 * 10f32.powf(level / 20.0);
                let w = f64::from(f) * std::f64::consts::TAU / f64::from(FS);
                let (mut re, mut im) = (0f64, 0f64);
                for n in 0..20_000 {
                    let (s, c) = (w * n as f64).sin_cos();
                    let y = f64::from(e.record(amp * s as f32));
                    if n >= 2000 {
                        re += y * s;
                        im += y * c;
                    }
                }
                let gain = 20.0 * ((re.hypot(im) / 9000.0) as f32 / amp).log10();
                assert!((gain - want).abs() < 1.0, "{level} dB, {f} Hz: {gain} / {want}");
            }
        }
    }

    /// 再生は記録の逆で、小さい雑音だけなら大きく下げる
    #[test]
    fn play_inverts_record() {
        let e = Some(NonlinearEmphasis::new(FS));
        let (mut rec, mut play) = (Emphasis::new(e), Emphasis::new(e));
        let (mut quiet_in, mut quiet_out, mut quiet) = (0f32, 0f32, Emphasis::new(e));
        let mut rng = crate::rng::Rng::derive(1, 2, 3, 4);
        for n in 0..5000 {
            let x = if n / 90 % 2 == 0 { -40.0 } else { 100.0 } + 5.0 * rng.normal();
            let y = play.play(rec.record(x));
            assert!((x - y).abs() < 2e-3, "{n}: {x} {y}");
            let v = (n as f32 * std::f32::consts::TAU * 1.2e6 / FS).sin();
            let q = quiet.play(v);
            quiet_in += v * v;
            quiet_out += q * q;
        }
        let db = 10.0 * (quiet_out / quiet_in).log10();
        assert!((-12.0..-6.0).contains(&db), "{db}");
    }
}
