//! 溝の凹凸から FM RF を取り出し、復調するまで。4fsc の 2 倍で計算する。
//!
//! 針の電極 (厚さ 0.2 µm の金属膜) と導電性の溝の面の間の静電容量は、間隔 `g` に対して `-ln g` で変わる。
//! 波長 λ の凹凸は、離れた電極には `exp(-2π g/λ)` でしか見えず、電極の厚さのぶん `sinc(t/λ)` も掛かる。
//! 出力は `-ln(1 - s/g)` (`s` は電極から見た凹凸) で、2 次高調波は約 -20 dB になる。
//! 915 MHz の共振回路は帯域 (Q ≒ 30 で 30 MHz) が広く、振幅の減りは等化に含める。
//!
//! 出典: \[C78\]、\[R81\]、
//! J. J. Gibson ほか "Nonlinear aperture correction in the RCA VideoDisc player", RCA Engineer 26-9 (1981) (サウンドビート)。

use crate::dsp::{atan2, convolve, design, shoulder, sin_cycles};
use crate::format::*;
use crate::mastering::{MARGIN_LINES, linear_pre_gain, unpack};
use crate::params::CedParams;
use crate::stylus::{Motion, STEPS};
use rarvs_core::rng::Rng;
use rarvs_core::simd::{x8, x8_kernel};
use rarvs_core::timing::Standard;
use rayon::prelude::*;
use std::f64::consts::TAU;

/// 記録・複製で失われる短波長 (`exp(-2π d/λ)` の d) [m]。CNR が λ 1 µm → 0.5 µm で 6 dB 落ちることから。
const REPLICATION_M: f64 = 0.11e-6;
/// 電極の厚さ [m]。
const ELECTRODE_M: f64 = 0.2e-6;
/// 潤滑油の膜 [m]。
const LUBRICANT_M: f64 = 30e-9;
/// 針は波の山に乗るので、電極は平均の面から山の高さだけ離れる。記録の山の高さ (片振幅) に対する、
/// 複製で縮んだ山の割合。
const CREST: f64 = 0.6;
/// `wear` = 1 での電極の引っ込み [m] (仮定)。
const WEAR_M: f64 = 150e-9;
/// 電極の片側だけがダイヤモンドなので、針は溝を斜めに読んでいるのと同じになり、間隔が変わると見かけの
/// 位置がずれる。その割合 (読む角度の正接)。最内周で -22 dB (1 MHz 偏移比) のサウンドビートになる。
const BEAT_SHIFT: f64 = 3.0;
/// 適応型の NLAC で残る割合 (-22 dB → -37 dB)。
const NLAC_RESIDUE: f64 = 0.18;
/// 増幅器の雑音はディスクの雑音より 10 dB 低い。
const AMP_NOISE_DB: f64 = -10.0;
/// 等化の基準にする半径 [m]。
const EQ_RADIUS_M: f64 = 0.1;
const REF_HZ: f64 = 5.0e6;

/// 音声搬送波を変調する仮の番組音 (周波数 [Hz], 周波数偏移 [Hz])。搬送波はライン周波数の半分の奇数倍で、
/// 無変調ならサウンドビートはくし形で消える。画に出るのは変調で位相がずれるためなので、音声の入力が
/// なくても話し声程度の変調を与える (規格の最大偏移は ±50 kHz)。
const PROGRAM: [(f64, f64); 3] = [(217.0, 12e3), (571.0, 9e3), (1343.0, 6e3)];

const STREAM_SURFACE: u64 = 0x4345_4410;
const STREAM_AMP: u64 = 0x4345_4411;

/// 間隔ごとの応答を用意する数と、基準からの広がりの上限 [m]。
const BANK: usize = 24;
const BANK_SPAN_M: f64 = 2.0e-6;

const PHASES: usize = 32;

/// ±何秒を欠陥として広げるか。
const GATE_STRETCH_S: f64 = 0.6e-6;

