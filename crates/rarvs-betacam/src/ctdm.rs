//! CTDM (Compressed Time Division Multiplex): 2 つの色差を 1 本のトラックに時分割で並べる。
//!
//! ```text
//! 入力   |同期|   R-Y (有効映像 52.7 µs)            |      と      |同期|   B-Y             |
//!          ↓ 時間軸を 1/2 に圧縮
//! C トラック |同期| 基準 | R-Y (26.3 µs) | ガード | B-Y (26.3 µs) | フロントポーチ |     … 1H
//! ```
//!
//! 圧縮比 1/2 と、R-Y を前半・B-Y を後半に置く順序は Sony の特許 US4774594A (書き込み 360 fH / 読み出し 720 fH)。
//! 実機と同じく「遅いクロックで書いて倍のクロックで読む」ことを、4fsc の標本を 1 つおきに取って
//! 4fsc のまま並べることで行う (圧縮後の信号の標本化周波数は 4fsc なので、帯域は 2 倍になる)。
//! 同期・ガードの長さは文献にないので、余りを割り振った仮定の値。

use rarvs_core::timing::Standard;

/// CTDM 信号のレベル。色差 (±0.5) を ±50 に置き、同期の先端は下端 (-50) (同期のレベルは仮定)
pub mod level {
    pub const SYNC: f32 = -50.0;
    pub const ZERO: f32 = 0.0;
    pub const PEAK: f32 = 50.0;
    /// 色差 ±0.5 → ±50
    pub const GAIN: f32 = 100.0;
}

/// R-Y・B-Y の区間の前後に、端の値を延ばして置くサンプル数。フィルタと補間が隣の区間を拾わないようにする
const PAD: usize = 12;
/// R-Y と B-Y の間のガードと、ライン末尾のフロントポーチ [サンプル]
const GAP: usize = 2 * PAD;

/// C トラック 1 ラインの配置 [サンプル、4fsc]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CtdmLayout {
    /// 同期の後縁
    pub sync_end: usize,
    /// R-Y の区間の先頭
    pub ry_start: usize,
    /// B-Y の区間の先頭
    pub by_start: usize,
    /// 圧縮した色差 1 つの長さ
    pub len: usize,
}

impl CtdmLayout {
    pub fn new(s: &Standard) -> Self {
        let len = s.active_width.div_ceil(2);
        let by_start = s.line_samples - GAP - len;
        let ry_start = by_start - GAP - len;
        assert!(ry_start >= s.sync_end + GAP, "CTDM が 1 ラインに収まらない");
        Self { sync_end: s.sync_end, ry_start, by_start, len }
    }

    /// 帯域制限済みの色差 (有効映像の幅、±0.5) を圧縮して並べ、同期を付ける
    pub fn multiplex(&self, ry: &[f32], by: &[f32], out: &mut [f32]) {
        out.fill(level::ZERO);
        out[..self.sync_end].fill(level::SYNC);
        for (start, src) in [(self.ry_start, ry), (self.by_start, by)] {
            for (k, o) in out[start - PAD..start + self.len + PAD].iter_mut().enumerate() {
                let i = 2 * (k as isize - PAD as isize);
                *o = level::GAIN * src[i.clamp(0, src.len() as isize - 1) as usize];
            }
        }
    }

    /// 圧縮した色差の区間を 2 倍に伸張する。間の標本は帯域制限した補間で作る
    pub fn expand(&self, line: &[f32], start: usize, out: &mut [f32]) {
        let w = half_sample_taps();
        for (n, o) in out.iter_mut().enumerate() {
            let m = start + n / 2;
            *o = if n % 2 == 0 {
                line[m]
            } else {
                w.iter().zip(&line[m + 1 - w.len() / 2..]).map(|(w, v)| w * v).sum()
            } / level::GAIN;
        }
    }
}

/// 標本の中間 (1/2) の値を求める Lanczos-6 の重み
fn half_sample_taps() -> &'static [f32; 12] {
    static T: std::sync::OnceLock<[f32; 12]> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let mut w: [f32; 12] = std::array::from_fn(|i| {
            let x = std::f32::consts::PI * (i as f32 - 5.5);
            6.0 * x.sin() * (x / 6.0).sin() / (x * x)
        });
        let sum: f32 = w.iter().sum();
        w.iter_mut().for_each(|v| *v /= sum);
        w
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rarvs_core::timing::{NTSC, NTSC_228, PAL};

    /// 2 つの色差は別々の区間に入り、伸張すると元に戻る
    #[test]
    fn multiplex_roundtrip() {
        for s in [&NTSC, &NTSC_228, &PAL] {
            let l = CtdmLayout::new(s);
            let w = s.active_width;
            let tone = |f: f32| (0..w).map(|n| 0.4 * (std::f32::consts::TAU * f * n as f32 / s.fs).sin()).collect::<Vec<_>>();
            let (ry, by) = (tone(1.5e6), tone(0.4e6));
            let mut line = vec![0.0; s.line_samples];
            l.multiplex(&ry, &by, &mut line);
            let mut out = vec![0.0; w];
            for (start, src) in [(l.ry_start, &ry), (l.by_start, &by)] {
                l.expand(&line, start, &mut out);
                for n in 20..w - 20 {
                    assert!((out[n] - src[n]).abs() < 0.01, "{n}: {} {}", out[n], src[n]);
                }
            }
            // R-Y だけなら B-Y の区間は 0
            l.multiplex(&ry, &vec![0.0; w], &mut line);
            assert!(line[l.by_start..l.by_start + l.len].iter().all(|&v| v == 0.0));
        }
    }
}
