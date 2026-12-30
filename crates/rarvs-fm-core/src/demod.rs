//! FM の検波方式。伝送路を通った RF (2 倍オーバーサンプリング) から瞬時周波数 [Hz] を求める。
//!
//! どの方式も同じ RF を受け取り、後段の輝度ローパスも共通なので、違いは検波器だけから出る。
//!
//! - ゼロ交差 ([`FmDemod::ZeroCross`]): 交差の間隔から周期を測る。本体は [`super::fm`] にある
//! - 遅延線 ([`FmDemod::DelayLine`]): 振幅制限した信号と、τ だけ遅らせた信号の排他的論理和。交差 1 回が幅 τ の
//!   パルス 1 個になり、平均が周波数に比例する (パルスカウント)。搬送波の 2 倍のリップルは急なローパスで落とす
//! - ヒルベルト変換 ([`FmDemod::Hilbert`]): 解析信号の位相の、1 サンプルごとの進み
//! - PLL ([`FmDemod::Pll`]): VCO を搬送波に同期させ、その制御電圧を出力にする

use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

/// 再生 RF の FM 検波方式
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FmDemod {
    /// リミッタ + ゼロ交差の周期計測
    #[default]
    ZeroCross,
    /// リミッタ + 遅延線と掛け算 (パルスカウント)
    DelayLine,
    /// ヒルベルト変換による解析信号の位相差
    Hilbert,
    /// リミッタ + 位相同期ループ (2 次)
    Pll,
}

impl FmDemod {
    pub const ALL: [Self; 4] = [Self::ZeroCross, Self::DelayLine, Self::Hilbert, Self::Pll];
}

/// ヒルベルト変換の FIR の片側の長さ (奇数のタップだけが 0 でない)
const HILBERT_HALF: usize = 23;
const HILBERT_TAPS: usize = HILBERT_HALF.div_ceil(2);
/// 遅延線の検波のローパスの片側の最大の長さ [サンプル]
const PULSE_HALF_MAX: usize = 32;
/// ローパスの表の 1 サンプルあたりの分割数
const PULSE_PHASES: usize = 64;
/// PLL の減衰係数
const PLL_ZETA: f32 = 1.0;
/// PLL の閉ループの -3 dB 帯域 (輝度帯域に対する比)
const PLL_BW_RATIO: f32 = 1.5;
/// ζ = 1 の 2 次ループの -3 dB 帯域 (自然周波数に対する比)
const PLL_W3DB: f32 = 2.48;

/// 遅延線の検波器
#[derive(Clone)]
pub(super) struct DelayLine {
    /// 遅延 [サンプル]。中心の搬送波の 1/4 周期
    tau: f32,
    half: usize,
    /// ローパス (面積 1) を左端から積分した表。行 = 1 サンプルを [`PULSE_PHASES`] 分割した位相、列 = サンプル (2 × half)
    step: Vec<f32>,
    fs: f32,
}

/// ヒルベルト変換の検波器
#[derive(Clone)]
pub(super) struct Hilbert {
    /// 距離 1, 3, 5, … のタップ (反対側は符号が逆)
    taps: [f32; HILBERT_TAPS],
    fs: f32,
}

/// PLL の検波器
#[derive(Clone)]
pub(super) struct Pll {
    hilbert: Hilbert,
    /// 位相誤差から周波数への比例・積分の係数 [rad/サンプル]
    kp: f32,
    ki: f32,
    /// 自走周波数と VCO の可変範囲 [rad/サンプル]
    w0: f32,
    range: (f32, f32),
}

fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..40 {
        term *= (x / (2.0 * k as f64)).powi(2);
        sum += term;
    }
    sum
}

/// カイザー窓 (`u` = -1..1)
fn kaiser(beta: f64, u: f64) -> f64 {
    if u.abs() >= 1.0 { 0.0 } else { bessel_i0(beta * (1.0 - u * u).sqrt()) / bessel_i0(beta) }
}

