//! 1 トラックの FM 記録・再生を、搬送波の複素包絡線で計算する (ベータカム、1 インチ Type C、LaserDisc が使う)。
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
//!
//! 計算は標本の方向に自動ベクトル化が効く形 (分岐のない多項式の sin・cos・exp・atan2、出力を束にした FIR) で書き、
//! [`simd::x8_kernel!`] で AVX2 版も作る。演算の順序は同じなので、スカラー経路と結果はビット単位で一致する。

use crate::{DROPOUT_EDGE, Dropout, design_fir};
use rarvs_core::filter::Biquad;
use rarvs_core::rng::Rng;
use rarvs_core::simd::{self, x8_kernel};
use rarvs_core::timing::MAX_LINE_SAMPLES;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// ラインの前後に端の値を流す長さ [元のレートのサンプル]
const PAD: usize = 32;
/// 補間・復調後ローパスの片側の長さ [2 倍レートのサンプル]
const HALF: usize = 32;
/// 伝送路のフィルタの片側の長さ [2 倍レートのサンプル]
const CH_HALF: usize = 24;
/// 再生アンプ・ロータリトランスの低域の限界 [Hz]
const CHANNEL_LOW_HZ: f32 = 0.8e6;
/// 余白を含む 1 ラインの長さの上限 [元のレートのサンプル]
const MAX_LEN: usize = MAX_LINE_SAMPLES + 2 * PAD;

