//! 2 トラック並列の FM 記録・再生と、走行系・媒体の劣化。
//!
//! FM の記録・伝送路・復調は rarvs-ntsc の [`FmChannel`] をそのまま使う (TCI クロック 17.199 MHz を元のレートとし、
//! 内部で 2 倍にオーバーサンプリングする)。低域変換クロマはないので重畳しない。
//! `FmChannel` は復調後のローパスを元のレートの 0.4 倍 (6.9 MHz) で頭打ちにするので、TCI の帯域 (約 8 MHz) より
//! 少し狭い。
//!
//! 2 トラックは同じドラムの別々のヘッドで同時に読む。
//! - 時間軸: ワウ (ゆっくりした変動) とジッタ (ラインごとのランダムウォーク) は 2 トラック共通。ヘッドの取り付け
//!   位置の差 (スキュー) とヘッドごとの細かいジッタはトラックごとに違う
//! - 復調器: 利得とオフセットの誤差はトラックごと (再生側は CAL で補正する)
//! - 媒体: ドロップアウトとヘッドの目詰まりはトラックごとに起きる。再生側はエンベロープ検出で RF が
//!   落ちた区間を知る ([`TciField::dropouts`])

use crate::format::*;
use crate::signal::TciField;
use rayon::prelude::*;
use rarvs_core::filter::fractional_shift;
use rarvs_core::rng::Rng;
use rarvs_core::simd::LANES;
use rarvs_core::timing::Levels;
use rarvs_magnetic_core::{MagneticModel, MagneticTransfer};
use rarvs_tape::{Dropout, FmDemod, tape::fm::{FmChannel, FmConfig}};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TapeConfig {
    /// RF ノイズ (搬送波振幅 1 に対する、伝送路の帯域内の rms)
    pub noise: f32,
    /// 再生伝送路の帯域 [Hz]
    pub channel_bw_hz: f32,
    /// 復調後の帯域 [Hz] (`FmChannel` の上限で 0.4 × 17.199 MHz に抑えられる)
    pub baseband_bw_hz: f32,
    /// 復調器の利得の誤差 (1 = 誤差なし)。[Sub, Main]
    pub gain: [f32; 2],
    /// 復調器のオフセットの誤差 [%]。[Sub, Main]
    pub offset: [f32; 2],
    /// 再生 RF レベル (0 でそのトラックの信号がなくなる)。[Sub, Main]
    pub rf_level: [f32; 2],
    /// ワウの振幅 [ns] (両トラック共通。周期は 1 秒前後)
    pub wow_ns: f32,
    /// ジッタ: ラインごとのランダムウォークの 1 歩の rms [ns] (両トラック共通)
    pub jitter_ns: f32,
    /// ヘッドごとの独立なジッタの rms [ns]
    pub head_jitter_ns: f32,
    /// Main トラックの Sub トラックに対する一定の遅れ [ns] (ヘッドの取り付け位置の差)
    pub skew_ns: f32,
    /// トラックあたり 1 フィールドのドロップアウトの平均個数
    pub dropouts_per_field: f32,
    /// ドロップアウトの平均の長さ [µs]
    pub dropout_us: f32,
    /// トラックごとに、1 フィールドあたりヘッドが目詰まりし始める確率
    pub clog_rate: f32,
    /// 目詰まりの平均の長さ [フィールド]
    pub clog_fields: f32,
}

impl Default for TapeConfig {
    fn default() -> Self {
        Self {
            noise: 0.03,
            channel_bw_hz: 15.0e6,
            baseband_bw_hz: 8.0e6,
            gain: [1.0; 2],
            offset: [0.0; 2],
            rf_level: [1.0; 2],
            wow_ns: 0.0,
            jitter_ns: 0.0,
            head_jitter_ns: 0.0,
            skew_ns: 0.0,
            dropouts_per_field: 0.0,
            dropout_us: 8.0,
            clog_rate: 0.0,
            clog_fields: 20.0,
        }
    }
}

