//! 音声の劣化: テープの音声トラック → 再生機 → キャプチャ機器。
//!
//! 映像と違って信号そのもの (サンプル列) を順に処理する。ステレオのインターリーブ f32 を受け取る。
//!
//! リニア (ノーマル) トラック:
//!   (左右を別々のトラックとして) 録音レベル (磁気飽和) → 温かみの飽和 → 帯域制限 (低域カット・高域カット・ヘッドバンプ)
//!   → ワウフラッタ (変調遅延線によるピッチの揺れ) → ピンクのテープヒス (ゆっくり量が揺れる) → ドロップアウト (こもり・レベル低下)
//!   → 再生ヘッドの損失 (テープ速度・スペーシング・ギャップ。SP 用の再生 EQ で補いきれないぶん、[`rarvs_tape::tape::head`])
//! Hi-Fi トラック (FM 音声):
//!   プリエンファシス → 2:1 コンパンダ (圧縮) → FM 変調の偏移限界 (ソフトクリップ)
//!   → 1.3/1.7 MHz (NTSC)・1.4/1.8 MHz (PAL) の搬送波を和として生成 → キャリア低下・RF 雑音
//!   → I/Q 混合 → 低域通過 → 位相差検波 → 20 kHz へ間引き
//!   → ヘッド切替バズ (59.94 Hz の周期的な欠落とスパイク。トラッキングずれで悪化)
//!   → コンパンダ (伸長) → ディエンファシス
//! 周辺機器:
//!   電源ハム (グラウンドループ) → AGC (ポンピング) → ADC (サンプリング周波数・量子化) → モノラル化

use crate::digital_audio::{Adpcm, DigitalGlitch, DigitalSettings};
use crate::params::{AudioMode, AudioParams, HissColor, RfParams};
use crate::rf::{db_to_lin, flutter};

use rarvs_core::filter::{Biquad, Cascade};
use rarvs_core::rng::Rng;
use rarvs_core::timing::TvStandard;
use rarvs_magnetic_core::magnetic::MagneticTransfer;
use rarvs_magnetic_core::{MagneticMedia, MagneticModel};
use rarvs_tape::defects::{DefectConfig, DefectReader};
use rarvs_tape::tape::head::{Fir, design_fir, playback_loss, spacing_loss};
use std::f32::consts::TAU;

/// Hi-Fi FM 音声の搬送波の周波数の目安 [Hz] (テープのスペーシング損失の見積もりに使う)
const HIFI_CARRIER_HZ: f32 = 1.5e6;
const DELAY_LEN: usize = 1 << 15;
/// 再生ヘッドの損失の FIR の長さ
const HEAD_TAPS: usize = 255;
/// 再生 EQ が想定している音声ヘッドとテープの間隔 [m]
const NOMINAL_SPACING: f32 = 0.2e-6;
/// ブラウン雑音の積分器が折り返す周波数 [Hz] (直流のドリフトを抑える)
const BROWN_CORNER_HZ: f32 = 20.0;
/// Hi-Fi FM 音声のプリエンファシスの高域持ち上げ量 [dB]
const FM_EMPHASIS_DB: f32 = 12.0;
/// コンパンダの基準レベル (この振幅で圧縮・伸長の利得が 1)
const COMPAND_REF: f32 = 0.1;
/// FM 搬送波を実際に生成する内部 RF レートの目安 [Hz]。
/// 最高搬送波 1.8 MHz + 偏移 150 kHz + 音声側波帯 20 kHz の 2 倍 (Nyquist) を満たす
const RF_MIN_RATE: f32 = 4.2e6;
/// RF 雑音の基準。hiss_db を RF の雑音電力に変換し、復調後のヒス量を合わせる
const RF_NOISE_SCALE: f32 = 150.0;
/// 正弦波テーブルの分割数 (位相 1 周期)
const SINE_LEN: usize = 4096;

/// 位相 [周期] を正弦波テーブルから線形補間で読む
#[inline(always)]
fn sin_lut(table: &[f32], phase: f32) -> f32 {
    let p = phase - phase.floor();
    let x = p * SINE_LEN as f32;
    let i = x as usize;
    let f = x - i as f32;
    let a = table[i];
    let b = table[i + 1];
    a + (b - a) * f
}

fn sine_table() -> &'static [f32] {
    static TABLE: std::sync::LazyLock<[f32; SINE_LEN + 1]> = std::sync::LazyLock::new(|| {
        std::array::from_fn(|i| (TAU * i as f32 / SINE_LEN as f32).sin())
    });
    &TABLE[..]
}

/// ヒス雑音の生成器 (色ごとに状態を持つ)。`white` は平均 0・分散 1。
#[derive(Clone)]
struct Noise {
    color: HissColor,
    pink: [f32; 7],
    brown: f32,
    /// ブラウン雑音の積分器の係数
    brown_a: f32,
    brown_b: f32,
}

impl Noise {
    fn new(color: HissColor, fs: f32) -> Self {
        let a = (-std::f32::consts::TAU * BROWN_CORNER_HZ / fs).exp();
        Self {
            color,
            pink: [0.0; 7],
            brown: 0.0,
            brown_a: a,
            // 直流利得 1 のリーキー積分器
            brown_b: 1.0 - a,
        }
    }

    #[inline(always)]
    fn next(&mut self, white: f32) -> f32 {
        match self.color {
            HissColor::White => white,
            HissColor::Pink => pink_noise(&mut self.pink, white),
            HissColor::Brown => {
                self.brown = self.brown_a * self.brown + self.brown_b * white;
                self.brown
            }
        }
    }
}

/// FM 音声の記録・再生チェーン (左右で独立した状態)
#[derive(Clone, Copy)]
struct FmPath {
    pre: Biquad,
    de: Biquad,
    comp_env: f32,
    exp_env: f32,
}

impl FmPath {
    fn new(p: &AudioParams, fs: f32) -> Self {
        let tau = p.hifi_preemphasis_us.clamp(5.0, 500.0) * 1e-6;
        let fc = 1.0 / (std::f32::consts::TAU * tau);
        Self {
            pre: Biquad::high_shelf_at(fc, FM_EMPHASIS_DB, fs),
            de: Biquad::high_shelf_at(fc, -FM_EMPHASIS_DB, fs),
            comp_env: 0.0,
            exp_env: 0.0,
        }
    }

    /// 記録側: エンファシス → 2:1 圧縮 (基準レベルで利得 1)
    #[inline(always)]
    fn record(&mut self, x: f32, amount: f32, atk: f32, rel: f32) -> f32 {
        let x = self.pre.process(x);
        let lvl = x.abs();
        self.comp_env += (lvl - self.comp_env) * if lvl > self.comp_env { atk } else { rel };
        let full = (COMPAND_REF / self.comp_env.max(1e-6)).sqrt().clamp(0.05, 20.0);
        let g = 1.0 + amount * (full - 1.0);
        x * g
    }

    /// 再生側: 2:1 伸長 → ディエンファシス
    #[inline(always)]
    fn play(&mut self, x: f32, amount: f32, atk: f32, rel: f32) -> f32 {
        let lvl = x.abs();
        self.exp_env += (lvl - self.exp_env) * if lvl > self.exp_env { atk } else { rel };
        let full = (self.exp_env.max(1e-6) / COMPAND_REF).clamp(0.05, 20.0);
        let g = 1.0 + amount * (full - 1.0);
        self.de.process(x * g)
    }
}

/// 1 チャンネル分の直交復調器。搬送波を I/Q に落とし、位相差から瞬時周波数を出す
#[derive(Clone, Copy)]
struct QuadDemod {
    i_lp: Biquad,
    q_lp: Biquad,
    /// 復調出力の 20 kHz ローパス (4 次)。48 kHz への間引き前のアンチエイリアス
    d_lp: Cascade,
    /// 前の I/Q (位相差の計算用)
    i_prev: f32,
    q_prev: f32,
}

impl QuadDemod {
    fn new(fs_i: f32, audio_bw: f32) -> Self {
        Self {
            i_lp: Biquad::lowpass_at(220_000.0, 0.707, fs_i),
            q_lp: Biquad::lowpass_at(220_000.0, 0.707, fs_i),
            d_lp: Cascade::butter_lowpass_at(4, audio_bw, fs_i),
            i_prev: 0.0,
            q_prev: 0.0,
        }
    }
}

/// 実際の FM 搬送波を生成し、テープを経て直交復調する Hi-Fi 音声の RF 経路。
///
/// L/R の 2 本の搬送波 (VHS: NTSC 1.3/1.7 MHz、PAL 1.4/1.8 MHz) を和として記録し、
/// 同じ RF 信号に雑音を足してから各搬送波を I/Q 混合 → 低域通過 → 位相差検波する。
/// 復調出力を 48 kHz に間引き、コンパンダの伸長とディエンファシスへ渡す。
#[derive(Clone)]
struct FmCarrier {
    table: &'static [f32],
    ov: usize,
    /// 搬送波の位相 [周期] と 1 サンプルあたりの増分。
    /// f32 で累積すると長時間で変調側と復調側の位相がずれ、復調に低域の偽信号が出る
    mod_phase: [f64; 2],
    mod_step: [f64; 2],
    /// 偏移 1.0 あたりの位相増分 [周期/サンプル]
    dev_step: f64,
    /// 復調の局部発振器 (無変調の搬送波中心周波数)
    nco_phase: [f64; 2],
    nco_step: [f64; 2],
    demod: [QuadDemod; 2],
    /// 瞬時周波数から音声へ戻す倍率
    dev_scale: f32,
    /// RF 雑音の fs_i 依存 (連続時間の雑音密度一定にする)
    noise_factor: f32,
    /// 前の音声サンプル (変調前の補間用)
    prev: [f32; 2],
}