#[derive(Clone, Copy, Debug, PartialEq)]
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
    /// 補間の FIR のうち、標本の中間を作る係数。左右対称なので、中心から外へ向かう片側だけ持つ
    interp: [f32; HALF],
    /// 伝送路の FIR の中心から後ろの片側 (実部は偶対称、虚部は奇対称)
    taps_re: [f32; CH_HALF + 1],
    taps_im: [f32; CH_HALF + 1],
    /// 復調後のローパスの中心から後ろの片側 (偶対称)
    post: [f32; HALF + 1],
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
        let (mut taps_re, mut taps_im) = ([0f32; CH_HALF + 1], [0f32; CH_HALF + 1]);
        for (n, (re, im)) in taps_re.iter_mut().zip(&mut taps_im).enumerate() {
            let n = n as f32;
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
            interp: std::array::from_fn(|i| {
                let x = i as f32 + 0.5;
                (PI * x).sin() / (PI * x) * window(x, HALF)
            }),
            taps_re,
            taps_im,
            post: lowpass(2 * HALF + 1, bw_n, fs2)[HALF..].try_into().unwrap(),
            // 実の雑音の帯域内 rms σ は、包絡線では実部・虚部それぞれ σ になる。帯域 bw / fs2 に制限するぶん戻しておく
            sigma: c.noise.max(0.0) * (fs2 / bw.min(fs2)).sqrt(),
            c,
        }
    }

    /// `slot` の係数を使い回し、設定が変わったときだけ作り直す (係数の計算は 1 フィールドの処理の中では重い)
    pub fn cached(slot: &mut Option<Self>, c: TrackFm) -> &Self {
        if slot.as_ref().is_none_or(|v| v.c != c) {
            *slot = Some(Self::new(c));
        }
        slot.as_ref().unwrap()
    }

    /// 1 ラインを記録・再生する。`rf` は RF レベル、`spacing` はこのラインのスペーシング [m]
    pub fn process(&self, rec: &[f32], rf: f32, spacing: f32, drops: &[Dropout], rng: &mut Rng, out: &mut [f32]) {
        if simd::x8() { process_x8(self, rec, rf, spacing, drops, rng, out) } else { self.process_impl(rec, rf, spacing, drops, rng, out) }
    }

    #[inline(always)]
    fn process_impl(&self, rec: &[f32], rf: f32, spacing: f32, drops: &[Dropout], rng: &mut Rng, out: &mut [f32]) {
        let n = rec.len();
        assert!((1..=MAX_LINE_SAMPLES).contains(&n) && out.len() == n);
        // 元のレートと 2 倍レートの、前後の余白を含む長さ
        let len = n + 2 * PAD;
        let m = 2 * len;
        // --- 補間 ---
        const REACH: usize = PAD + HALF;
        let mut src = [0f32; MAX_LINE_SAMPLES + 2 * REACH];
        let src = &mut src[..n + 2 * REACH];
        src[..REACH].fill(rec[0]);
        src[REACH..REACH + n].copy_from_slice(rec);
        src[REACH + n..].fill(rec[n - 1]);
        let mut mid = [0f32; MAX_LEN];
        let mid = &mut mid[..len];
        // 出力 i は src[i + HALF] と src[i + HALF + 1] の中間
        half_band(&self.interp, src, mid);
        // --- 変調 (標本ごとの搬送波周波数と位相) ---
        let mut f = [0f32; 2 * MAX_LEN];
        let f = &mut f[..m];
        for (o, (&a, &b)) in f.chunks_exact_mut(2).zip(src[HALF..].iter().zip(mid.iter())) {
            for (o, v) in o.iter_mut().zip([a, b]) {
                *o = self.c.fm_hz.0 + (v - self.c.level.0) * self.hz_per_unit;
            }
        }
        let step = TAU / self.fs2;
        let mut ph = [0f32; 2 * MAX_LEN];
        let ph = &mut ph[..m];
        let mut phase = rng.uniform() * TAU;
        for (o, f) in ph.iter_mut().zip(f.iter()) {
            phase += step * (f - self.center);
            if phase.abs() > PI {
                phase -= TAU * (phase / TAU).round();
            }
            *o = phase;
        }
        // --- 振幅 ---
        let level = rf * self.c.rf_gain;
        let base = spacing + self.c.extra_spacing.max(0.0);
        let mut amp = [level; 2 * MAX_LEN];
        let amp = &mut amp[..m];
        if base > 0.0 || !drops.is_empty() {
            let mut lift = [0f32; MAX_LEN];
            let lift = &mut lift[..len];
            for &(a, b, depth) in drops {
                let (a, b) = ((a + PAD) as isize, (b + PAD) as isize);
                let edge = DROPOUT_EDGE as isize;
                let range = (a - edge).clamp(0, len as isize)..(b + edge).clamp(0, len as isize);
                for x in range {
                    let out = if x < a { a - x } else { (x + 1 - b).max(0) };
                    if (out as usize) < DROPOUT_EDGE {
                        let v = &mut lift[x as usize];
                        *v = v.max(depth * (1.0 - out as f32 / DROPOUT_EDGE as f32));
                    }
                }
            }
            let k = TAU / self.c.writing_speed.max(0.1);
            let mut depth = [0f32; 2 * MAX_LEN];
            for (o, l) in depth.chunks_exact_mut(2).zip(lift.iter()) {
                o.fill((base + l).max(0.0));
            }
            for ((a, f), d) in amp.iter_mut().zip(f.iter()).zip(&depth) {
                *a = level * exp_neg(k * f.max(0.0) * d);
            }
        }
        let (mut zr, mut zi) = ([0f32; 2 * (MAX_LEN + CH_HALF)], [0f32; 2 * (MAX_LEN + CH_HALF)]);
        let (zr, zi) = (&mut zr[..m + 2 * CH_HALF], &mut zi[..m + 2 * CH_HALF]);
        for (((r, i), a), p) in zr[CH_HALF..].iter_mut().zip(&mut zi[CH_HALF..]).zip(amp.iter()).zip(ph.iter()) {
            let (s, c) = sin_cos(*p);
            (*r, *i) = (a * c, a * s);
        }
        if self.sigma > 0.0 {
            for v in zr.iter_mut().chain(zi.iter_mut()) {
                *v += self.sigma * rng.normal();
            }
        }
        // --- 伝送路とリミッタ・弁別 ---
        // 先頭に 1 つ前の値 (1, 0) を置く
        let (mut re, mut im) = ([0f32; 2 * MAX_LEN + 1], [0f32; 2 * MAX_LEN + 1]);
        let (re, im) = (&mut re[..m + 1], &mut im[..m + 1]);
        re[0] = 1.0;
        complex_fir(&self.taps_re, &self.taps_im, zr, zi, &mut re[1..], &mut im[1..]);
        let mut freq = [0f32; 2 * MAX_LEN];
        let freq = &mut freq[..m];
        let (prev, cur) = ((&re[..m], &im[..m]), (&re[1..], &im[1..]));
        for (j, o) in freq.iter_mut().enumerate() {
            let ((pr, pi), (cr, ci)) = ((prev.0[j], prev.1[j]), (cur.0[j], cur.1[j]));
            *o = atan2(ci * pr - cr * pi, cr * pr + ci * pi);
        }
        freq[0] = freq[1];
        // --- 復調後のローパスと間引き ---
        // 出力は 1 つおきなので、偶数番目と奇数番目に分けてから掛ける
        let (mut even, mut odd) = ([0f32; MAX_LEN], [0f32; MAX_LEN]);
        for ((e, o), v) in even.iter_mut().zip(&mut odd).zip(freq.chunks_exact(2)) {
            (*e, *o) = (v[0], v[1]);
        }
        decimate(&self.post, &even[..len], &odd[..len], out);
        let to_level = 1.0 / (step * self.hz_per_unit);
        let mid = self.c.level.0 + (self.center - self.c.fm_hz.0) / self.hz_per_unit;
        out.iter_mut().for_each(|v| *v = mid + to_level * *v);
    }
}

