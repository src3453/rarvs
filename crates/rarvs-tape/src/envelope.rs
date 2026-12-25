//! 1 トラックの FM 記録・再生を、搬送波の複素包絡線で計算する (ベータカムと 1 インチ Type C が使う)。
//!
//! 家庭用フォーマットの [`crate::FmChannel`] は RF の波形そのものを 2 倍オーバーサンプリングで作る。
//! 低域変換クロマとの相互変調を解くには波形が要るが、ベータカム SP の搬送波 (白 8.8 MHz) と帯域 (5.5 MHz) では、
//! 飽和で出る 3 次高調波が折り返し、ゼロ交差の間隔の平均化で高域も落ちる。
//!
//! これらのトラックには FM 信号しか乗らないので、包絡線で足りる。振幅が一定の FM を磁性体の (周波数に
//! よらない) 非線形に通すと、基本波の帯域では振幅が一定の倍率になるだけで、高調波は再生の帯域の外に出る。
//!
//! 1. 2 倍に補間して周波数変調する: z = A e^{jφ}、φ は中心搬送波からのずれの積分
//! 2. 振幅: 磁性体の基本波の利得 × RF レベル × スペーシング損失 e^{-2πfd/v} (その瞬間の搬送波周波数で)
//! 3. 再生の伝送路: 搬送波の周りで非対称な帯域制限 (上の側波帯が先に落ちる) と RF ノイズ
//! 4. リミッタ + 周波数弁別: 隣り合う標本の位相差。搬送波が下の側波帯や雑音に負けると位相が逆に回り、
//!    黒い筋や砂嵐になる
//! 5. 復調後のローパスを掛けて元のレートに戻す

use crate::tape::DROPOUT_EDGE;
use crate::{Dropout, design_fir};
use rarvs_core::filter::Biquad;
use rarvs_core::rng::Rng;
use std::f32::consts::{PI, TAU};

/// ラインの前後に端の値を流す長さ [元のレートのサンプル]
const PAD: usize = 32;
/// 補間・復調後ローパスの片側の長さ [2 倍レートのサンプル]
const HALF: usize = 32;
/// 伝送路のフィルタの片側の長さ [2 倍レートのサンプル]
const CH_HALF: usize = 24;
/// 再生アンプ・ロータリトランスの低域の限界 [Hz]
const CHANNEL_LOW_HZ: f32 = 0.8e6;

pub struct TrackFm {
    pub fs: f32,
    /// レベルの下端・上端と、それに割り当てる搬送波周波数 [Hz]
    pub level: (f32, f32),
    pub fm_hz: (f32, f32),
    /// 再生伝送路の帯域 [Hz]
    pub channel_bw_hz: f32,
    /// 復調後の帯域 (-3 dB) [Hz]
    pub post_bw_hz: f32,
    /// RF ノイズ (搬送波振幅 1 に対する、伝送路の帯域内の rms)
    pub noise: f32,
    /// 磁性体を通った搬送波の基本波の振幅 (標準の記録で 1)
    pub rf_gain: f32,
    pub writing_speed: f32,
    /// 再生 EQ が想定していないスペーシング [m]
    pub extra_spacing: f32,
}

/// 係数を計算済みの伝送路
pub struct Channel {
    c: TrackFm,
    fs2: f32,
    center: f32,
    hz_per_unit: f32,
    /// 補間の FIR のうち、標本の中間を作る係数
    interp: Vec<f32>,
    /// 伝送路の FIR (実部、虚部)
    taps_re: Vec<f32>,
    taps_im: Vec<f32>,
    post: Vec<f32>,
    /// 雑音の実部・虚部それぞれの標準偏差 (帯域制限する前)
    sigma: f32,
}

impl Channel {
    pub fn new(c: TrackFm) -> Self {
        let fs2 = 2.0 * c.fs;
        let center = 0.5 * (c.fm_hz.0 + c.fm_hz.1);
        let bw = c.channel_bw_hz.clamp(1.0e6, center + 0.48 * fs2);
        // 搬送波の周りで見た伝送路の特性。上は 4 次、下は 2 次のバターワース相当 (振幅だけ。位相は再生 EQ で補正済み)
        let gain = |f: f32| {
            let f = (f + center).max(0.0);
            let low = (f / CHANNEL_LOW_HZ).powi(2);
            low / (1.0 + low * low).sqrt() / (1.0 + (f / bw).powi(8)).sqrt()
        };
        const GRID: usize = 512;
        let (mut taps_re, mut taps_im) = (vec![0f32; 2 * CH_HALF + 1], vec![0f32; 2 * CH_HALF + 1]);
        for (i, (re, im)) in taps_re.iter_mut().zip(&mut taps_im).enumerate() {
            let n = i as f32 - CH_HALF as f32;
            for k in 0..GRID {
                let x = (k as f32 + 0.5) / GRID as f32 - 0.5;
                let (s, cs) = (TAU * x * n).sin_cos();
                let g = gain(x * fs2);
                *re += g * cs;
                *im += g * s;
            }
            let w = window(n, CH_HALF) / GRID as f32;
            *re *= w;
            *im *= w;
        }
        let bw_n = c.post_bw_hz.min(0.48 * c.fs);
        Self {
            fs2,
            center,
            hz_per_unit: (c.fm_hz.1 - c.fm_hz.0) / (c.level.1 - c.level.0),
            interp: (0..2 * HALF).map(|i| i as f32 - HALF as f32 + 0.5).map(|x| (PI * x).sin() / (PI * x) * window(x, HALF)).collect(),
            taps_re,
            taps_im,
            post: lowpass(2 * HALF + 1, bw_n, fs2),
            // 実の雑音の帯域内 rms σ は、包絡線では実部・虚部それぞれ σ になる。帯域 bw / fs2 に制限するぶん戻しておく
            sigma: c.noise.max(0.0) * (fs2 / bw.min(fs2)).sqrt(),
            c,
        }
    }