fn aperture(gap: f64, f: f64, v: f64) -> f64 {
    let lambda = v / f;
    let x = std::f64::consts::PI * ELECTRODE_M / lambda;
    (-TAU * gap / lambda).exp() * if x < 1e-6 { 1.0 } else { x.sin() / x }
}

pub fn nominal_gap(p: &CedParams) -> f64 {
    let a = 0.5e-9 * p.channel.signal_depth_nm.max(1.0) as f64;
    CREST * a + LUBRICANT_M + WEAR_M * p.stylus.wear.clamp(0.0, 1.0) as f64
}

/// 復調した 1 フィールド。
#[derive(Default)]
pub struct Demodulated {
    /// 復調したベースバンド [IRE] (直線位相プリエンファシスは戻してある)。バッファの前に余白はない
    pub video: Vec<f32>,
    /// 欠陥 (1) のサンプル
    pub gate: Vec<u8>,
    /// 平均の搬送波の振幅 (基準に対する dB)
    pub carrier_db: f32,
}

pub struct Pickup {
    s: &'static Standard,
    fs: f64,
    analytic: (Vec<f32>, Vec<f32>),
    decimate: Vec<Vec<f32>>,
    velocity: f64,
    key: Option<CedParams>,
    replicate: Vec<f32>,
    bank: Vec<Vec<f32>>,
    bank_ratio: f64,
    noise: f32,
    amp_noise: f32,
    nominal: f32,
    tone: Vec<f32>,
    height: Vec<f32>,
    rf: Vec<f32>,
    env: Vec<f32>,
    freq: Vec<f32>,
    bad: Vec<u8>,
}

/// 再生の条件。
pub struct Playback<'a> {
    /// 余白を含む各ラインの記録信号
    pub lines: Vec<&'a [i16]>,
    /// 余白を含む先頭のラインの、番組の先頭からの通しのライン番号 (4 フレームで割った余りでよい)
    pub first_line: i64,
    pub velocity: f64,
    pub motion: &'a Motion,
    /// 余白を含む各ラインの先頭での時間軸誤差 [s] (1 ライン余分)
    pub delay: &'a [f64],
    pub field_index: u64,
    pub seed: u64,
}

impl Pickup {
    pub fn new(s: &'static Standard) -> Self {
        let fs = 2.0 * s.fs as f64;
        let half = (1.1e-6 * fs).round() as usize;
        let g = nominal_gap(&CedParams::default());
        let v = groove_velocity(s, EQ_RADIUS_M);
        let loss = |f: f64| aperture(g, f, v) * (-TAU * REPLICATION_M * f / v).exp();
        let analytic = design(half, fs, 5.0, |f| {
            let band = shoulder(f, 8.6e6, 10.2e6) * (1.0 - shoulder(f, 1.1e6, 2.3e6));
            // 山を 14 dB までに抑えて、帯域の端の雑音を持ち上げない
            band * (loss(REF_HZ) / loss(f)).min(5.0)
        });
        let half_d = (0.9e-6 * fs).round() as usize;
        let n = 2 * half_d + 1;
        // 小数位置の補間を兼ねる復調後のローパス。直線位相のプリエンファシスも戻す
        let fine = design(half_d * PHASES, fs * PHASES as f64, 5.0, |f| shoulder(f, 2.9e6, 3.7e6) / linear_pre_gain(f)).0;
        let decimate = (0..=PHASES)
            .map(|ph| {
                let mut t: Vec<f32> = (0..n)
                    .map(|k| {
                        let i = (n - 1 - k) as isize * PHASES as isize + ph as isize;
                        fine.get(i as usize).copied().unwrap_or(0.0)
                    })
                    .collect();
                let sum: f32 = t.iter().sum();
                t.iter_mut().for_each(|v| *v /= sum);
                t
            })
            .collect();
        Self {
            s,
            fs,
            analytic,
            decimate,
            velocity: 0.0,
            key: None,
            replicate: Vec::new(),
            bank: Vec::new(),
            bank_ratio: 1.0,
            noise: 0.0,
            amp_noise: 0.0,
            nominal: 1.0,
            tone: Vec::new(),
            height: Vec::new(),
            rf: Vec::new(),
            env: Vec::new(),
            freq: Vec::new(),
            bad: Vec::new(),
        }
    }