x8_kernel! {
    fn process_x8(ch: &Channel, rec: &[f32], rf: f32, spacing: f32, drops: &[Dropout], rng: &mut Rng, out: &mut [f32]) {
        ch.process_impl(rec, rf, spacing, drops, rng, out)
    }
}

/// FIR で一度に計算する出力の数
const BLOCK: usize = 16;

/// 長さ `len` の出力を [`BLOCK`] 個ずつ `f(先頭, 束)` で作る。端数は最後の束を手前に重ねて計算し直す
/// (どの出力も位置だけで決まるので結果は変わらない)。`len` は [`BLOCK`] 以上
#[inline(always)]
fn blocks(len: usize, mut f: impl FnMut(usize)) {
    assert!(len >= BLOCK);
    for i in (0..len - BLOCK).step_by(BLOCK) {
        f(i);
    }
    f(len - BLOCK);
}

#[inline(always)]
fn at(v: &[f32], i: usize) -> &[f32; BLOCK] {
    v[i..i + BLOCK].try_into().unwrap()
}

/// 隣り合う標本の中間を作る対称な FIR。`out[i] = Σ_k h[k]·(src[i + HALF - k] + src[i + HALF + 1 + k])`
#[inline(always)]
fn half_band(h: &[f32; HALF], src: &[f32], out: &mut [f32]) {
    assert!(src.len() >= out.len() + 2 * HALF);
    blocks(out.len(), |i| {
        let mut acc = [0f32; BLOCK];
        for (k, h) in h.iter().enumerate() {
            let (a, b) = (at(src, i + HALF - k), at(src, i + HALF + 1 + k));
            for x in 0..BLOCK {
                acc[x] += h * (a[x] + b[x]);
            }
        }
        out[i..i + BLOCK].copy_from_slice(&acc);
    });
}

/// 実部が偶対称・虚部が奇対称な複素 FIR。`out[j]` の中心は `z[j + CH_HALF]`
#[inline(always)]
fn complex_fir(hr: &[f32; CH_HALF + 1], hi: &[f32; CH_HALF + 1], zr: &[f32], zi: &[f32], out_r: &mut [f32], out_i: &mut [f32]) {
    assert!(zr.len() == out_r.len() + 2 * CH_HALF && zi.len() == zr.len() && out_i.len() == out_r.len());
    blocks(out_r.len(), |j| {
        let c = j + CH_HALF;
        let (r0, i0) = (at(zr, c), at(zi, c));
        let mut acc_r: [f32; BLOCK] = std::array::from_fn(|x| hr[0] * r0[x]);
        let mut acc_i: [f32; BLOCK] = std::array::from_fn(|x| hr[0] * i0[x]);
        for k in 1..=CH_HALF {
            let (ra, rb) = (at(zr, c - k), at(zr, c + k));
            let (ia, ib) = (at(zi, c - k), at(zi, c + k));
            // Σ h[k] z[c - k] を k と -k でまとめる (h[-k] = conj(h[k]))
            for x in 0..BLOCK {
                acc_r[x] += hr[k] * (ra[x] + rb[x]) + hi[k] * (ib[x] - ia[x]);
            }
            for x in 0..BLOCK {
                acc_i[x] += hr[k] * (ia[x] + ib[x]) + hi[k] * (ra[x] - rb[x]);
            }
        }
        out_r[j..j + BLOCK].copy_from_slice(&acc_r);
        out_i[j..j + BLOCK].copy_from_slice(&acc_i);
    });
}