impl FmCarrier {
    fn new(p: &AudioParams, standard: TvStandard, fs: f32) -> Self {
        let ov = (RF_MIN_RATE / fs).ceil().max(4.0) as usize;
        let fs_i = fs * ov as f32;
        let (fl, fr) = match standard {
            TvStandard::Ntsc => (1.3e6, 1.7e6),
            TvStandard::Pal => (1.4e6, 1.8e6),
        };
        let dev = (p.hifi_deviation_khz * 1000.0).clamp(10_000.0, 300_000.0);
        let audio_bw = 20_000.0f32.min(fs * 0.45);
        Self {
            table: sine_table(),
            ov,
            mod_phase: [0.0; 2],
            mod_step: [f64::from(fl) / f64::from(fs_i), f64::from(fr) / f64::from(fs_i)],
            dev_step: f64::from(dev) / f64::from(fs_i),
            nco_phase: [0.0; 2],
            nco_step: [f64::from(fl) / f64::from(fs_i), f64::from(fr) / f64::from(fs_i)],
            demod: [QuadDemod::new(fs_i, audio_bw); 2],
            dev_scale: fs_i / (TAU * dev),
            noise_factor: (fs_i / RF_MIN_RATE).sqrt() * RF_NOISE_SCALE,
            prev: [0.0; 2],
        }
    }

    /// 1 音声フレーム分 (L/R) を FM 記録 → RF → 復調する。
    /// `amp` はキャリア振幅 (トラッキング・ドロップアウト)、`noise` は RF 雑音の rms。
    fn process_frame(
        &mut self,
        rng: &mut Rng,
        cur: [f32; 2],
        amp: f32,
        noise: f32,
    ) -> [f32; 2] {
        let table = self.table;
        let mut out = [0.0f32; 2];
        let inv_ov = 1.0 / self.ov as f32;
        for k in 1..=self.ov {
            let t = k as f32 * inv_ov;
            let a = self.prev[0] + (cur[0] - self.prev[0]) * t;
            let b = self.prev[1] + (cur[1] - self.prev[1]) * t;

            // 2 本の FM 搬送波を和として記録する (振幅 0.5 ずつ)
            let m0 = sin_lut(table, self.mod_phase[0] as f32);
            let m1 = sin_lut(table, self.mod_phase[1] as f32);
            self.mod_phase[0] += self.mod_step[0] + self.dev_step * f64::from(a);
            self.mod_phase[1] += self.mod_step[1] + self.dev_step * f64::from(b);
            self.mod_phase[0] -= self.mod_phase[0].floor();
            self.mod_phase[1] -= self.mod_phase[1].floor();

            // L/R は別トラック・別アジマスの回転ヘッドなので、それぞれの搬送波と
            // 独立な RF 雑音を検波する (相手搬送波の漏れは入れない)
            let n = [rng.normal() * noise, rng.normal() * noise];

            // 各搬送波を直交検波する
            for (c, o) in out.iter_mut().enumerate() {
                let d = &mut self.demod[c];
                let rf = if c == 0 { m0 } else { m1 } * 0.5 * amp + n[c];
                let ph = self.nco_phase[c] as f32;
                let s = sin_lut(table, ph);
                let co = sin_lut(table, ph + 0.25);
                self.nco_phase[c] += self.nco_step[c];
                self.nco_phase[c] -= self.nco_phase[c].floor();

                let i = d.i_lp.process(rf * co);
                let q = d.q_lp.process(-rf * s);
                let den = (i * i + q * q).max(1e-9);
                // I/Q の位相差 = 瞬時周波数。位相が進むと正になる向き
                let df = ((i * d.q_prev - q * d.i_prev) / den).clamp(-4.0, 4.0);
                d.i_prev = i;
                d.q_prev = q;
                *o = d.d_lp.process(df) * self.dev_scale;
            }
        }
        self.prev = cur;
        out
    }
}


/// FM の偏移限界を滑らかに超えさせる (0.8 以下は素通し、1.0 で頭打ち)
#[inline(always)]
fn fm_clip(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.8 {
        x
    } else {
        x.signum() * (0.8 + 0.2 * ((a - 0.8) / 0.2).tanh())
    }
}

/// リニアトラックの SP のテープ速度 [m/s]
fn sp_speed(standard: TvStandard) -> f32 {
    match standard {
        TvStandard::Ntsc => 33.35e-3,
        TvStandard::Pal => 23.39e-3,
    }
}

/// 再生ヘッドの損失のうち、SP 用の再生 EQ で補われないぶん (FIR)。補うべきものがなければ None。
/// 厚み損失は速度ごとに EQ の時定数で補われるので含めない (式 (13) の δ = 0)
fn head_loss_fir(p: &AudioParams, standard: TvStandard, fs: f32) -> Option<Fir> {
    let extra = p.head_spacing_um.max(0.0) * 1e-6;
    let ratio = p.tape_speed.clamp(0.05, 4.0);
    if extra <= 0.0 && (ratio - 1.0).abs() < 1e-4 {
        return None;
    }
    let v_ref = sp_speed(standard);
    let v = v_ref * ratio;
    let gap = p.head_gap_um.max(0.0) * 1e-6;
    let gain = |f: f32| {
        let eq = playback_loss(f, v_ref, NOMINAL_SPACING, gap, 0.0);
        playback_loss(f, v, NOMINAL_SPACING + extra, gap, 0.0) / eq.max(0.05)
    };
    Some(Fir::new(design_fir(HEAD_TAPS, fs, gain)))
}

fn db(v: f32) -> f32 {
    if v <= -89.9 {
        0.0
    } else {
        10f32.powf(v / 20.0)
    }
}

/// ヒス生成器の出力をヒス用フィルタ (低域カット・高域カット) に通した rms。
/// 色やカットオフを変えても `hiss_db` が同じ実効レベルになるよう正規化する。
fn noise_rms(color: HissColor, lp: Cascade, hp: Biquad, fs: f32) -> f32 {
    let (mut lp, mut hp) = (lp, hp);
    let mut n = Noise::new(color, fs);
    let mut rng = Rng::new(0x4853_5349_5353);
    let total = fs as usize;
    let skip = (fs * 0.1) as usize;
    let mut acc = 0.0f64;
    for i in 0..total {
        let v = hp.process(lp.process(n.next(rng.normal())));
        if i >= skip {
            acc += f64::from(v) * f64::from(v);
        }
    }
    ((acc / (total - skip).max(1) as f64).sqrt() as f32).max(1e-6)
}

#[derive(Clone)]
struct Channel {
    band: Cascade,
    bump: Biquad,
    hiss_lp: Cascade,
    /// ヒスの低域を落とす (再生アンプの低域カット。ピンク雑音は低域にエネルギーが多い)
    hiss_hp: Biquad,
    delay: Vec<f32>,
    /// ドロップアウト中のこもり (1 次 LPF の状態)
    dull: f32,
    adc_pre: Cascade,
    adc_post: Cascade,
    held: f32,
    /// 再生ヘッドの損失 (リニアトラックで速度・スペーシングが SP 標準と違うとき)
    head: Option<Fir>,
    /// ヒス雑音 (色ごとの生成器)
    noise: Noise,
    /// ヒスの量をゆっくり揺らす包絡線
    hiss_am: f32,
    /// 温かみの飽和で出た直流を落とす 1 次 HPF の状態
    dc: f32,
}

pub struct AudioProcessor {
    p: AudioParams,
    /// リニアトラックの磁性体の伝達特性 (フルスケール = 1 の尺度)
    mag: MagneticTransfer,
    fs: f32,
    /// 映像のフィールド周波数 [Hz] (Hi-Fi のヘッド切替の周期)
    field_rate: f32,
    rng: Rng,
    ch: [Channel; 2],
    t: u64,
    write: usize,
    base_delay: f32,
    /// 再生ヘッドの損失の FIR の遅れ [サンプル]
    head_delay: f32,
    wow_amp: f32,
    flutter_amp: [f32; 3],
    flutter_phase: [f32; 3],
    wow_phase: f32,
    buzz: f32,
    /// 次のヘッド切替までのサンプル数
    switch_left: f32,
    glitch_left: u32,
    glitch_sign: f32,
    /// ドロップアウト: (残りサンプル, 全長, 深さ)
    dropout: (u32, u32, f32),
    agc_env: f32,
    agc_gain: f32,
    hold_phase: f32,
    /// ヒス生成器の出力をヒス用フィルタに通した rms (hiss_db をこの rms にそろえる)
    hiss_rms: f32,
    /// Hi-Fi の左右の FM チェーン (エンファシス・コンパンダ)
    fm: [FmPath; 2],
    /// 実際の FM 搬送波を生成・復調する RF 経路
    radio: FmCarrier,
    /// トラッキングずれで下がったキャリアの振幅 (0..1)
    carrier: f32,
    /// ドロップアウト開始時のクリック (減衰する)
    drop_click: f32,
    /// デジタル音声 (mode = Digital) の誤り。あるときはアナログの処理を通さない
    digital: Option<DigitalGlitch>,
    /// デジタル音声の ADPCM (左右別の予測器)
    adpcm: [Adpcm; 2],
    /// 映像と共有するテープの欠陥 (`video_sync` が有効で映像との結びつきがあるとき)
    shared: Option<Shared>,
    /// 放送受信 (テープの前) のノイズ: 録音される。RF 接続 (テープの後) のノイズ: 再生の出口に乗る
    rf_before: Option<RfNoise>,
    rf_after: Option<RfNoise>,
}

/// 放送の FM 音声 (NTSC 4.5 MHz ±25 kHz・PAL ±50 kHz) の検波後に乗る受信ノイズ。
///
/// 映像のスノーと同じ受信機入口の雑音なので、映像と同じ式で実効スノー量
/// (`snow_ire` ÷ 受信レベル。AGC 有効時はフラッターも含む) を求める。
/// 映像の C/N (同期先端 140 IRE に対するスノー rms) から、音声搬送波の C/N を
/// 帯域幅比 (映像 4.2 MHz / 音声 15 kHz) と音声搬送波の低さ (−13 dB) で換算し、
/// FM の S/N = 1.5 β² · C/N (全偏移の正弦波) で出力ノイズの rms を決める。
/// ノイズは三角雑音 (周波数に比例して増える) をディエンファシスしたもの。
/// IF の C/N が閾値 (約 10 dB) を割るとクリックが出る
struct RfNoise {
    p: RfParams,
    /// 映像の時刻に合わせる起点 [秒]
    start: f64,
    /// 音声の FM 偏移 [kHz] とディエンファシスの時定数
    beta: f32,
    deemph_a: f32,
    /// 整形した単位ノイズの rms の逆数
    norm: f32,
    /// 現在の出力ノイズ rms (満振幅 = 1) とクリックの頻度 [回/サンプル]
    sigma: f32,
    click_p: f32,
    prev: [f32; 3],
    lp: [f32; 3],
    /// クリックの尾 (ディエンファシスで減衰する)
    click: f32,
    click_decay: f32,
}