    /// 相対速度と設定に合わせて応答を作り直す。速度は 1 フィールドに 1 ppm しか変わらないので、ときどきでよい。
    fn prepare(&mut self, p: &CedParams, v: f64) {
        if self.key.as_ref() == Some(p) && (v / self.velocity - 1.0).abs() < 5e-4 {
            return;
        }
        let (fs, g) = (self.fs, nominal_gap(p));
        self.replicate = design(12, fs, 4.0, |f| (-TAU * REPLICATION_M * f / v).exp()).0;
        self.bank_ratio = ((g + BANK_SPAN_M) / g).powf(1.0 / (BANK - 1) as f64);
        self.bank = (0..BANK)
            .map(|i| {
                let gap = g * self.bank_ratio.powi(i as i32);
                design(12, fs, 4.0, |f| aperture(gap, f, v)).0
            })
            .collect();
        // CNR は最内周・5 MHz・30 kHz 帯域。表面の雑音は記録の損失を受けない
        let a = 0.5e-9 * p.channel.signal_depth_nm.max(1.0) as f64;
        let vi = groove_velocity(self.s, INNER_RADIUS_M);
        let carrier = a * (-TAU * REPLICATION_M * REF_HZ / vi).exp();
        let cnr = 10f64.powf(p.channel.cnr_db as f64 / 10.0);
        let sigma = (0.5 * carrier * carrier / cnr * (fs * 0.5) / 30e3).sqrt();
        self.noise = sigma as f32;
        let g_new = nominal_gap(&CedParams { stylus: Default::default(), ..p.clone() });
        self.amp_noise = (sigma * aperture(g_new, REF_HZ, vi) / g_new * 10f64.powf(AMP_NOISE_DB / 20.0)) as f32;
        self.nominal = (a * (-TAU * REPLICATION_M * REF_HZ / v).exp() * aperture(g, REF_HZ, v) / g) as f32;
        self.velocity = v;
        self.key = Some(p.clone());
    }

    pub fn run(&mut self, p: &CedParams, play: &Playback, out: &mut Demodulated) {
        self.prepare(p, play.velocity);
        let ls = self.s.line_samples;
        let rl = 2 * ls;
        let n = play.lines.len() * rl;
        for b in [&mut self.tone, &mut self.height, &mut self.rf, &mut self.env, &mut self.freq] {
            b.resize(n, 0.0);
        }
        self.bad.resize(n, 0);
        self.modulate(play, rl);
        self.groove_height(p, play, rl);
        self.capacitance(p, play, rl);
        let any_bad = self.discriminate(p, rl);
        self.resample(play, rl, out);
        self.gate(play, &any_bad, rl, out);
        let mean = self.env.par_iter().sum::<f32>() / n as f32;
        out.carrier_db = 20.0 * (mean / self.nominal).max(1e-3).log10();
    }

    /// 映像の FM。位相はフィールドを通して連続。
    fn modulate(&mut self, play: &Playback, rl: usize) {
        let (hz0, per_ire) = ((FM_BLANK_HZ / self.fs) as f32, (FM_HZ_PER_IRE / self.fs) as f32);
        // 各ラインで進む周期数
        let mut phase: Vec<f64> = (0..play.lines.len())
            .into_par_iter()
            .map(|l| {
                let next = play.lines.get(l + 1).unwrap_or(&play.lines[l]);
                self.tone_line(play.lines[l], next, hz0, per_ire)
            })
            .collect();
        let mut at = 0.0;
        for p in &mut phase {
            let adv = *p;
            *p = at;
            at = (at + adv).fract();
        }
        self.tone.par_chunks_mut(rl).enumerate().for_each(|(l, out)| {
            let next = play.lines.get(l + 1).unwrap_or(&play.lines[l]);
            let mut ph = phase[l] as f32;
            upsample(play.lines[l], next, |m, x| {
                out[m] = ph;
                ph += hz0 + per_ire * x;
                ph -= (ph >= 1.0) as u32 as f32;
            });
            for v in out.iter_mut() {
                *v = sin_cycles(*v);
            }
        });
    }