/// 2 倍レートの信号 (偶数番目・奇数番目) に対称なローパスを掛け、`PAD` 番目から偶数番目の位置の値だけを出す
#[inline(always)]
fn decimate(h: &[f32; HALF + 1], even: &[f32], odd: &[f32], out: &mut [f32]) {
    assert!(even.len() == out.len() + 2 * PAD && odd.len() == even.len());
    blocks(out.len(), |i| {
        let c = i + PAD;
        let e = at(even, c);
        let mut acc: [f32; BLOCK] = std::array::from_fn(|x| h[0] * e[x]);
        for k in 1..=HALF {
            // 中心から k 離れた標本。奇数番目の標本 m は 2 倍レートの 2m + 1
            let (a, b) = if k % 2 == 0 { (at(even, c - k / 2), at(even, c + k / 2)) } else { (at(odd, c - k.div_ceil(2)), at(odd, c + k / 2)) };
            for x in 0..BLOCK {
                acc[x] += h[k] * (a[x] + b[x]);
            }
        }
        out[i..i + BLOCK].copy_from_slice(&acc);
    });
}

/// |x| ≤ π の (sin, cos)。半分の角の級数から倍角の公式で求める (誤差は f32 の丸めの数倍)
#[inline(always)]
fn sin_cos(x: f32) -> (f32, f32) {
    let t = 0.5 * x;
    let u = t * t;
    let s = t * (1.0 + u * (-1.0 / 6.0 + u * (1.0 / 120.0 + u * (-1.0 / 5040.0 + u * (1.0 / 362_880.0 - u * (1.0 / 39_916_800.0))))));
    let c = 1.0 + u * (-0.5 + u * (1.0 / 24.0 + u * (-1.0 / 720.0 + u * (1.0 / 40_320.0 + u * (-1.0 / 3_628_800.0 + u * (1.0 / 479_001_600.0))))));
    (2.0 * s * c, 1.0 - 2.0 * s * s)
}

/// e^{-x} (x ≥ 0)。x が 87 を超えたら e^{-87} ≒ 0 とする
#[inline(always)]
fn exp_neg(x: f32) -> f32 {
    // 1.5·2^23 を足すと小数部が丸めで落ち、整数が仮数部の下位に残る
    const ROUND: f32 = 12_582_912.0;
    let x = -(if x < 87.0 { x } else { 87.0 });
    let t = x * std::f32::consts::LOG2_E + ROUND;
    let n = t - ROUND;
    // ln 2 を上位と下位に分けて引く
    let r = x - n * 0.693_359_4 + n * 2.121_944_4e-4;
    let p = 1.0 + r * (1.0 + r * (0.5 + r * (1.0 / 6.0 + r * (1.0 / 24.0 + r * (1.0 / 120.0 + r * (1.0 / 720.0))))));
    let e = t.to_bits().wrapping_sub(ROUND.to_bits()).wrapping_add(127) << 23;
    p * f32::from_bits(e)
}

/// atan2 (両方 0 なら 0)。誤差は 1e-6 rad 未満
#[inline(always)]
fn atan2(y: f32, x: f32) -> f32 {
    let (ax, ay) = (x.abs(), y.abs());
    let swap = ay > ax;
    let (hi, lo) = if swap { (ay, ax) } else { (ax, ay) };
    let hi = if hi > f32::MIN_POSITIVE { hi } else { f32::MIN_POSITIVE };
    let t = lo / hi;
    let u = t * t;
    // [0, 1] の arctan のミニマックス近似 (奇数次の多項式)
    let p = 0.002_823_638_9;
    let p = p * u - 0.015_956_903;
    let p = p * u + 0.042_504_99;
    let p = p * u - 0.074_890_09;
    let p = p * u + 0.106_347_93;
    let p = p * u - 0.142_027_36;
    let p = p * u + 0.199_926_96;
    let p = p * u - 0.333_331_02;
    let a = t + t * (u * p);
    let a = if swap { FRAC_PI_2 - a } else { a };
    let a = if x < 0.0 { PI - a } else { a };
    if y < 0.0 { -a } else { a }
}