impl DelayLine {
    pub(super) fn new(f_sync: f32, f_white: f32, luma_bw: f32, fs: f32) -> Self {
        // 通過域は輝度帯域まで、阻止域はシンクチップの搬送波の 2 倍から (60 dB)
        let stop = (2.0 * f_sync).max(1.2 * luma_bw);
        let transition = ((stop - luma_bw) / fs) as f64;
        let half = ((52.0 / (14.36 * transition) / 2.0).ceil() as usize).clamp(4, PULSE_HALF_MAX);
        let fc = (0.5 * (stop + luma_bw) / fs) as f64;
        let n = 2 * half * PULSE_PHASES;
        let kernel = |i: f64| {
            let t = i / PULSE_PHASES as f64 - half as f64;
            let x = std::f64::consts::TAU * fc * t;
            let sinc = if x.abs() < 1e-9 { 1.0 } else { x.sin() / x };
            sinc * kaiser(5.65, t / half as f64)
        };
        let mut step = Vec::with_capacity(n + 1);
        let mut acc = 0.0;
        step.push(0.0);
        for i in 0..n {
            acc += kernel(i as f64 + 0.5);
            step.push(acc);
        }
        Self {
            tau: 0.25 * fs / (0.5 * (f_sync + f_white)),
            half,
            step: (0..=PULSE_PHASES)
                .flat_map(|p| (0..2 * half).map(move |k| k * PULSE_PHASES + p))
                .map(|i| (step[i] / acc) as f32)
                .collect(),
            fs,
        }
    }

    /// 出力の遅れ [サンプル] (パルスの中心)
    pub(super) fn delay(&self) -> f32 {
        0.5 * self.tau
    }

    /// 交差の時刻 `cross` (昇順) から周波数を求める。交差のたびに元の信号と遅れた信号が 1 回ずつ反転するので、
    /// 両方の反転を時刻順にたどると排他的論理和のパルスになる。間隔が τ より短い交差ではパルスが重なって打ち消し合う
    pub(super) fn demodulate(&self, cross: &[f32], freq: &mut [f32]) {
        freq.fill(0.0);
        let gain = self.fs / (2.0 * self.tau);
        let (mut direct, mut delayed) = (0, 0);
        let mut rise = None;
        while delayed < cross.len() {
            let t = if direct < cross.len() && cross[direct] <= cross[delayed] + self.tau {
                direct += 1;
                cross[direct - 1]
            } else {
                delayed += 1;
                cross[delayed - 1] + self.tau
            };
            match rise.take() {
                None => rise = Some(t),
                Some(start) => self.add_pulse(start, t, gain, freq),
            }
        }
    }

    /// [`start`, `end`) のパルスをローパスに通して足す
    #[inline(always)]
    fn add_pulse(&self, start: f32, end: f32, gain: f32, freq: &mut [f32]) {
        let from = self.add_edge(start, gain, freq);
        let to = self.add_edge(end, -gain, freq);
        // 始まりの段差だけが 1 に達しているところ
        let len = freq.len() as isize;
        for v in &mut freq[from.clamp(0, len) as usize..to.clamp(0, len) as usize] {
            *v += gain;
        }
    }

    /// 時刻 `t` の段差をローパスに通して、変化している区間だけ足す。返り値は 1 に達するサンプル
    #[inline(always)]
    fn add_edge(&self, t: f32, gain: f32, freq: &mut [f32]) -> isize {
        let width = 2 * self.half;
        let left = t - self.half as f32;
        let first = left.ceil();
        let p = (first - left) * PULSE_PHASES as f32;
        let row = (p as usize).min(PULSE_PHASES - 1);
        let (w1, first) = (gain * (p - row as f32), first as isize);
        let w0 = gain - w1;
        let rows = &self.step[row * width..(row + 2) * width];
        let (r0, r1) = rows.split_at(width);
        let skip = (-first).clamp(0, width as isize) as usize;
        let at = (first.max(0) as usize).min(freq.len());
        for ((v, a), b) in freq[at..].iter_mut().zip(&r0[skip..]).zip(&r1[skip..]) {
            *v += w0 * a + w1 * b;
        }
        first + width as isize
    }
}

impl Hilbert {
    pub(super) fn new(fs: f32) -> Self {
        let taps = std::array::from_fn(|i| {
            let k = (2 * i + 1) as f64;
            (2.0 / (std::f64::consts::PI * k) * kaiser(5.0, k / (HILBERT_HALF + 1) as f64)) as f32
        });
        Self { taps, fs }
    }