    fn tone_line(&self, line: &[i16], next: &[i16], hz0: f32, per_ire: f32) -> f64 {
        let mut sum = 0f64;
        upsample(line, next, |_, x| sum += (hz0 + per_ire * x) as f64);
        sum
    }

    /// 複製の損失を受けた映像 + 音声搬送波 + 表面の雑音 [m]。
    fn groove_height(&mut self, p: &CedParams, play: &Playback, rl: usize) {
        let a = 0.5e-9 * p.channel.signal_depth_nm.max(0.0);
        let audio = a * AUDIO_LEVEL as f32;
        let (tone, taps, sigma) = (&self.tone, &self.replicate, self.noise);
        self.height.par_chunks_mut(rl).enumerate().for_each(|(l, out)| {
            convolve(tone, l * rl, taps, out);
            let mut rng = Rng::derive(play.seed, play.field_index, l as u64, STREAM_SURFACE);
            for v in out.iter_mut() {
                *v = *v * a + sigma * rng.normal();
            }
            for &(start, step) in &audio_phase(self.s, play.first_line + l as i64, rl)[..p.channel.audio.count()] {
                for (m, v) in out.iter_mut().enumerate() {
                    *v += audio * sin_cycles((start + step * m as f32).fract());
                }
            }
        });
    }

    /// 電極から見た凹凸と静電容量の変化。
    fn capacitance(&mut self, p: &CedParams, play: &Playback, rl: usize) {
        let g0 = nominal_gap(p) as f32;
        let (height, bank, amp) = (&self.height, &self.bank, self.amp_noise);
        let ln_ratio = self.bank_ratio.ln() as f32;
        let audio = 0.5e-9 * p.channel.signal_depth_nm.max(0.0) * AUDIO_LEVEL as f32;
        let shift = BEAT_SHIFT * if p.player.nlac { NLAC_RESIDUE } else { 1.0 };
        // 位置のずれ [m] → サンプル、中央差分
        let beat = (shift * self.fs / play.velocity * 0.5) as f32 * audio;
        self.rf.par_chunks_mut(rl).enumerate().for_each_init(Vec::new, |gaps: &mut Vec<f32>, (l, out)| {
            convolve(height, l * rl, &bank[0], out);
            let lifted = line_gaps(play.motion, l, rl, g0, gaps);
            if lifted {
                for (m, v) in out.iter_mut().enumerate().filter(|(m, _)| gaps[*m] > g0 * 1.001) {
                    let x = ((gaps[m] / g0).ln() / ln_ratio).min((BANK - 1) as f32 - 1e-3);
                    let (i, t) = (x as usize, x.fract());
                    let taps = &bank[i];
                    let at = l * rl + m;
                    let half = taps.len() / 2;
                    if at < half || at + half >= height.len() {
                        *v = 0.0;
                        continue;
                    }
                    let src = &height[at - half..=at + half];
                    *v = src.iter().zip(taps.iter().zip(&bank[i + 1])).map(|(s, (a, b))| s * (a + t * (b - a))).sum();
                }
            }
            if beat > 0.0 {
                for &(start, step) in &audio_phase(self.s, play.first_line + l as i64, rl)[..p.channel.audio.count()] {
                    let mut prev = out[0];
                    for m in 0..rl - 1 {
                        let here = out[m];
                        let slope = out[m + 1] - prev;
                        out[m] += beat * sin_cycles((start + step * m as f32).fract()) * slope;
                        prev = here;
                    }
                }
            }
            let mut rng = Rng::derive(play.seed, play.field_index, l as u64, STREAM_AMP);
            for (m, v) in out.iter_mut().enumerate() {
                let g = if lifted { gaps[m] } else { g0 };
                *v = log_response((*v / g).clamp(-0.9, 0.9)) + amp * rng.normal();
            }
        });
    }