/// エンベロープ検出がドロップアウトとみなす RF レベル (中心搬送波での振幅比)
const ENVELOPE_THRESHOLD: f32 = 0.3;
/// 搬送波の中心周波数 [Hz] (エンベロープの見積もり用)
const CENTER_HZ: f32 = 0.5 * (FM_SYNC_HZ + FM_WHITE_HZ);

pub struct Tape {
    cfg: TapeConfig,
    fm: FmChannel,
    /// ジッタのランダムウォークの状態 [ns]
    walk: f32,
    /// トラックごとの目詰まりの残りフィールド数
    clog_left: [f32; 2],
}

impl Tape {
    pub fn new(cfg: TapeConfig) -> Self {
        let fm = FmChannel::new(&FmConfig {
            fs: TCI_CLOCK_HZ,
            f_sync_hz: FM_SYNC_HZ,
            f_white_hz: FM_WHITE_HZ,
            levels: Levels { sync: level::SYNC, blank: level::BLANK, black: level::BLACK, white: level::WHITE, burst: 1.0 },
            channel_bw_hz: cfg.channel_bw_hz,
            luma_bw_hz: cfg.baseband_bw_hz,
            noise: cfg.noise.max(0.0),
            color_under_hz: 0.0,
            color_under_level: 0.0,
            mag: MagneticTransfer::new(MagneticModel::Linear, 1.0),
            writing_speed: WRITING_SPEED,
            extra_spacing: 0.0,
            head_loss: 0.0,
            ja_oversample: 2,
            demod: FmDemod::ZeroCross,
        });
        Self { cfg, fm, walk: 0.0, clog_left: [0.0; 2] }
    }

    pub fn config(&self) -> &TapeConfig {
        &self.cfg
    }

    /// 設定を変える。FM の伝送路に関わる値が変わったときだけ作り直す (走行系の状態は保つ)
    pub fn set_config(&mut self, cfg: TapeConfig) {
        let rebuild = (cfg.noise, cfg.channel_bw_hz, cfg.baseband_bw_hz)
            != (self.cfg.noise, self.cfg.channel_bw_hz, self.cfg.baseband_bw_hz);
        if rebuild {
            let (walk, clog) = (self.walk, self.clog_left);
            *self = Self::new(cfg);
            self.walk = walk;
            self.clog_left = clog;
        } else {
            self.cfg = cfg;
        }
    }

    /// 1 フィールドを記録・再生する。`index` は通算フィールド番号 (雑音の種と時間)
    pub fn process(&mut self, field: &TciField, seed: u64, index: u64) -> TciField {
        let plan = self.plan(seed, index);
        let mut out = TciField::blank(field.parity);
        self.render(&plan, field, seed, index, &mut out);
        out
    }

    /// 1 フレーム (2 フィールド、通算フィールド番号 `index`, `index + 1`) を記録・再生する。
    /// [`Self::process`] を 2 回呼ぶのと同じ結果で、2 フィールドを並列に処理し `out` のバッファを使い回す
    pub fn process_frame_into(&mut self, fields: &[TciField; 2], seed: u64, index: u64, out: &mut [TciField; 2]) {
        // 走行系の状態 (ジッタのランダムウォーク・目詰まり) はフィールド順に進める
        let plans = [self.plan(seed, index), self.plan(seed, index + 1)];
        let [o0, o1] = out;
        rayon::join(
            || self.render(&plans[0], &fields[0], seed, index, o0),
            || self.render(&plans[1], &fields[1], seed, index + 1, o1),
        );
    }