impl RfNoise {
    fn new(p: RfParams, standard: TvStandard, fs: f32, start: f64) -> Self {
        let (dev_khz, tau) = match standard {
            TvStandard::Ntsc => (25.0, 75e-6),
            TvStandard::Pal => (50.0, 50e-6),
        };
        let mut s = Self {
            p,
            start,
            beta: dev_khz / 15.0,
            deemph_a: 1.0 - (-1.0 / (tau * fs)).exp(),
            norm: 1.0,
            sigma: 0.0,
            click_p: 0.0,
            prev: [0.0; 3],
            lp: [0.0; 3],
            click: 0.0,
            click_decay: (-1.0 / (tau * fs)).exp(),
        };
        // 整形後のノイズの rms を測って正規化する (クリックなし)
        let mut rng = Rng::new(0x5EED);
        let n = 20000;
        let mut acc = 0.0;
        for i in 0..n {
            let v = s.shape(rng.normal(), 0);
            if i > 2000 {
                acc += v * v;
            }
        }
        s.norm = 1.0 / (acc / (n - 2000) as f32).sqrt().max(1e-6);
        s.prev = [0.0; 3];
        s.lp = [0.0; 3];
        s
    }

    /// 白色雑音 → 微分 (三角雑音) → ディエンファシス
    #[inline]
    fn shape(&mut self, white: f32, k: usize) -> f32 {
        let d = white - self.prev[k];
        self.prev[k] = white;
        self.lp[k] += (d - self.lp[k]) * self.deemph_a;
        self.lp[k]
    }

    /// 時刻 t [秒] の受信状態から、ノイズの大きさとクリックの頻度を更新する
    fn update(&mut self, t: f64, fs: f32) {
        let p = &self.p;
        // 映像と同じ: AGC が有効なら受信レベルで、雑音・妨害が相対的に増減する
        let lv = if p.agc_enabled { db_to_lin(p.signal_db + flutter(p, self.start + t)) } else { 1.0 };
        let snow = (p.snow_ire / lv).max(1e-4);
        let cnr_b = (140.0 / snow).powi(2) * 14.0;
        let snr_out = 1.5 * self.beta * self.beta * cnr_b;
        self.sigma = (0.707 / snr_out.sqrt()).min(0.7);
        // IF (約 80 kHz) の C/N。閾値を割るとゼロ交差のクリックが出る
        let cnr_if = cnr_b * (15.0 / 80.0);
        self.click_p = 3000.0 * (-cnr_if).exp() / fs;
    }

    /// 3 つのノイズ (主チャンネル・左右の差) とクリックからステレオのノイズを作る
    fn frame(&mut self, rng: &mut Rng) -> [f32; 2] {
        if self.sigma <= 0.0 {
            return [0.0; 2];
        }
        if rng.uniform() < self.click_p {
            // 検波器の出力に現れる 2π のとび。ディエンファシスを通って尾を引く
            self.click += (if rng.uniform() < 0.5 { -1.0 } else { 1.0 }) * (0.3 + 0.5 * rng.uniform());
        }
        self.click *= self.click_decay;
        let m = self.shape(rng.normal(), 0) * self.norm;
        let l = self.shape(rng.normal(), 1) * self.norm;
        let r = self.shape(rng.normal(), 2) * self.norm;
        // 主チャンネルのノイズが左右に共通で、ステレオ副チャンネルのぶんが独立
        [
            self.sigma * (0.8 * m + 0.6 * l) + self.click,
            self.sigma * (0.8 * m + 0.6 * r) + self.click,
        ]
    }
}

/// 映像と共有する欠陥を読むための状態
struct Shared {
    link: VideoLink,
    reader: DefectReader,
    /// 固定ヘッドのテープ走行速度 [m/s]
    tape_v: f32,
    /// 前のサンプルのフィールド内の位置 (ヘッド切替の通過の検出)
    prev_phase: f32,
    /// 映像のワウの位相 [rad] ではなく時刻から直接求めるための共通の遅延振幅 [サンプル]
    wow_amp: f32,
    /// 前のサンプルがドロップアウトの中だったか (傷に入った瞬間のクリックの検出)
    prev_drop: bool,
}

/// 音声処理が映像側から受け取る周辺条件。
///
/// `AudioParams` は音声トラック自身の設定だけを持ち、テレビ方式・テープの磁性体モデル・
/// シード・トラッキングずれは映像パイプラインの設定から渡す。
#[derive(Clone, Copy, Debug)]
pub struct AudioEnvironment {
    /// 映像のテレビ方式 (テープ速度とヘッド損失の基準)
    pub standard: TvStandard,
    /// 映像のフィールド周波数 [Hz] (Hi-Fi のヘッド切替の周期)
    pub field_rate: f32,
    /// 乱数シード
    pub seed: u64,
    /// トラッキングずれ (0..1)。Hi-Fi のヘッド切替バズが増える
    pub tracking_error: f32,
    pub magnetic_model: MagneticModel,
    pub magnetic_media: MagneticMedia,
    /// 同じテープに記録された映像との結びつき。`None` なら音声だけで独立に劣化させる
    pub video: Option<VideoLink>,
    /// RF (放送受信・RF 接続) の設定。有効なら、受信レベルに連動した FM 音声のノイズを足す
    pub rf: Option<RfParams>,
}

/// 映像と音声が同じテープの同じ欠陥を共有するための、映像側の情報。
///
/// 映像も音声も同じテープに記録されているので、トラッキングずれ・しわ・ドロップアウトは
/// 同じ時刻に両方へ効く。欠陥のタイムラインは映像の `TapeSim` と同じ設定・同じシードから
/// 再生するので、映像でノイズバーが通る瞬間に Hi-Fi 音声のキャリアも落ちる。
/// 音声のサンプル 0 は映像のフィールド `start_field` の頭に合わせる
#[derive(Clone, Copy, Debug)]
pub struct VideoLink {
    /// 欠陥タイムラインの設定 (映像のテープ設定と同じ値)
    pub defects: DefectConfig,
    /// 映像の時間軸のワウ (走行系の速度むら) の振幅 [秒] と周波数 [Hz]。
    /// キャプスタンの速度むらなので、映像の水平ずれと音のピッチ揺れは同じ波形になる
    pub wow_s: f32,
    pub wow_hz: f32,
    /// ヘッド切替がフィールド内のどこで起きるか (0..1)。Hi-Fi のヘッド切替バズはここに合わせる
    pub head_switch_frac: f32,
    /// 音声のサンプル 0 に対応する映像のフィールド番号
    pub start_field: u64,
    /// 回転ヘッドの書き込み速度 [m/s] (固定ヘッドの傷の通過時間の見積もりに使う)
    pub head_speed_mps: f32,
}

impl Default for AudioEnvironment {
    fn default() -> Self {
        Self {
            standard: TvStandard::Ntsc,
            field_rate: 60_000.0 / 1001.0,
            seed: 0,
            tracking_error: 0.0,
            magnetic_model: MagneticModel::Tanh,
            magnetic_media: MagneticMedia::Cobalt,
            video: None,
            rf: None,
        }
    }
}

fn rf_noise(env: &AudioEnvironment, p: &AudioParams, fs: f32, before: bool) -> Option<RfNoise> {
    let rf = env.rf.filter(|_| p.rf_sync)?;
    let on = if before {
        // デジタル音声はテープの前に放送を受信する経路がない
        rf.placement.before_tape() && p.mode != AudioMode::Digital
    } else {
        rf.placement.after_tape()
    };
    let start = env.video.map_or(0.0, |v| v.start_field as f64 / v.defects.field_rate as f64);
    on.then(|| RfNoise::new(rf, env.standard, fs, start))
}