    /// 1 サンプル前との位相差なので、半サンプル遅れる
    pub(super) const DELAY: f32 = 0.5;

    /// 90° 移相した信号 (バッファの外は 0)
    fn quadrature(&self, rf: &[f32], q: &mut [f32]) {
        let len = rf.len();
        q.fill(0.0);
        for (i, &h) in self.taps.iter().enumerate() {
            let k = 2 * i + 1;
            if k >= len {
                break;
            }
            for (o, &x) in q[k..].iter_mut().zip(rf) {
                *o += h * x;
            }
            for (o, &x) in q.iter_mut().zip(&rf[k..]) {
                *o -= h * x;
            }
        }
    }

    pub(super) fn demodulate(&self, rf: &[f32], q: &mut [f32], freq: &mut [f32]) {
        self.quadrature(rf, q);
        let k = self.fs / TAU;
        for m in 1..rf.len() {
            let (i0, q0, i1, q1) = (rf[m - 1], q[m - 1], rf[m], q[m]);
            freq[m] = k * (q1 * i0 - i1 * q0).atan2(i1 * i0 + q1 * q0);
        }
        freq[0] = freq[1];
    }
}

impl Pll {
    pub(super) fn new(f_sync: f32, f_white: f32, luma_bw: f32, fs: f32) -> Self {
        // 1 サンプル遅れの離散ループが安定な範囲に抑える
        let wn = (TAU * PLL_BW_RATIO * luma_bw / PLL_W3DB / fs).min(0.8);
        let span = f_white - f_sync;
        Self {
            hilbert: Hilbert::new(fs),
            kp: 2.0 * PLL_ZETA * wn,
            ki: wn * wn,
            w0: TAU * f_sync / fs,
            // エンファシスの行き過ぎまでは追えるようにし、搬送波が消えたときはここで止まる
            range: (TAU * (f_sync - span).max(0.3 * f_sync) / fs, TAU * (f_white + 1.5 * span).min(0.45 * fs) / fs),
        }
    }

    /// 周波数 `f` [Hz] の変調に対するループの遅れ [サンプル]。線形化したループのインパルス応答の位相から求める
    pub(super) fn delay(&self, f: f32) -> f32 {
        let w = TAU * f / self.hilbert.fs;
        let (mut err, mut acc, mut re, mut im) = (0f32, 0f32, 0f32, 0f32);
        for n in 0..512 {
            err += if n == 0 { 1.0 } else { 0.0 };
            acc += self.ki * err;
            let out = acc + self.kp * err;
            re += out * (w * n as f32).cos();
            im -= out * (w * n as f32).sin();
            err -= out;
        }
        // 入力の位相は 1 サンプル前からの進みなので、ヒルベルト変換の検波と同じ半サンプルが加わる
        -im.atan2(re) / w + Hilbert::DELAY
    }

    pub(super) fn demodulate(&self, rf: &[f32], q: &mut [f32], freq: &mut [f32]) {
        self.hilbert.quadrature(rf, q);
        let k = self.hilbert.fs / TAU;
        let ct = super::fm::cos_table();
        let mut phase = q[0].atan2(rf[0]).rem_euclid(TAU);
        let mut acc = self.w0;
        // 予測した VCO の位相での誤差から次の周波数を決める
        phase = super::fm::wrap_phase(phase + acc);
        freq[0] = k * acc;
        for m in 1..rf.len() {
            let (i, j) = (rf[m], q[m]);
            let (c, s) = (super::fm::fast_cos(ct, phase), super::fm::fast_sin(ct, phase));
            // リミッタ (振幅で割る) と掛け算の位相比較器: 位相差の sin
            let err = (j * c - i * s) / (i * i + j * j).sqrt().max(1e-9);
            acc = (acc + self.ki * err).clamp(self.range.0, self.range.1);
            let w = (acc + self.kp * err).clamp(self.range.0, self.range.1);
            freq[m] = k * w;
            phase = super::fm::wrap_phase(phase + w);
        }
    }
}