fn window(n: f32, half: usize) -> f32 {
    0.5 + 0.5 * (PI * n / (half + 1) as f32).cos()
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

/// 設定が変わったときだけ [`lowpass`] の係数を作り直す
#[derive(Default)]
pub struct LowpassCache {
    key: (usize, f32, f32),
    taps: Vec<f32>,
}

impl LowpassCache {
    pub fn get(&mut self, taps: usize, bw: f32, fs: f32) -> &[f32] {
        if self.key != (taps, bw, fs) {
            (self.key, self.taps) = ((taps, bw, fs), lowpass(taps, bw, fs));
        }
        &self.taps
    }
}

/// 遅れのない FIR (端は端の値で延ばす)
pub fn convolve(taps: &[f32], src: &[f32], out: &mut [f32]) {
    let half = taps.len() / 2;
    let n = src.len();
    let mut pad = vec![0f32; n + 2 * half];
    pad[..half].fill(src[0]);
    pad[half..half + n].copy_from_slice(src);
    pad[half + n..].fill(src[n - 1]);
    if simd::x8() { fir_x8(taps, &pad, out) } else { fir(taps, &pad, out) }
}

/// `out[i] = Σ_k taps[k]·src[i + k]` (k の順に足す)
#[inline(always)]
fn fir_impl(taps: &[f32], src: &[f32], out: &mut [f32]) {
    blocks(out.len(), |i| {
        let mut acc = [0f32; BLOCK];
        for (k, h) in taps.iter().enumerate() {
            let s = at(src, i + k);
            for x in 0..BLOCK {
                acc[x] += s[x] * h;
            }
        }
        out[i..i + BLOCK].copy_from_slice(&acc);
    });
}

fn fir(taps: &[f32], src: &[f32], out: &mut [f32]) {
    fir_impl(taps, src, out)
}

x8_kernel! {
    fn fir_x8(taps: &[f32], src: &[f32], out: &mut [f32]) {
        fir_impl(taps, src, out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approximations_match_std() {
        for i in -20_000..=20_000 {
            let x = PI * i as f32 / 20_000.0;
            let ((s, c), (ws, wc)) = (sin_cos(x), x.sin_cos());
            assert!((s - ws).abs() < 1e-6 && (c - wc).abs() < 1e-6, "sin_cos({x})");
            let r = 10f32.powi(i % 12);
            let d = (atan2(r * ws, r * wc) - (r * ws).atan2(r * wc)).abs();
            assert!(d < 1e-6, "atan2 at {x}: {d}");
            let y = (i + 20_000) as f32 * 0.002;
            assert!((exp_neg(y) / (-y).exp() - 1.0).abs() < 1e-5, "exp(-{y})");
        }
        assert_eq!(atan2(0.0, 0.0), 0.0);
        assert!(exp_neg(1e9) < 1e-37 && exp_neg(f32::INFINITY) < 1e-37);
    }

    /// AVX2 の経路はスカラーの経路とビット単位で一致する (ドロップアウト・スペーシング・雑音あり)
    #[test]
    fn x8_matches_scalar() {
        if !simd::x8() {
            return;
        }
        let ch = Channel::new(TrackFm {
            fs: 14.318_18e6,
            level: (-40.0, 100.0),
            fm_hz: (6.8e6, 8.8e6),
            channel_bw_hz: 14.0e6,
            post_bw_hz: 6.0e6,
            noise: 0.0045,
            rf_gain: 1.0,
            writing_speed: 6.9,
            extra_spacing: 0.0,
        });
        for n in [910, 1135, 903] {
            let rec: Vec<f32> = (0..n).map(|i| 30.0 + 60.0 * (i as f32 * 0.21).sin()).collect();
            for (spacing, drops) in [(0.0, vec![]), (0.05e-6, vec![(0, 9, 1e-6), (300, 340, 2e-6), (n - 5, n, 1e-6)])] {
                let (mut a, mut b) = (vec![0f32; n], vec![0f32; n]);
                ch.process_impl(&rec, 0.9, spacing, &drops, &mut Rng::new(5), &mut a);
                process_x8(&ch, &rec, 0.9, spacing, &drops, &mut Rng::new(5), &mut b);
                assert!(a.iter().zip(&b).all(|(a, b)| a.to_bits() == b.to_bits()));
            }
        }
    }
}