impl AudioProcessor {
    pub fn new(params: &AudioParams, env: &AudioEnvironment, sample_rate: u32) -> Self {
        let p = params.clone();
        let fs = sample_rate as f32;
        let field_rate = env.field_rate;
        let linear = p.mode == AudioMode::Linear;
        let band = if linear {
            let lo = Cascade::butter_highpass_at(2, p.low_cut_hz.max(5.0), fs);
            let hi = Cascade::butter_lowpass_at(4, p.high_cut_hz.max(200.0), fs);
            // 2 つの縦続を 1 つにまとめる (2 + 4 次 = 3 セクション)
            let mut v = Vec::new();
            v.extend(sections(&lo));
            v.extend(sections(&hi));
            Cascade::new(&v)
        } else {
            Cascade::new(&[
                Biquad::highpass_at(15.0, 0.707, fs),
                Biquad::lowpass_at(20000.0, 0.707, fs),
            ])
        };
        // ヘッドバンプ: 固定ヘッドの低域のうねり
        let bump = if linear {
            Biquad::peaking_at(p.low_cut_hz.max(5.0) * 1.6, 1.2, 3.0, fs)
        } else {
            Biquad::IDENTITY
        };
        let hiss_lp =
            Cascade::butter_lowpass_at(2, if linear { p.high_cut_hz * 1.2 } else { 18000.0 }, fs);
        let hiss_hp = Biquad::highpass_at(
            if linear { p.low_cut_hz.max(20.0) } else { 15.0 },
            0.707,
            fs,
        );
        let sr = p.sample_rate_hz.clamp(2000.0, fs);
        let adc_pre = Cascade::butter_lowpass_at(2, 0.45 * sr, fs);
        let adc_post = Cascade::butter_lowpass_at(4, 0.45 * sr, fs);
        let chan = Channel {
            band,
            bump,
            hiss_lp,
            hiss_hp,
            delay: vec![0.0; DELAY_LEN],
            dull: 0.0,
            adc_pre,
            adc_post,
            held: 0.0,
            head: if linear {
                head_loss_fir(&p, env.standard, fs)
            } else {
                None
            },
            noise: Noise::new(p.hiss_color, fs),
            hiss_am: 0.0,
            dc: 0.0,
        };
        let head_delay = chan.head.as_ref().map_or(0, Fir::delay) as f32;
        let hiss_rms = if linear {
            noise_rms(p.hiss_color, hiss_lp, hiss_hp, fs)
        } else {
            1.0
        };
        let fm = [FmPath::new(&p, fs); 2];
        let radio = FmCarrier::new(&p, env.standard, fs);
        // 映像と共有する欠陥があれば、トラッキングずれは時々刻々の RF レベルとして読む
        // (静的なキャリア低下は使わない)。デジタル音声は別の誤りモデルなので共有しない
        let shared = match env.video {
            Some(link) if p.video_sync && p.mode != AudioMode::Digital => {
                let tape_v = sp_speed(env.standard) * p.tape_speed.clamp(0.05, 4.0);
                let stretch = if linear { link.head_speed_mps / tape_v } else { 1.0 };
                Some(Shared {
                    link,
                    reader: DefectReader::new(link.defects, env.seed, link.start_field, stretch),
                    tape_v,
                    prev_phase: 0.0,
                    wow_amp: link.wow_s * fs,
                    prev_drop: false,
                })
            }
            _ => None,
        };
        let carrier = if shared.is_some() {
            1.0
        } else {
            (1.0 - 0.85 * env.tracking_error.clamp(0.0, 1.0)).clamp(0.05, 1.0)
        };

        // ワウ (≒0.6 Hz) とフラッタ (キャプスタン・ピンチローラ由来の数 Hz〜十数 Hz) の遅延振幅
        // 速度偏差 pct [%] の正弦波 → 遅延振幅 A = pct / 100 / (2π f)
        let speed_scale = if linear { 1.0 } else { 0.35 };
        let wow_amp = p.wow_pct.max(0.0) / 100.0 * speed_scale / (TAU * 0.6) * fs;
        let fl_f = [6.3f32, 9.7, 13.1];
        let fl_w = [0.6f32, 0.3, 0.1];
        let fl_amp = std::array::from_fn(|i| {
            p.flutter_pct.max(0.0) / 100.0 * speed_scale * fl_w[i] / (TAU * fl_f[i]) * fs
        });
        let shared_wow = shared.as_ref().map_or(0.0, |s| s.wow_amp.abs());
        let base_delay = (wow_amp + shared_wow + fl_amp.iter().sum::<f32>()) * 1.5 + 0.002 * fs;
        let mut rng = Rng::new(env.seed ^ 0xA0D10);
        let flutter_phase = std::array::from_fn(|_| rng.uniform() * TAU);

        let buzz = if linear {
            0.0
        } else {
            p.hifi_buzz.max(0.0) + 1.5 * env.tracking_error.clamp(0.0, 1.0)
        };

        Self {
            fs,
            field_rate,
            rng,
            ch: [chan.clone(), chan],
            t: 0,
            write: 0,
            base_delay,
            head_delay,
            wow_amp,
            flutter_amp: fl_amp,
            flutter_phase,
            wow_phase: 0.0,
            buzz,
            switch_left: fs / field_rate,
            glitch_left: 0,
            glitch_sign: 1.0,
            dropout: (0, 1, 0.0),
            agc_env: 0.1,
            agc_gain: 1.0,
            hold_phase: 1.0,
            hiss_rms,
            fm,
            radio,
            carrier,
            drop_click: 0.0,
            adpcm: [Adpcm::default(); 2],
            digital: (p.mode == AudioMode::Digital).then(|| {
                DigitalGlitch::new(
                    DigitalSettings {
                        error_rate: p.digital_error_rate,
                        burst_ms: p.digital_burst_ms,
                        frame_ms: p.digital_frame_ms,
                        mute: p.digital_mute,
                        repeat: p.digital_repeat,
                        noise: p.digital_noise,
                    },
                    sample_rate,
                    env.seed,
                )
            }),
            mag: MagneticTransfer::audio(env.magnetic_model, env.magnetic_media, p.bias_level),
            rf_before: rf_noise(env, &p, fs, true),
            rf_after: rf_noise(env, &p, fs, false),
            shared,
            p,
        }
    }

    /// ワウフラッタの遅延線による遅れ [サンプル]。書き出し時に頭を詰めるのに使う
    pub fn latency(&self) -> usize {
        if self.digital.is_some() {
            return 0;
        }
        (self.base_delay + self.head_delay).round() as usize
    }

    /// デジタル音声の入口: ADC (サンプリング周波数・量子化) → ADPCM。
    /// 標本化した時刻ごとに量子化と ADPCM を通し、次の標本まで保持する
    fn adc_digital(&mut self, buf: &mut [f32]) {
        let p = &self.p;
        let fs = self.fs;
        let sr = p.sample_rate_hz.clamp(2000.0, fs);
        let resample = sr < fs * 0.99;
        let quantize = p.bits < 24;
        let levels = 2f32.powi(p.bits.clamp(2, 24) as i32 - 1);
        let gain = db(p.drive_db);
        let agc = p.agc.clamp(0.0, 1.0);
        let (atk, rel) = (
            1.0 - (-1.0 / (0.005 * fs)).exp(),
            1.0 - (-1.0 / (0.4 * fs)).exp(),
        );
        let adpcm_bits = p.digital_adpcm_bits.clamp(3, 4);
        if !resample && !quantize && !p.digital_adpcm && agc <= 0.0 && (gain - 1.0).abs() < 1e-4 {
            return;
        }
        for frame in buf.chunks_exact_mut(2) {
            // 録音レベル: デジタルはフルスケールを超えるとそのまま頭が潰れる
            let mut x = [(frame[0] * gain).clamp(-1.0, 1.0), (frame[1] * gain).clamp(-1.0, 1.0)];
            if agc > 0.0 {
                let lvl = 0.5 * (x[0].abs() + x[1].abs());
                self.agc_env += (lvl - self.agc_env) * if lvl > self.agc_env { atk } else { rel };
                let want = (0.25 / self.agc_env.max(1e-4)).clamp(0.3, 10.0).powf(agc);
                self.agc_gain += (want - self.agc_gain) * (1.0 / (0.05 * fs));
                x = [(x[0] * self.agc_gain).clamp(-1.0, 1.0), (x[1] * self.agc_gain).clamp(-1.0, 1.0)];
            }
            frame.copy_from_slice(&x);
            self.hold_phase += sr / fs;
            let take = !resample || self.hold_phase >= 1.0;
            if take && resample {
                self.hold_phase -= 1.0;
            }
            for (c, o) in frame.iter_mut().enumerate() {
                let ch = &mut self.ch[c];
                let mut v = if resample { ch.adc_pre.process(*o) } else { *o };
                if take {
                    if quantize {
                        v = (v.clamp(-1.0, 1.0) * levels).round() / levels;
                    }
                    if p.digital_adpcm {
                        v = self.adpcm[c].process(v, adpcm_bits);
                    }
                    ch.held = v;
                }
                *o = if resample { ch.adc_post.process(ch.held) } else { ch.held };
            }
        }
    }