    /// 1 ラインを記録・再生する。`rf` は RF レベル、`spacing` はこのラインのスペーシング [m]
    pub fn process(&self, rec: &[f32], rf: f32, spacing: f32, drops: &[Dropout], rng: &mut Rng, out: &mut [f32]) {
        let n = rec.len();
        let m = 2 * (n + 2 * PAD);
        // --- 補間 ---
        let ext = |i: isize| rec[i.clamp(0, n as isize - 1) as usize];
        let reach = PAD + HALF;
        let src: Vec<f32> = (0..n + 2 * reach).map(|i| ext(i as isize - reach as isize)).collect();
        // --- 変調 ---
        let (mut zr, mut zi) = (vec![0f32; m + 2 * CH_HALF], vec![0f32; m + 2 * CH_HALF]);
        let k_spacing = TAU / self.c.writing_speed.max(0.1);
        let base = spacing + self.c.extra_spacing.max(0.0);
        let level = rf * self.c.rf_gain;
        let mut phase = rng.uniform() * TAU;
        let step = TAU / self.fs2;
        for j in 0..m {
            let i = j / 2;
            let v = if j % 2 == 0 { src[i + HALF] } else { dot(&src[i + 1..i + 1 + 2 * HALF], &self.interp) };
            let f = self.c.fm_hz.0 + (v - self.c.level.0) * self.hz_per_unit;
            phase += step * (f - self.center);
            if phase.abs() > PI {
                phase -= TAU * (phase / TAU).round();
            }
            let mut lift = 0f32;
            for &(a, b, depth) in drops {
                let x = i as isize - PAD as isize;
                let (a, b) = (a as isize, b as isize);
                let out = if x < a { a - x } else { (x + 1 - b).max(0) };
                if (out as usize) < DROPOUT_EDGE {
                    lift = lift.max(depth * (1.0 - out as f32 / DROPOUT_EDGE as f32));
                }
            }
            let d = base + lift;
            let a = if d > 0.0 { level * (-k_spacing * f.max(0.0) * d).exp() } else { level };
            let (s, c) = phase.sin_cos();
            (zr[CH_HALF + j], zi[CH_HALF + j]) = (a * c, a * s);
        }
        if self.sigma > 0.0 {
            for v in zr.iter_mut().chain(&mut zi) {
                *v += self.sigma * rng.normal();
            }
        }
        // --- 伝送路とリミッタ・弁別 ---
        let taps = 2 * CH_HALF + 1;
        let mut freq = vec![0f32; m];
        let mut prev = (1f32, 0f32);
        for (j, o) in freq.iter_mut().enumerate() {
            let (wr, wi) = (&zr[j..j + taps], &zi[j..j + taps]);
            // 窓は時間の順に並ぶので係数は逆順。h[-n] = conj(h[n]) から虚部の符号が反転する
            let re = dot(wr, &self.taps_re) + dot(wi, &self.taps_im);
            let im = dot(wi, &self.taps_re) - dot(wr, &self.taps_im);
            let (dr, di) = (re * prev.0 + im * prev.1, im * prev.0 - re * prev.1);
            *o = di.atan2(dr);
            prev = (re, im);
        }
        freq[0] = freq[1];
        // --- 復調後のローパスと間引き ---
        let to_level = 1.0 / (step * self.hz_per_unit);
        let mid = self.c.level.0 + (self.center - self.c.fm_hz.0) / self.hz_per_unit;
        for (i, o) in out.iter_mut().enumerate() {
            let j = 2 * (i + PAD);
            *o = mid + to_level * dot(&freq[j - HALF..j + HALF + 1], &self.post);
        }
    }
}

fn window(n: f32, half: usize) -> f32 {
    0.5 + 0.5 * (PI * n / (half + 1) as f32).cos()
}

/// 内積 (8 本の和に分けて自動ベクトル化を効かせる)
#[inline]
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0f32; 8];
    let (ca, cb) = (a.chunks_exact(8), b.chunks_exact(8));
    let tail: f32 = ca.remainder().iter().zip(cb.remainder()).map(|(x, y)| x * y).sum();
    for (x, y) in ca.zip(cb) {
        for k in 0..8 {
            acc[k] += x[k] * y[k];
        }
    }
    acc.iter().sum::<f32>() + tail
}

/// 一定の値 `x` を流し続けて落ち着いた状態のフィルタ (ラインの頭は同期の先端)
pub fn settled(mut f: Biquad, x: f32) -> Biquad {
    for _ in 0..200 {
        f.process(x);
    }
    f
}

/// 直線位相のローパス。`bw` は -3 dB の周波数
pub fn lowpass(taps: usize, bw: f32, fs: f32) -> Vec<f32> {
    let bw = bw.clamp(0.1e6, 0.45 * fs);
    let mut h = design_fir(taps, fs, |f| 1.0 / (1.0 + (f / bw).powi(12)).sqrt());
    let sum: f32 = h.iter().sum();
    h.iter_mut().for_each(|v| *v /= sum);
    h
}

/// 遅れのない FIR (端は端の値で延ばす)
pub fn convolve(taps: &[f32], src: &[f32], out: &mut [f32]) {
    let half = taps.len() / 2;
    let n = src.len();
    let mut pad = vec![0f32; n + 2 * half];
    pad[..half].fill(src[0]);
    pad[half..half + n].copy_from_slice(src);
    pad[half + n..].fill(src[n - 1]);
    for (o, w) in out.iter_mut().zip(pad.windows(taps.len())) {
        *o = w.iter().zip(taps).map(|(a, b)| a * b).sum();
    }
}