    /// 帯域制限・等化・リミッタ・周波数弁別。戻り値は欠陥のあるライン。
    fn discriminate(&mut self, p: &CedParams, rl: usize) -> Vec<bool> {
        let rf = &self.rf;
        let (re, im) = &self.analytic;
        let floor = self.nominal * 10f32.powf(-p.player.defect_threshold_db.max(0.0) / 20.0);
        let (lo, hi) = ((0.5 / HALF_PERIOD_S.1 / self.fs) as f32, (0.5 / HALF_PERIOD_S.0 / self.fs) as f32);
        self.freq
            .par_chunks_mut(rl)
            .zip(self.env.par_chunks_mut(rl))
            .zip(self.bad.par_chunks_mut(rl))
            .enumerate()
            .map_init(
                || vec![0f32; 2 * (rl + 1)],
                |z, (l, ((freq, env), bad))| {
                    let (a, b) = z.split_at_mut(rl + 1);
                    convolve(rf, l * rl, re, a);
                    convolve(rf, l * rl, im, b);
                    if x8() { polar_x8(a, b, freq, env) } else { polar_impl(a, b, freq, env) }
                    let mut any = false;
                    for m in 0..rl {
                        let w = &freq[m.saturating_sub(3)..(m + 4).min(rl)];
                        let mean = w.iter().sum::<f32>() / w.len() as f32;
                        let is_bad = env[m] < floor || mean < lo || mean > hi;
                        bad[m] = is_bad as u8;
                        any |= is_bad;
                    }
                    any
                },
            )
            .collect()
    }

    /// 時間軸の揺れた位置で読み、輝度帯域に落とす。
    fn resample(&self, play: &Playback, rl: usize, out: &mut Demodulated) {
        let ls = rl / 2;
        let lines = self.s.raster_lines;
        out.video.resize(lines * ls, 0.0);
        let (freq, bank) = (&self.freq, &self.decimate);
        let scale = (self.fs / FM_HZ_PER_IRE) as f32;
        let blank = (FM_BLANK_HZ / FM_HZ_PER_IRE) as f32;
        out.video.par_chunks_mut(ls).enumerate().for_each(|(l, out)| {
            let (pos, slope) = line_position(play, l, rl, self.fs);
            let rate = 1.0 - slope as f32 * 0.5;
            if x8() {
                resample_x8(freq, bank, pos, slope, rate * scale, blank, out)
            } else {
                resample_impl(freq, bank, pos, slope, rate * scale, blank, out)
            }
        });
    }

    fn gate(&self, play: &Playback, any_bad: &[bool], rl: usize, out: &mut Demodulated) {
        let ls = rl / 2;
        let n = self.s.raster_lines * ls;
        out.gate.clear();
        out.gate.resize(n, 0);
        let w = (GATE_STRETCH_S * self.s.fs as f64) as isize;
        for l in any_bad.iter().enumerate().filter(|(_, b)| **b).map(|(l, _)| l) {
            let e = play.delay[l] * self.s.fs as f64;
            let base = (l * ls) as f64 - (MARGIN_LINES * ls) as f64 + e;
            let bad = &self.bad[l * rl..(l + 1) * rl];
            let mut m = 0;
            while m < rl {
                if bad[m] == 0 {
                    m += 1;
                    continue;
                }
                let start = m;
                while m < rl && bad[m] != 0 {
                    m += 1;
                }
                let a = (base + start as f64 * 0.5) as isize - w;
                let b = (base + m as f64 * 0.5) as isize + w + 1;
                let (a, b) = (a.clamp(0, n as isize) as usize, b.clamp(0, n as isize) as usize);
                out.gate[a..b].fill(1);
            }
        }
    }
}