    /// インターリーブのステレオ f32 (−1..1) をその場で処理する
    pub fn process(&mut self, buf: &mut [f32]) {
        if self.digital.is_some() {
            self.adc_digital(buf);
            if let Some(d) = self.digital.as_mut() {
                d.process(buf);
            }
            // デジタル音声でも、RF 接続 (デッキ → テレビ) のノイズは出口に乗る
            if self.rf_after.is_some() {
                let fs = self.fs;
                for frame in buf.chunks_exact_mut(2) {
                    let t = self.t as f64 / fs as f64;
                    if self.t & 31 == 0 {
                        if let Some(n) = self.rf_after.as_mut() {
                            n.update(t, fs);
                        }
                    }
                    self.t += 1;
                    if let Some(n) = self.rf_after.as_mut() {
                        let v = n.frame(&mut self.rng);
                        frame[0] += v[0];
                        frame[1] += v[1];
                    }
                }
            }
            if self.p.mono {
                for f in buf.chunks_exact_mut(2) {
                    let m = 0.5 * (f[0] + f[1]);
                    f[0] = m;
                    f[1] = m;
                }
            }
            return;
        }
        let p = &self.p;
        let fs = self.fs;
        let linear = p.mode == AudioMode::Linear;
        let drive = 0.5 * db(p.drive_db).max(1e-3);
        let mag = self.mag.clone();
        let drive_norm = 1.0 / mag.transfer(drive).max(1e-3);
        let hiss = if linear {
            db(p.hiss_db)
        } else {
            // FM は復調前の RF 雑音。コンパンダを切ったときの出力ヒス rms にほぼ一致する
            db(p.hifi_rf_noise_db)
        };
        // ヒス生成器の実測 rms と hiss_db をそろえる (色・カットオフを変えても同じ実効レベル)
        let hiss_norm = if linear { hiss / self.hiss_rms } else { 0.0 };
        // FM の RF 雑音 rms (連続時間の雑音密度が内部レートに依存しないよう補正)
        let rf_noise = if linear {
            0.0
        } else {
            hiss * self.radio.noise_factor
        };
        // FM 音声のコンパンダ・偏移限界
        let fm_amount = p.hifi_compand.clamp(0.0, 1.0);
        let fm_atk = 1.0 - (-1.0 / (0.005 * fs)).exp();
        let fm_rel = 1.0 - (-1.0 / (0.03 * fs)).exp();
        let fm_gain = db(p.drive_db);
        let fm_limit = (p.hifi_deviation_khz / 150.0).clamp(0.25, 4.0);
        let click_decay = (-1.0 / (0.002 * fs)).exp();

        // テープの温かみ: 非対称な飽和で偶数・奇数倍音を足す
        // (ChowTapeModel などの saturation と同じ考え方。小信号の利得は 1 のまま)
        let warmth = p.warmth.clamp(0.0, 1.0);
        let warm_drive = 1.0 + 2.5 * warmth;
        let warm_bias = 0.25 * warmth;
        let warm_bias_tanh = warm_bias.tanh();
        let warm_norm = warm_drive * (1.0 - warm_bias_tanh * warm_bias_tanh);
        // 温かみの飽和で出る直流を落とす 1 次 HPF (15 Hz)
        let dc_k = 1.0 - (-TAU * 15.0 / fs).exp();
        // ヒスの量を揺らす包絡線 (≈0.25 Hz)。機械的な一定音にしない
        let am_k = 1.0 - (-TAU * 0.25 / fs).exp();
        let hum = db(p.hum_db);
        let agc = p.agc.clamp(0.0, 1.0);
        let (atk, rel) = (
            1.0 - (-1.0 / (0.005 * fs)).exp(),
            1.0 - (-1.0 / (0.4 * fs)).exp(),
        );
        let sr = p.sample_rate_hz.clamp(2000.0, fs);
        let resample = sr < fs * 0.99;
        let levels = 2f32.powi(p.bits.clamp(2, 24) as i32 - 1);
        let quantize = p.bits < 24;
        // 映像と共有する欠陥があるときは、音声だけの乱数のドロップアウトは使わない
        let dropout_prob = if self.shared.is_some() { 0.0 } else { p.dropout_rate.max(0.0) / fs };
        let field_period = fs / self.field_rate;
        let glitch_len = (0.0006 * fs) as u32;

        for frame in buf.chunks_exact_mut(2) {
            let t = self.t as f32 / fs;
            let t_exact = self.t as f64 / fs as f64;
            self.t += 1;

            // ---- 入力・録音 ----
            // リニアトラックも左右を別々のトラックとして扱う (ステレオ。
            // モノラルにまとめるときは最後の `p.mono` で行う)
            // 放送受信のノイズは録音される (テープの経路を通る)
            if self.t & 31 == 1 {
                if let Some(n) = self.rf_before.as_mut() {
                    n.update(t_exact, fs);
                }
                if let Some(n) = self.rf_after.as_mut() {
                    n.update(t_exact, fs);
                }
            }
            if let Some(n) = self.rf_before.as_mut() {
                let v = n.frame(&mut self.rng);
                frame[0] += v[0];
                frame[1] += v[1];
            }
            let (mut l, mut r) = (frame[0], frame[1]);
            if linear {
                l = mag.transfer(l * drive) * drive_norm;
                r = mag.transfer(r * drive) * drive_norm;
            }

            // ---- テープ速度の揺れ (遅延変調) ----
            self.wow_phase += TAU * (0.6 + 0.15 * (t * 0.13).sin()) / fs;
            let mut d = self.base_delay + self.wow_amp * self.wow_phase.sin();
            for k in 0..3 {
                let f = [6.3f32, 9.7, 13.1][k];
                d += self.flutter_amp[k] * (TAU * f * t + self.flutter_phase[k]).sin();
            }
            // 映像と共有する走行系の速度むら: 映像の水平ずれ (wow_samples) と同じ時刻・同じ波形
            let mut tape = None;
            if let Some(sh) = self.shared.as_mut() {
                let st = sh.reader.at(t_exact, 1.0 / fs as f64);
                if sh.wow_amp != 0.0 {
                    let tv = sh.link.start_field as f64 / sh.link.defects.field_rate as f64 + t_exact;
                    d += sh.wow_amp * (std::f64::consts::TAU * sh.link.wow_hz as f64 * tv).sin() as f32;
                }
                tape = Some(st);
            }
            let w = self.write;
            self.write = (w + 1) & (DELAY_LEN - 1);

            // ---- ドロップアウト ----
            if self.dropout.0 == 0 && self.rng.uniform() < dropout_prob {
                let len = if linear {
                    self.rng.exponential(0.08)
                } else {
                    self.rng.exponential(0.006)
                };
                let n = ((len + 0.005) * fs) as u32;
                self.dropout = (n, n, 0.3 + 0.6 * self.rng.uniform());
                // FM はキャリアが切れる瞬間にクリックが出る
                if !linear {
                    self.drop_click = 0.8 + 0.4 * self.rng.uniform();
                }
            }
            let mut do_gain = 1.0;
            let mut do_dull = 0.0;
            if self.dropout.0 > 0 {
                let (left, total, depth) = self.dropout;
                let x = 1.0 - left as f32 / total as f32;
                let env = (std::f32::consts::PI * x).sin();
                if linear {
                    do_gain = 1.0 - depth * env;
                    do_dull = env * depth;
                } else {
                    do_gain = 1.0 - env.min(1.0) * depth.max(0.8);
                }
                self.dropout.0 -= 1;
            }
            // 共有のドロップアウト・しわ: テープとヘッドの間隔 d が広がると、波長の短い (周波数の高い) 信号から
            // 先に e^{-2π f d / v} で落ちる。リニアは固定ヘッドで、テープ表面の傷 (しわ・ドロップアウト) だけを受ける。
            // Hi-Fi は映像と同じ回転ヘッドなので、トラッキングずれ・目詰まりも含めた搬送波の低下になる
            let mut dull_a = 1.0 - 0.95 * do_dull;
            let mut shared_carrier = 1.0;
            if let (Some(st), Some(sh)) = (tape, self.shared.as_mut()) {
                let in_drop = st.dropout > 0.0 || st.tape_dropout > 0.0;
                if linear {
                    let spacing = st.tape_spacing + st.tape_dropout;
                    if spacing > 0.0 {
                        do_gain = spacing_loss(1000.0, sh.tape_v, spacing);
                        // 振幅が 1/√2 になる周波数 f = ln√2 · v / (2π d) を 1 次ローパスの折れ点にする
                        let fc = 0.0552 * sh.tape_v / spacing;
                        dull_a = (1.0 - (-TAU * fc / fs).exp()).clamp(0.02, 1.0);
                    }
                } else {
                    let spacing = st.spacing + st.dropout;
                    shared_carrier =
                        (st.track * spacing_loss(HIFI_CARRIER_HZ, sh.link.head_speed_mps, spacing)).clamp(0.0, 1.0);
                    // FM はキャリアが切れる瞬間にクリックが出る
                    if st.dropout > 0.0 && !sh.prev_drop && shared_carrier < 0.5 {
                        self.drop_click = 0.8 + 0.4 * self.rng.uniform();
                    }
                }
                sh.prev_drop = in_drop;
            }
            self.drop_click *= click_decay;

            // ---- Hi-Fi ヘッド切替 ----
            let mut glitch = 0.0;
            let mut glitch_mute = 1.0;
            if !linear && self.buzz > 0.0 {
                let switched = if let Some(sh) = self.shared.as_mut() {
                    // 映像のヘッド切替と同じ位置 (フィールドの下端近く) で起こす
                    let pos = t_exact * sh.link.defects.field_rate as f64;
                    let phase = (pos - pos.floor()) as f32;
                    let hit = sh.prev_phase < sh.link.head_switch_frac && phase >= sh.link.head_switch_frac;
                    sh.prev_phase = phase;
                    hit
                } else {
                    self.switch_left -= 1.0;
                    if self.switch_left <= 0.0 {
                        self.switch_left += field_period;
                        true
                    } else {
                        false
                    }
                };
                if switched {
                    self.glitch_left = glitch_len;
                    self.glitch_sign = -self.glitch_sign;
                }
                if self.glitch_left > 0 {
                    let x = self.glitch_left as f32 / glitch_len.max(1) as f32;
                    glitch = self.glitch_sign * self.buzz * 0.04 * x * x;
                    glitch_mute = 1.0 - (self.buzz * 0.6).min(0.95) * x;
                    self.glitch_left -= 1;
                }
            }

            // Hi-Fi のキャリアはドロップアウトとトラッキングずれで弱る。
            // FM 復調はキャリアが弱いほどノイズが増える (しきい値効果)
            let carrier = if linear { 1.0 } else { self.carrier * do_gain * shared_carrier };

            let hum_v = if hum > 0.0 {
                let ph = TAU * p.hum_hz * t;
                hum * (ph.sin()
                    + 0.5 * (2.0 * ph).sin()
                    + 0.3 * (3.0 * ph).sin()
                    + 0.15 * (5.0 * ph).sin())
            } else {
                0.0
            };

            let mut out = [l, r];
            if linear {
                for (c, o) in out.iter_mut().enumerate() {
                    let ch = &mut self.ch[c];
                    // 帯域制限は記録時 (遅延線の前)
                    let mut x = ch.bump.process(ch.band.process(*o));
                    // 温かみ: 非対称な飽和で偶数・奇数倍音を足し、直流を落とす
                    if warmth > 0.0 {
                        let sat = (x * warm_drive + warm_bias).tanh() - warm_bias_tanh;
                        ch.dc += (sat - ch.dc) * dc_k;
                        x = (sat - ch.dc) / warm_norm;
                    }
                    ch.delay[w] = x;
                    let mut y = read_hermite(&ch.delay, w, d);
                    // ドロップアウトでヘッドとテープが離れると高域が抜ける
                    ch.dull += (y - ch.dull) * dull_a;
                    y = ch.dull * do_gain * glitch_mute + glitch;
                    if hiss > 0.0 {
                        // テープヒス: 選んだ色の雑音に帯域制限を掛け、量をゆっくり揺らす
                        let white = self.rng.normal();
                        ch.hiss_am += (white - ch.hiss_am) * am_k;
                        let am = 1.0 + 0.3 * (ch.hiss_am * 40.0).clamp(-1.0, 1.0);
                        let n = ch.noise.next(white);
                        y += ch.hiss_hp.process(ch.hiss_lp.process(n)) * hiss_norm * am;
                    }
                    // 再生ヘッド: テープから出る信号 (ヒスを含む) が速度・スペーシング・ギャップで削られる
                    if let Some(head) = ch.head.as_mut() {
                        y = head.process(y);
                    }
                    y += hum_v;
                    *o = y;
                }
            } else {
                // Hi-Fi FM: 記録 (帯域制限 → エンファシス → 圧縮 → 偏移限界) → RF 変調
                let mut rec = [0.0f32; 2];
                for (c, r) in rec.iter_mut().enumerate() {
                    let (ch, f) = (&mut self.ch[c], &mut self.fm[c]);
                    let x = ch.band.process(frame[c]);
                    let mut x = f.record(x, fm_amount, fm_atk, fm_rel) * fm_gain;
                    x = fm_clip(x / fm_limit) * fm_limit;
                    // ワウフラッタ (変調遅延線)。FM ではキャリアの位相揺れに相当する
                    ch.delay[w] = x;
                    *r = read_hermite(&ch.delay, w, d);
                }
                // キャリアを実際に生成し、テープのキャリア低下・RF 雑音を経て直交復調する
                let amp = carrier * glitch_mute;
                let n = rf_noise * (1.0 / carrier.max(0.05)).clamp(1.0, 20.0);
                let y = self.radio.process_frame(&mut self.rng, rec, amp, n);
                for (c, o) in out.iter_mut().enumerate() {
                    // ヘッド切替のスパイクとドロップアウトのクリック
                    let mut v = y[c] + glitch;
                    v += self.drop_click * self.rng.normal() * 0.05;
                    v = self.fm[c].play(v, fm_amount, fm_atk, fm_rel);
                    *o = v + hum_v;
                }
            }

            // リニアの 2 トラック間の漏れ話 (Hi-Fi は分離がよいので入れない)
            if linear && !p.mono {
                let (a, b) = (out[0], out[1]);
                out[0] = a + 0.03 * b;
                out[1] = b + 0.03 * a;
            }

            // RF 接続 (デッキ → テレビ) のノイズは再生の出口に乗る
            if let Some(n) = self.rf_after.as_mut() {
                let v = n.frame(&mut self.rng);
                out[0] += v[0];
                out[1] += v[1];
            }

            // ---- AGC (キャプチャ機器 / VCR の自動レベル調整) ----
            if agc > 0.0 {
                let lvl = 0.5 * (out[0].abs() + out[1].abs());
                self.agc_env += (lvl - self.agc_env) * if lvl > self.agc_env { atk } else { rel };
                let want = (0.25 / self.agc_env.max(1e-4)).clamp(0.3, 10.0).powf(agc);
                // ゲインはゆっくり動かす (速いとひずむ)
                self.agc_gain += (want - self.agc_gain) * (1.0 / (0.05 * fs));
                out[0] *= self.agc_gain;
                out[1] *= self.agc_gain;
            }

            // ---- ADC ----
            if resample {
                self.hold_phase += sr / fs;
                let take = self.hold_phase >= 1.0;
                if take {
                    self.hold_phase -= 1.0;
                }
                for (c, o) in out.iter_mut().enumerate() {
                    let ch = &mut self.ch[c];
                    let pre = ch.adc_pre.process(*o);
                    if take {
                        ch.held = pre;
                    }
                    *o = ch.adc_post.process(ch.held);
                }
            }
            if quantize {
                for o in out.iter_mut() {
                    *o = (o.clamp(-1.0, 1.0) * levels).round() / levels;
                }
            }
            if p.mono {
                let m = 0.5 * (out[0] + out[1]);
                out = [m, m];
            }
            frame[0] = out[0].clamp(-1.0, 1.0);
            frame[1] = out[1].clamp(-1.0, 1.0);
        }
    }
}