    /// フィールドの走行系・媒体の乱れを決める (逐次。状態を進める)
    fn plan(&mut self, seed: u64, index: u64) -> FieldPlan {
        let c = self.cfg;
        let ns = TCI_CLOCK_HZ * 1e-9;

        // 両トラック共通の時間軸誤差 [サンプル] (ワウ + ランダムウォーク)
        let mut ev = Rng::derive(seed, index, u64::MAX, 0);
        let mut common = vec![0f32; CHANNEL_LINES];
        for (l, v) in common.iter_mut().enumerate() {
            let t = (index as f32 * CHANNEL_LINES as f32 + l as f32) / TCI_LINE_HZ;
            let wow = c.wow_ns * (0.8 * (std::f32::consts::TAU * 0.9 * t).sin() + 0.2 * (std::f32::consts::TAU * 3.7 * t + 1.0).sin());
            self.walk = 0.995 * self.walk + c.jitter_ns * ev.normal();
            *v = (wow + self.walk) * ns;
        }

        // トラックごとの媒体の欠陥: ドロップアウト (ライン → 区間とスペーシング) と目詰まり
        let mut drops: [Vec<Vec<Dropout>>; 2] = [vec![Vec::new(); CHANNEL_LINES], vec![Vec::new(); CHANNEL_LINES]];
        let mut clogged = [false; 2];
        for t in 0..2 {
            let mut r = Rng::derive(seed, index, u64::MAX - 1, t as u64);
            if self.clog_left[t] > 0.0 {
                self.clog_left[t] -= 1.0;
            } else if c.clog_rate > 0.0 && r.uniform() < c.clog_rate {
                self.clog_left[t] = r.exponential(c.clog_fields.max(1.0));
            }
            clogged[t] = self.clog_left[t] > 0.0;
            let count = poisson(&mut r, c.dropouts_per_field.max(0.0));
            for _ in 0..count {
                let mut line = (r.uniform() * CHANNEL_LINES as f32) as usize % CHANNEL_LINES;
                let mut start = (r.uniform() * TCI_LINE_SAMPLES as f32) as usize;
                let mut len = (r.exponential(c.dropout_us.max(0.1)) * 1e-6 * TCI_CLOCK_HZ) as usize + 4;
                // テープの浮き [m]: 浅いものは RF が弱まるだけ、深いものは消える
                let depth = (0.05 + 0.5 * r.uniform().powi(2)) * 1e-6;
                // 長いドロップアウトは次のラインへ続く
                while len > 0 && line < CHANNEL_LINES {
                    let end = (start + len).min(TCI_LINE_SAMPLES);
                    drops[t][line].push((start, end, depth));
                    len -= end - start;
                    start = 0;
                    line += 1;
                }
            }
        }

        FieldPlan { common, drops, clogged }
    }