/// 音声搬送波の、ラインの先頭での位相 [周] と 1 サンプルで進む量。
fn audio_phase(s: &Standard, line: i64, rl: usize) -> [(f32, f32); 2] {
    let t = line_time(s);
    std::array::from_fn(|i| {
        let at = |l: f64| {
            let tone = |&(f, dev): &(f64, f64)| dev / (TAU * f) * (TAU * f * (1.0 + 0.13 * i as f64) * l * t).sin();
            AUDIO_CYCLES_PER_LINE[i] * l + PROGRAM.iter().map(tone).sum::<f64>()
        };
        let (a, b) = (at(line as f64), at(line as f64 + 1.0));
        (a.rem_euclid(1.0) as f32, ((b - a) / rl as f64) as f32)
    })
}

/// 出力のライン `l` の先頭が読む RF の位置と、1 出力サンプルあたりの位置のずれの進み。
fn line_position(play: &Playback, l: usize, rl: usize, fs: f64) -> (f64, f64) {
    let (e0, e1) = (play.delay[l + MARGIN_LINES] * fs, play.delay[l + MARGIN_LINES + 1] * fs);
    (((l + MARGIN_LINES) * rl) as f64 - e0, (e1 - e0) / (rl / 2) as f64)
}

/// 2 倍の標本化。偶数番目は元の値、奇数番目は 4 点の補間。
#[inline(always)]
fn upsample(line: &[i16], next: &[i16], mut f: impl FnMut(usize, f32)) {
    let n = line.len();
    let get = |i: usize| unpack(if i < n { line[i] } else { next[i - n] });
    for i in 0..n {
        let a = unpack(line[i.saturating_sub(1)]);
        let (b, c, d) = (get(i), get(i + 1), get(i + 2));
        f(2 * i, b);
        f(2 * i + 1, (9.0 * (b + c) - a - d) * (1.0 / 16.0));
    }
}

/// `-ln(1 - x)`。`ln` を避けて 5 次まで展開する (|x| <= 0.9)。
#[inline(always)]
fn log_response(x: f32) -> f32 {
    x * (1.0 + x * (0.5 + x * (1.0 / 3.0 + x * (0.25 + x * 0.2))))
}

/// 1 ラインぶんの電極と溝の間隔。`false` ならずっと `g0`。
fn line_gaps(motion: &Motion, l: usize, rl: usize, g0: f32, out: &mut Vec<f32>) -> bool {
    let lift = &motion.lift[l * STEPS..(l + 1) * STEPS];
    let covered = motion.covers.iter().any(|c| c.start < (l + 1) as f64 && c.end > l as f64);
    if !covered && lift.iter().all(|v| *v <= 0.0) {
        return false;
    }
    let end = motion.lift.get((l + 1) * STEPS).copied().unwrap_or(lift[STEPS - 1]);
    out.clear();
    out.extend((0..rl).map(|m| {
        let x = m as f32 * STEPS as f32 / rl as f32;
        let (i, t) = (x as usize, x.fract());
        let b = if i + 1 < STEPS { lift[i + 1] } else { end };
        g0 + lift[i] + t * (b - lift[i])
    }));
    for c in &motion.covers {
        let at = |x: f64| ((x - l as f64) * rl as f64).clamp(0.0, rl as f64);
        let (a, b) = (at(c.start), at(c.end));
        if a < b {
            for (m, g) in out.iter_mut().enumerate().take(b as usize).skip(a as usize) {
                let t = ((l as f64 + m as f64 / rl as f64 - c.start) / (c.end - c.start)) as f32;
                *g += c.gap_m * (4.0 * t * (1.0 - t)).max(0.0);
            }
        }
    }
    true
}

x8_kernel! {
    fn polar_x8(a: &[f32], b: &[f32], freq: &mut [f32], env: &mut [f32]) {
        polar_impl(a, b, freq, env)
    }
}