fn sections(c: &Cascade) -> Vec<Biquad> {
    c.sections().to_vec()
}

/// ケレットの 7 極フィルタで白色雑音をピンク (1/f) にする。テープヒスの音色に近づける
#[inline(always)]
fn pink_noise(b: &mut [f32; 7], white: f32) -> f32 {
    b[0] = 0.99886 * b[0] + white * 0.0555179;
    b[1] = 0.99332 * b[1] + white * 0.0750759;
    b[2] = 0.96900 * b[2] + white * 0.1538520;
    b[3] = 0.86650 * b[3] + white * 0.3104856;
    b[4] = 0.55000 * b[4] + white * 0.5329522;
    b[5] = -0.7616 * b[5] - white * 0.0168980;
    let p = b[0] + b[1] + b[2] + b[3] + b[4] + b[5] + b[6] + white * 0.5362;
    b[6] = white * 0.115926;
    p
}

/// 遅延線から `d` サンプル前を 3 次エルミート補間で読む
#[inline(always)]
fn read_hermite(buf: &[f32], w: usize, d: f32) -> f32 {
    let mask = DELAY_LEN - 1;
    let di = d.floor();
    let f = d - di;
    let i = (w + DELAY_LEN - di as usize) & mask;
    // i が d サンプル前、さらに古い方向が i-1
    let xm1 = buf[(i + 1) & mask];
    let x0 = buf[i];
    let x1 = buf[(i + mask) & mask];
    let x2 = buf[(i + 2 * mask) & mask];
    let c1 = 0.5 * (x1 - xm1);
    let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
    let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
    ((c3 * f + c2) * f + c1) * f + x0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(fs: f32, f: f32, n: usize, amp: f32) -> Vec<f32> {
        let mut v = vec![0f32; n * 2];
        for i in 0..n {
            let s = amp * (TAU * f * i as f32 / fs).sin();
            v[2 * i] = s;
            v[2 * i + 1] = s;
        }
        v
    }

    fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
    }

    /// 単一ビンの DFT (Goertzel) で `f` の振幅を測る
    fn tone_amp(v: &[f32], fs: f32, f: f32) -> f32 {
        let w = TAU * f / fs;
        let (coeff, cos) = (2.0 * w.cos(), w.cos());
        let (mut s1, mut s2) = (0.0f32, 0.0f32);
        for &x in v {
            let s0 = x + coeff * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        let re = s1 - s2 * cos;
        let im = s2 * w.sin();
        2.0 * (re * re + im * im).sqrt() / v.len() as f32
    }

    #[test]
    fn linear_track_cuts_high_frequencies() {
        let mut p = AudioParams::default();
        p.dropout_rate = 0.0;
        p.hiss_db = -90.0;
        let fs = 48000.0;
        let mut lo = sine(fs, 1000.0, 48000, 0.3);
        let mut hi = sine(fs, 16000.0, 48000, 0.3);
        AudioProcessor::new(&p, &AudioEnvironment::default(), 48000).process(&mut lo);
        AudioProcessor::new(&p, &AudioEnvironment::default(), 48000).process(&mut hi);
        let (a, b) = (rms(&lo[20000..]), rms(&hi[20000..]));
        assert!(a > 0.15, "1 kHz should pass: {a}");
        assert!(b < 0.03, "16 kHz should be cut: {b}");
    }

    /// SP 用の EQ のまま 3 倍モードにすると、スペーシングとギャップの損失で高域が落ちる (低域はほぼそのまま)。
    /// SP の標準状態では損失の FIR を掛けない
    #[test]
    fn slower_tape_loses_treble() {
        let mut p = AudioParams::default();
        p.dropout_rate = 0.0;
        p.hiss_db = -90.0;
        p.wow_pct = 0.0;
        p.flutter_pct = 0.0;
        assert!(
            AudioProcessor::new(&p, &AudioEnvironment::default(), 48000).ch[0]
                .head
                .is_none()
        );
        let level = |p: &AudioParams, f: f32| {
            let mut v = sine(48000.0, f, 48000, 0.2);
            AudioProcessor::new(p, &AudioEnvironment::default(), 48000).process(&mut v);
            rms(&v[20000..])
        };
        let (sp_lo, sp_hi) = (level(&p, 300.0), level(&p, 6000.0));
        p.tape_speed = 1.0 / 3.0;
        let (ep_lo, ep_hi) = (level(&p, 300.0), level(&p, 6000.0));
        assert!(
            (ep_lo / sp_lo - 1.0).abs() < 0.05,
            "300 Hz: {sp_lo} -> {ep_lo}"
        );
        let drop_db = 20.0 * (sp_hi / ep_hi).log10();
        assert!(drop_db > 6.0 && drop_db < 20.0, "6 kHz drop {drop_db} dB");
        // 余分なスペーシングでも高域が落ちる
        p.tape_speed = 1.0;
        p.head_spacing_um = 0.5;
        assert!(level(&p, 6000.0) < 0.7 * sp_hi);
    }

    #[test]
    fn silence_gets_hiss_and_stays_bounded() {
        let p = AudioParams::default();
        let mut buf = vec![0f32; 96000];
        AudioProcessor::new(&p, &AudioEnvironment::default(), 48000).process(&mut buf);
        let r = rms(&buf[10000..]);
        assert!(r > 1e-4 && r < 0.05, "hiss rms {r}");
        assert!(buf.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
    }

    /// リニアトラックでも左右を別々に処理する (モノラルに潰さない)
    #[test]
    fn linear_track_keeps_stereo() {
        let mut p = AudioParams::default();
        p.dropout_rate = 0.0;
        p.hiss_db = -90.0;
        p.hum_db = -90.0;
        p.warmth = 0.0;
        p.wow_pct = 0.0;
        p.flutter_pct = 0.0;
        let fs = 48000.0;
        let mut v = vec![0f32; 48000 * 2];
        for i in 0..48000 {
            v[2 * i] = 0.3 * (TAU * 1000.0 * i as f32 / fs).sin();
        }
        AudioProcessor::new(&p, &AudioEnvironment::default(), 48000).process(&mut v);
        let tail = &v[24000 * 2..];
        let left: Vec<f32> = tail.iter().step_by(2).copied().collect();
        let right: Vec<f32> = tail.iter().skip(1).step_by(2).copied().collect();
        let (l, r) = (rms(&left), rms(&right));
        assert!(l > 0.1, "左が鳴っていない {l}");
        assert!(r < 0.15 * l, "リニアトラックがモノラルに潰れている: L {l} R {r}");
    }

    /// 温かみは偶数倍音 (非対称な飽和) を増やす
    #[test]
    fn warmth_adds_even_harmonics() {
        let fs = 48000.0;
        let mut p = AudioParams::default();
        p.dropout_rate = 0.0;
        p.hiss_db = -90.0;
        p.hum_db = -90.0;
        p.wow_pct = 0.0;
        p.flutter_pct = 0.0;
        p.warmth = 0.0;
        let tone = |p: &AudioParams| {
            let mut v = vec![0f32; 48000 * 2];
            for i in 0..48000 {
                let s = 0.2 * (TAU * 500.0 * i as f32 / fs).sin();
                v[2 * i] = s;
                v[2 * i + 1] = s;
            }
            AudioProcessor::new(p, &AudioEnvironment::default(), 48000).process(&mut v);
            let left: Vec<f32> = v[24000 * 2..].iter().step_by(2).copied().collect();
            (tone_amp(&left, fs, 500.0), tone_amp(&left, fs, 1000.0))
        };
        let (a1, h1) = tone(&p);
        p.warmth = 0.8;
        let (a2, h2) = tone(&p);
        assert!(a1 > 0.1 && a2 > 0.1, "500 Hz が消えた {a1} → {a2}");
        assert!(
            h2 > 3.0 * h1.max(1e-6),
            "2 次歪みが増えない: {h1} → {h2}"
        );
    }

    /// 色ごとのヒス雑音の傾き (4 kHz のハイパスとローパスの rms 比)
    fn noise_tilt(color: HissColor) -> f32 {
        let fs = 48000.0;
        let mut n = Noise::new(color, fs);
        let mut rng = Rng::new(0x5EED);
        let (mut hp, mut lp) = (
            Biquad::highpass_at(4000.0, 0.707, fs),
            Biquad::lowpass_at(4000.0, 0.707, fs),
        );
        let (mut hi, mut lo) = (0.0f64, 0.0f64);
        let total = 48000 * 4;
        for i in 0..total {
            let x = n.next(rng.normal());
            let (h, l) = (hp.process(x), lp.process(x));
            if i >= 4800 {
                hi += f64::from(h) * f64::from(h);
                lo += f64::from(l) * f64::from(l);
            }
        }
        (hi / lo).sqrt() as f32
    }

    /// ヒスの色でスペクトルの傾きが変わる (ホワイト → ピンク → ブラウン)
    #[test]
    fn hiss_colors_change_spectral_tilt() {
        let (w, p, b) = (
            noise_tilt(HissColor::White),
            noise_tilt(HissColor::Pink),
            noise_tilt(HissColor::Brown),
        );
        assert!(w > 2.0 * p, "白とピンクの差が小さい: white {w} pink {p}");
        assert!(p > 2.0 * b, "ピンクとブラウンの差が小さい: pink {p} brown {b}");
    }

    /// 色を変えても hiss_db の実効レベルはほぼ同じ (フィルタ後の rms で正規化)
    #[test]
    fn hiss_level_is_independent_of_color() {
        let level = |color| {
            let mut p = AudioParams::default();
            p.hiss_db = -40.0;
            p.hiss_color = color;
            p.dropout_rate = 0.0;
            p.hum_db = -90.0;
            p.wow_pct = 0.0;
            p.flutter_pct = 0.0;
            p.warmth = 0.0;
            let mut v = vec![0f32; 48000 * 2 * 4];
            AudioProcessor::new(&p, &AudioEnvironment::default(), 48000).process(&mut v);
            rms(&v[48000 * 2..])
        };
        let (w, p, b) = (
            level(HissColor::White),
            level(HissColor::Pink),
            level(HissColor::Brown),
        );
        for (name, v) in [("white", w), ("pink", p), ("brown", b)] {
            let db = 20.0 * (v / 0.01).log10();
            assert!((-3.0..3.0).contains(&db), "{name} のレベルがずれた: {db} dB");
        }
    }

    /// Hi-Fi の FM 復調ノイズは高域が持ち上がる (三角雑音)。リニアのピンクヒスとは逆
    #[test]
    fn hifi_fm_noise_rises_with_frequency() {
        let mut p = AudioParams::default();
        p.mode = AudioMode::Hifi;
        p.hifi_rf_noise_db = -70.0;
        p.hifi_compand = 0.0;
        p.wow_pct = 0.0;
        p.flutter_pct = 0.0;
        p.dropout_rate = 0.0;
        p.hifi_buzz = 0.0;
        p.hum_db = -90.0;
        let mut v = vec![0f32; 48000 * 2 * 2];
        AudioProcessor::new(&p, &AudioEnvironment::default(), 48000).process(&mut v);
        let fs = 48000.0;
        let mut lp = Biquad::lowpass_at(500.0, 0.707, fs);
        let mut hp = Biquad::highpass_at(4000.0, 0.707, fs);
        let (mut lo, mut hi) = (0.0f64, 0.0f64);
        for frame in v[48000 * 2..].chunks_exact(2) {
            let x = 0.5 * (frame[0] + frame[1]);
            let (a, b) = (lp.process(x), hp.process(x));
            lo += f64::from(a) * f64::from(a);
            hi += f64::from(b) * f64::from(b);
        }
        let ratio = (hi / lo).sqrt();
        assert!(ratio > 2.0, "FM ノイズが高域で持ち上がらない: {ratio}");
    }

    /// FM RF ノイズの量がパラメータに追従する (コンパンダを切ると復調後の rms に一致)
    #[test]
    fn hifi_rf_noise_follows_parameter() {
        let level = |db| {
            let mut p = AudioParams::default();
            p.mode = AudioMode::Hifi;
            p.hifi_rf_noise_db = db;
            p.hifi_compand = 0.0;
            p.wow_pct = 0.0;
            p.flutter_pct = 0.0;
            p.dropout_rate = 0.0;
            p.hifi_buzz = 0.0;
            p.hum_db = -90.0;
            let mut v = vec![0f32; 48000 * 2 * 6];
            AudioProcessor::new(&p, &AudioEnvironment::default(), 48000).process(&mut v);
            rms(&v[48000 * 4..])
        };
        let (quiet, loud) = (level(-80.0), level(-60.0));
        let ratio = loud / quiet.max(1e-9);
        assert!(
            (8.0..12.0).contains(&ratio),
            "RF ノイズが 20 dB で 10 倍にならない: {quiet} → {loud} ({ratio})"
        );
    }

    /// 上限 (0 dBFS) の RF ノイズでも発散せず、出力が範囲に収まる
    #[test]
    fn hifi_rf_noise_upper_limit_is_finite() {
        let mut p = AudioParams::default();
        p.mode = AudioMode::Hifi;
        p.hifi_rf_noise_db = 0.0;
        p.hifi_compand = 0.0;
        p.dropout_rate = 0.0;
        p.hifi_buzz = 0.0;
        p.hum_db = -90.0;
        p.wow_pct = 0.0;
        p.flutter_pct = 0.0;
        let mut v = vec![0f32; 48000 * 2];
        AudioProcessor::new(&p, &AudioEnvironment::default(), 48000).process(&mut v);
        assert!(v.iter().all(|x| x.is_finite() && x.abs() <= 1.0));
    }

    /// コンパンダは静かな部分の FM ノイズを抑える
    #[test]
    fn hifi_compander_reduces_noise() {
        let level = |compand| {
            let mut p = AudioParams::default();
            p.mode = AudioMode::Hifi;
            p.hifi_rf_noise_db = -60.0;
            p.hifi_compand = compand;
            p.wow_pct = 0.0;
            p.flutter_pct = 0.0;
            p.dropout_rate = 0.0;
            p.hifi_buzz = 0.0;
            p.hum_db = -90.0;
            let mut v = vec![0f32; 48000 * 2 * 3];
            AudioProcessor::new(&p, &AudioEnvironment::default(), 48000).process(&mut v);
            rms(&v[48000 * 2..])
        };
        let (off, on) = (level(0.0), level(1.0));
        assert!(
            on < 0.5 * off,
            "コンパンダでノイズが下がらない: off {off} on {on}"
        );
    }

    /// コンパンダを通しても定常音のレベルはほぼ保たれる (圧縮と伸長が相殺する)
    #[test]
    fn hifi_compander_preserves_tone_level() {
        let level = |compand| {
            let mut p = AudioParams::default();
            p.mode = AudioMode::Hifi;
            p.hifi_rf_noise_db = -120.0;
            p.hifi_compand = compand;
            p.wow_pct = 0.0;
            p.flutter_pct = 0.0;
            p.dropout_rate = 0.0;
            p.hifi_buzz = 0.0;
            p.hum_db = -90.0;
            let mut v = sine(48000.0, 1000.0, 48000 * 3, 0.2);
            AudioProcessor::new(&p, &AudioEnvironment::default(), 48000).process(&mut v);
            rms(&v[48000 * 2..])
        };
        let (off, on) = (level(0.0), level(1.0));
        assert!(off > 0.1, "コンパンダなしで音が消えた: {off}");
        let db = 20.0 * (on / off).log10();
        assert!(db.abs() < 3.0, "レベルがずれた: {db} dB");
    }

    /// 実際の FM 搬送波を経ても L/R が分離している
    #[test]
    fn hifi_fm_keeps_channels_separate() {
        let mut p = AudioParams::default();
        p.mode = AudioMode::Hifi;
        p.hifi_rf_noise_db = -120.0;
        p.hifi_compand = 0.0;
        p.dropout_rate = 0.0;
        p.hifi_buzz = 0.0;
        p.hum_db = -90.0;
        p.wow_pct = 0.0;
        p.flutter_pct = 0.0;
        let mut v = vec![0f32; 48000 * 2 * 3];
        for i in 0..48000 * 3 {
            v[2 * i] = 0.2 * (TAU * 1000.0 * i as f32 / 48000.0).sin();
        }
        AudioProcessor::new(&p, &AudioEnvironment::default(), 48000).process(&mut v);
        let tail = &v[48000 * 2..];
        let left: Vec<f32> = tail.iter().step_by(2).copied().collect();
        let right: Vec<f32> = tail.iter().skip(1).step_by(2).copied().collect();
        let (l, r) = (rms(&left), rms(&right));
        assert!(l > 0.1, "FM 経路で左が鳴っていない {l}");
        assert!(r < 0.02 * l, "FM 経路でチャンネルが漏れている: L {l} R {r}");
    }

    /// FM 搬送波経路のスループット (リリースビルドで測る):
    /// `cargo test --release -p rarvs-fx fm_carrier_throughput -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn fm_carrier_throughput() {
        let mut p = AudioParams::default();
        p.mode = AudioMode::Hifi;
        p.hifi_rf_noise_db = -77.0;
        let mut v = sine(48000.0, 1000.0, 48000 * 10, 0.2);
        let t = std::time::Instant::now();
        AudioProcessor::new(&p, &AudioEnvironment::default(), 48000).process(&mut v);
        let e = t.elapsed().as_secs_f64();
        println!("10 s of Hi-Fi audio in {e:.3} s = {:.1}x realtime", 10.0 / e);
        assert!(v.iter().all(|x| x.is_finite()));
    }

    // ---- 映像と共有するテープの欠陥 ----

    fn video_cfg() -> DefectConfig {
        DefectConfig {
            raster_lines: 263,
            line_samples: 910,
            field_rate: 60_000.0 / 1001.0,
            tracking_error: 0.0,
            tracking_speed: 1.5,
            crease_rate: 0.0,
            crease_fields: 8.0,
            head_clog_rate: 0.0,
            scratch_rate: 0.0,
            scratch_fields: 60.0,
            dropout_rate: 0.0,
            dropout_length: 40.0,
            dropout_depth_um: 0.8,
            writing_speed_mps: 5.8,
            f_mid_hz: 3.9e6,
            track_shift: 1.5,
            track_pitch_um: 58.0,
        }
    }

    fn linked(cfg: DefectConfig) -> AudioEnvironment {
        AudioEnvironment {
            video: Some(VideoLink {
                defects: cfg,
                wow_s: 0.0,
                wow_hz: 8.0,
                head_switch_frac: 0.97,
                start_field: 0,
                head_speed_mps: cfg.writing_speed_mps,
            }),
            ..AudioEnvironment::default()
        }
    }

    /// 映像のノイズバーが通るフィールド内の位置で、Hi-Fi の搬送波が落ちて復調ノイズが増える。
    /// 無音を通したときの 1 ms ごとの出力 rms が、映像側と同じタイムラインの RF レベルと逆相関する
    #[test]
    fn hifi_noise_follows_video_rf_level() {
        let mut cfg = video_cfg();
        cfg.tracking_error = 0.9;
        let mut p = AudioParams::default();
        p.mode = AudioMode::Hifi;
        p.hifi_buzz = 0.0;
        p.hum_db = -90.0;
        let env = linked(cfg);
        let fs = 48000usize;
        let mut buf = vec![0f32; fs * 2 * 2];
        AudioProcessor::new(&p, &env, fs as u32).process(&mut buf);

        let win = 48;
        let mut reader = DefectReader::new(cfg, env.seed, 0, 1.0);
        let (mut lo, mut hi) = (Vec::new(), Vec::new());
        for w in 4..(buf.len() / 2 / win) {
            let t = (w * win + win / 2) as f64 / fs as f64;
            let rf = reader.at(t, 0.0).track;
            let e = buf[w * win * 2..(w + 1) * win * 2].iter().map(|v| v * v).sum::<f32>() / (win * 2) as f32;
            if rf < 0.3 {
                lo.push(e);
            } else if rf > 0.7 {
                hi.push(e);
            }
        }
        assert!(lo.len() > 20 && hi.len() > 20, "{} {}", lo.len(), hi.len());
        let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
        assert!(mean(&lo) > 3.0 * mean(&hi), "noise in bar {} vs clean {}", mean(&lo), mean(&hi));
    }

    /// 映像のしわが固定ヘッドの位置 (画面の上端) を通る間、リニア音声は高域が抜ける。
    /// 目詰まり (回転ヘッドだけの欠陥) はリニア音声に影響しない
    #[test]
    fn linear_track_loses_treble_in_crease_but_not_in_clog() {
        let fs = 48000usize;
        let secs = 6;
        let mut p = AudioParams::default();
        p.dropout_rate = 0.0;
        p.hiss_db = -90.0;
        p.wow_pct = 0.0;
        p.flutter_pct = 0.0;
        let run = |cfg: DefectConfig, seed: u64| {
            let mut env = linked(cfg);
            env.seed = seed;
            let mut v = sine(fs as f32, 6000.0, fs * secs, 0.2);
            AudioProcessor::new(&p, &env, fs as u32).process(&mut v);
            v
        };
        let mut crease = video_cfg();
        crease.crease_rate = 3000.0;
        crease.crease_fields = 100.0;

        // しわが固定ヘッドの位置を通っているフィールドを持つシードを探す
        let field_s = 1.0 / crease.field_rate as f64;
        let (seed, hit): (u64, Vec<usize>) = (0..64u64)
            .map(|seed| {
                let mut r = DefectReader::new(crease, seed, 0, 1.0);
                let hit = (1..(secs as f64 / field_s) as usize - 1)
                    .filter(|&f| r.at((f as f64 + 0.5) * field_s, 0.0).tape_spacing > 0.4e-6)
                    .collect::<Vec<_>>();
                (seed, hit)
            })
            .find(|(_, hit)| hit.len() >= 3)
            .expect("a crease crossing the audio head");
        let (clean, dull) = (run(video_cfg(), seed), run(crease, seed));
        let in_fields = |v: &[f32]| {
            let e: f32 = hit
                .iter()
                .map(|&f| {
                    let a = ((f as f64 * field_s) * fs as f64) as usize + 200;
                    let b = (((f + 1) as f64 * field_s) * fs as f64) as usize;
                    rms(&v[a * 2..b * 2])
                })
                .sum();
            e / hit.len() as f32
        };
        assert!(in_fields(&dull) < 0.8 * in_fields(&clean), "{} vs {}", in_fields(&dull), in_fields(&clean));

        // 目詰まりは固定ヘッドに効かない
        let mut clog = video_cfg();
        clog.head_clog_rate = 3000.0;
        let (a, b) = (run(clog, seed), clean);
        assert!((rms(&a[20000..]) / rms(&b[20000..]) - 1.0).abs() < 0.02);
    }

    /// 映像のドロップアウトは音声にも出る。リニアでは同じ傷でも固定ヘッドの上をゆっくり通るので長く続く
    #[test]
    fn video_dropouts_reach_the_audio() {
        let mut cfg = video_cfg();
        cfg.dropout_rate = 0.05;
        let mut p = AudioParams::default();
        p.dropout_rate = 0.0;
        p.hiss_db = -90.0;
        p.wow_pct = 0.0;
        p.flutter_pct = 0.0;
        let mut v = sine(48000.0, 4000.0, 48000 * 2, 0.2);
        let mut clean = v.clone();
        AudioProcessor::new(&p, &linked(cfg), 48000).process(&mut v);
        AudioProcessor::new(&p, &AudioEnvironment::default(), 48000).process(&mut clean);
        assert!(rms(&v[20000..]) < 0.9 * rms(&clean[20000..]));
    }

    /// `video_sync` を切る・映像との結びつきがないときは、従来どおり音声だけで劣化する
    #[test]
    fn unlinked_audio_is_unchanged() {
        let mut cfg = video_cfg();
        cfg.dropout_rate = 0.05;
        cfg.tracking_error = 0.9;
        let mut p = AudioParams::default();
        p.video_sync = false;
        let mut a = sine(48000.0, 1000.0, 48000, 0.3);
        let mut b = a.clone();
        AudioProcessor::new(&p, &linked(cfg), 48000).process(&mut a);
        AudioProcessor::new(&p, &AudioEnvironment::default(), 48000).process(&mut b);
        assert_eq!(a, b);
    }

    // ---- RF のレベルに連動した FM 音声ノイズ ----

    fn rf_env(snow: f32, placement: crate::params::RfPlacement) -> AudioEnvironment {
        let mut rf = RfParams::default();
        rf.enabled = true;
        rf.snow_ire = snow;
        rf.placement = placement;
        AudioEnvironment { rf: Some(rf), ..AudioEnvironment::default() }
    }

    /// 他のノイズを切って、無音を通したときの出力 (ステレオ)
    fn rf_silence(env: &AudioEnvironment, mode: AudioMode, secs: usize) -> Vec<f32> {
        let mut p = AudioParams::default();
        p.mode = mode;
        p.dropout_rate = 0.0;
        p.hiss_db = -90.0;
        p.hifi_rf_noise_db = -120.0;
        p.hifi_buzz = 0.0;
        p.hum_db = -90.0;
        let mut v = vec![0f32; 48000 * 2 * secs];
        AudioProcessor::new(&p, env, 48000).process(&mut v);
        v
    }

    /// スノーが大きいほど音声ノイズも大きくなる (FM の S/N = C/N に比例: スノー 4 倍でノイズも約 4 倍)。
    /// 標準のスノー 3 IRE では TV 音声らしい −50 dBFS 前後
    #[test]
    fn rf_noise_follows_snow_level() {
        use crate::params::RfPlacement::AfterTape;
        let level = |snow: f32| rms(&rf_silence(&rf_env(snow, AfterTape), AudioMode::Linear, 2)[9600..]);
        let (a, b) = (level(3.0), level(12.0));
        let db_a = 20.0 * a.log10();
        assert!(db_a > -62.0 && db_a < -42.0, "snow 3 IRE gives {db_a} dBFS");
        assert!((b / a / 4.0 - 1.0).abs() < 0.15, "ratio {}", b / a);
        // スノーがなければノイズもない
        assert!(rms(&rf_silence(&rf_env(0.0, AfterTape), AudioMode::Linear, 1)) < 1e-4);
    }

    /// 受信レベルが下がる (AGC 有効・signal_db が負) と、映像のスノーと同じだけ音声ノイズも増える
    #[test]
    fn rf_noise_rises_when_signal_weakens() {
        use crate::params::RfPlacement::AfterTape;
        let mut env = rf_env(3.0, AfterTape);
        let base = rms(&rf_silence(&env, AudioMode::Linear, 2)[9600..]);
        let mut rf = env.rf.unwrap();
        rf.agc_enabled = true;
        rf.signal_db = -12.0;
        env.rf = Some(rf);
        let weak = rms(&rf_silence(&env, AudioMode::Linear, 2)[9600..]);
        assert!((weak / base / 3.98 - 1.0).abs() < 0.15, "ratio {}", weak / base);
    }

    /// C/N が閾値を割ると FM 検波のクリックが出る (パチパチ: 大きなピークが散発する)
    #[test]
    fn rf_noise_clicks_below_threshold() {
        use crate::params::RfPlacement::AfterTape;
        let peak = |snow: f32| {
            rf_silence(&rf_env(snow, AfterTape), AudioMode::Linear, 2)[9600..]
                .iter()
                .fold(0f32, |m, v| m.max(v.abs()))
        };
        assert!(peak(3.0) < 0.05, "no clicks at a normal level: {}", peak(3.0));
        assert!(peak(100.0) > 0.25, "clicks expected near threshold: {}", peak(100.0));
    }

    /// 放送受信 (テープの前) のノイズも、RF 接続 (テープの後) のノイズも出る。Hi-Fi でも、デジタル音声でも (後ろだけ)
    #[test]
    fn rf_noise_by_placement() {
        use crate::params::RfPlacement::*;
        for mode in [AudioMode::Linear, AudioMode::Hifi] {
            for pl in [BeforeTape, AfterTape, Both] {
                let r = rms(&rf_silence(&rf_env(8.0, pl), mode, 2)[9600..]);
                assert!(r > 1e-4, "{mode:?} {pl:?}: {r}");
            }
        }
        assert!(rms(&rf_silence(&rf_env(8.0, AfterTape), AudioMode::Digital, 2)) > 1e-4);
        assert!(rms(&rf_silence(&rf_env(8.0, BeforeTape), AudioMode::Digital, 2)) < 1e-6);
    }

    /// `rf_sync` を切る・RF を通さないときは変わらない
    #[test]
    fn rf_noise_can_be_disabled() {
        use crate::params::RfPlacement::AfterTape;
        let mut p = AudioParams::default();
        p.rf_sync = false;
        let mut a = sine(48000.0, 1000.0, 48000, 0.3);
        let mut b = a.clone();
        AudioProcessor::new(&p, &rf_env(20.0, AfterTape), 48000).process(&mut a);
        AudioProcessor::new(&p, &AudioEnvironment::default(), 48000).process(&mut b);
        assert_eq!(a, b);
    }
}