    /// 決めた乱れで 1 フィールドを記録・再生して `out` に書く (並列)
    fn render(&self, plan: &FieldPlan, field: &TciField, seed: u64, index: u64, out: &mut TciField) {
        let c = self.cfg;
        let ns = TCI_CLOCK_HZ * 1e-9;
        let FieldPlan { common, drops, clogged } = plan;
        out.parity = field.parity;
        for t in out.tracks.iter_mut() {
            t.resize(CHANNEL_LINES * TCI_LINE_SAMPLES, 0.0);
        }
        // 2 トラックを同時に並列で回す (ライン群の数を増やして CPU の割り当ての偏りを減らす)
        let fm = &self.fm;
        let envs: Vec<Vec<Vec<(usize, usize)>>> = field
            .tracks
            .par_iter()
            .zip(out.tracks.par_iter_mut())
            .enumerate()
            .map(|(t, (src, dst))| {
                let (gain, offset) = (c.gain[t], c.offset[t]);
                let amp = if clogged[t] { 0.0 } else { c.rf_level[t].max(0.0) };
                let skew = if t == Track::Main as usize { c.skew_ns * ns } else { 0.0 };
                let drops = &drops[t];
                // 8 ラインずつ SIMD (FmChannel::process_lines_x8) で記録・再生する。端数は 1 ラインずつ
                const G: usize = LANES;
                dst.par_chunks_mut(G * TCI_LINE_SAMPLES)
                    .zip(src.par_chunks(G * TCI_LINE_SAMPLES))
                    .enumerate()
                    .flat_map_iter(|(g, (d, s))| {
                        let nl = s.len() / TCI_LINE_SAMPLES;
                        let l0 = g * G;
                        let mut rngs: Vec<Rng> =
                            (0..nl).map(|k| Rng::derive(seed, index, (l0 + k) as u64, t as u64)).collect();
                        let shifts: Vec<f32> = rngs
                            .iter_mut()
                            .enumerate()
                            .map(|(k, rng)| common[l0 + k] + skew + c.head_jitter_ns * ns * rng.normal())
                            .collect();
                        let mut tmp = vec![0f32; nl * TCI_LINE_SAMPLES];
                        if nl == G {
                            let mut r8: [Rng; G] = rngs.try_into().unwrap_or_else(|_| unreachable!());
                            let dr: [&[Dropout]; G] = std::array::from_fn(|k| drops[l0 + k].as_slice());
                            let (amp8, sp8) = ([amp; G], [0.0; G]);
                            fm.process_lines_x8(TCI_LINE_SAMPLES, s, &[], &[], &amp8, &sp8, &dr, &mut r8, &mut tmp);
                        } else {
                            for (k, rng) in rngs.iter_mut().enumerate() {
                                let r = k * TCI_LINE_SAMPLES..(k + 1) * TCI_LINE_SAMPLES;
                                fm.process_line(&s[r.clone()], &[], &[], amp, 0.0, &drops[l0 + k], rng, &mut tmp[r]);
                            }
                        }
                        let mut env = Vec::with_capacity(nl);
                        for (k, (dl, tl)) in
                            d.chunks_mut(TCI_LINE_SAMPLES).zip(tmp.chunks(TCI_LINE_SAMPLES)).enumerate()
                        {
                            fractional_shift(tl, dl, shifts[k], level::BLANK);
                            for v in dl.iter_mut() {
                                *v = gain * *v + offset;
                            }
                            env.push(envelope(amp, &drops[l0 + k], shifts[k]));
                        }
                        env
                    })
                    .collect()
            })
            .collect();
        for (t, env) in envs.into_iter().enumerate() {
            out.dropouts[t] = env;
        }
    }
}

/// 1 フィールドぶんの走行系・媒体の乱れ
struct FieldPlan {
    /// 両トラック共通の時間軸誤差 [サンプル] (ラインごと)
    common: Vec<f32>,
    /// トラックごと・ラインごとのドロップアウト
    drops: [Vec<Vec<Dropout>>; 2],
    clogged: [bool; 2],
}

/// エンベロープ検出: RF が [`ENVELOPE_THRESHOLD`] より弱い区間 (時間軸のずれも反映する)
fn envelope(amp: f32, drops: &[Dropout], shift: f32) -> Vec<(usize, usize)> {
    if amp < ENVELOPE_THRESHOLD {
        return vec![(0, TCI_LINE_SAMPLES)];
    }
    let k = std::f32::consts::TAU * CENTER_HZ / WRITING_SPEED;
    let sh = shift.round() as isize;
    let clip = |v: usize| (v as isize + sh).clamp(0, TCI_LINE_SAMPLES as isize) as usize;
    drops
        .iter()
        .filter(|&&(_, _, depth)| amp * (-k * depth).exp() < ENVELOPE_THRESHOLD)
        .map(|&(s, e, _)| (clip(s), clip(e)))
        .filter(|(s, e)| e > s)
        .collect()
}

fn poisson(r: &mut Rng, lambda: f32) -> usize {
    if lambda <= 0.0 {
        return 0;
    }
    let l = (-lambda).exp();
    let (mut k, mut p) = (0, 1.0f32);
    loop {
        p *= r.uniform();
        if p <= l || k > 1000 {
            return k;
        }
        k += 1;
    }
}