/// 解析信号から振幅と、次のサンプルまでに進む位相 [周]。
#[inline(always)]
fn polar_impl(a: &[f32], b: &[f32], freq: &mut [f32], env: &mut [f32]) {
    let n = freq.len();
    let (a0, a1, b0, b1, env) = (&a[..n], &a[1..n + 1], &b[..n], &b[1..n + 1], &mut env[..n]);
    for m in 0..n {
        let re = a1[m] * a0[m] + b1[m] * b0[m];
        let im = b1[m] * a0[m] - a1[m] * b0[m];
        freq[m] = atan2(im, re) * (1.0 / std::f32::consts::TAU);
        env[m] = (a0[m] * a0[m] + b0[m] * b0[m]).sqrt();
    }
}

x8_kernel! {
    fn resample_x8(freq: &[f32], bank: &[Vec<f32>], pos: f64, slope: f64, scale: f32, blank: f32, out: &mut [f32]) {
        resample_impl(freq, bank, pos, slope, scale, blank, out)
    }
}

#[inline(always)]
fn resample_impl(freq: &[f32], bank: &[Vec<f32>], pos: f64, slope: f64, scale: f32, blank: f32, out: &mut [f32]) {
    let taps = bank[0].len();
    let half = taps / 2;
    for (n, o) in out.iter_mut().enumerate() {
        let x = (pos + n as f64 * (2.0 - slope)).max(half as f64);
        let i = (x as usize).min(freq.len() - half - 2);
        let t = ((x - i as f64) * PHASES as f64).clamp(0.0, PHASES as f64 - 1e-3) as f32;
        let (k, t) = (t as usize, t.fract());
        let (a, b) = (&bank[k][..taps], &bank[k + 1][..taps]);
        let src = &freq[i - half..i - half + taps];
        let mut lanes = [0f32; 8];
        let chunks = taps / 8;
        for c in 0..chunks {
            let (s, a, b) = (&src[c * 8..c * 8 + 8], &a[c * 8..c * 8 + 8], &b[c * 8..c * 8 + 8]);
            for j in 0..8 {
                lanes[j] += s[j] * (a[j] + t * (b[j] - a[j]));
            }
        }
        let mut sum: f32 = lanes.iter().sum();
        for j in chunks * 8..taps {
            sum += src[j] * (a[j] + t * (b[j] - a[j]));
        }
        *o = sum * scale - blank;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rarvs_core::timing::NTSC;

    /// 記録・再生の応答が、公表値 (10 MHz で最内周 -16 dB、最外周 -10 dB、4 MHz 基準) の近くにある
    #[test]
    fn stylus_response_is_close_to_the_published_curve() {
        let g = nominal_gap(&CedParams::default());
        let db = |r: f64| {
            let v = groove_velocity(&NTSC, r);
            let h = |f: f64| aperture(g, f, v) * (-TAU * REPLICATION_M * f / v).exp();
            20.0 * (h(10e6) / h(4e6)).log10()
        };
        let (inner, outer) = (db(INNER_RADIUS_M), db(START_RADIUS_M));
        assert!(inner < outer - 4.0 && inner > -24.0 && outer < -6.0, "{inner:.1} {outer:.1}");
    }

    /// 2 次高調波は、公表された仮定 (-20〜-26 dB) の近く
    #[test]
    fn capacitance_makes_the_expected_second_harmonic() {
        let g = nominal_gap(&CedParams::default());
        let v = groove_velocity(&NTSC, 0.1);
        let a = 42.5e-9 * (-TAU * REPLICATION_M * REF_HZ / v).exp() * aperture(g, REF_HZ, v) / g;
        let (mut h1, mut h2) = (0.0, 0.0);
        for i in 0..1000 {
            let t = TAU * i as f64 / 1000.0;
            let y = log_response((a * t.sin()) as f32) as f64;
            h1 += y * t.sin();
            h2 += y * (2.0 * t).cos();
        }
        let db = 20.0 * (h2 / h1).abs().log10();
        assert!((-28.0..-18.0).contains(&db), "{db:.1}");
    }
}
