//! 低域変換方式 (VHS / ベータ / 8mm とその高画質版) の磁気テープ記録・再生モデル。
//!
//! 処理は実機の信号経路に沿って 3 段階に分かれる。
//!
//! 1. 記録/再生の信号経路 (ライン並列)
//!    - 輝度: Y/C 分離 → 帯域制限 → エンファシス → ホワイトクリップ → FM 伝送 → ディエンファシス → ピーキング → EQ。
//!      FM 伝送は 2 通り: Simple (加算ノイズと確率的なベアディングで近似) と Fm (変調・伝送路・復調を計算、[`fm`])
//!    - 色: バンドパス → 低域変換 (複素包絡線で等価的に扱う) → 狭帯域化 → 磁気飽和 → AM/位相ノイズ
//!      → 再生時の高域変換
//!    - 磁性体の伝達特性 ([`magnetic`]) は記録するすべての信号に掛ける: クロマの包絡線の圧縮に加えて、
//!      FM の RF (搬送波 + 低域変換クロマ) の瞬時値にも掛ける。Fm モデルでは実際に RF に通し、
//!      Simple モデルでは搬送波の圧縮 (S/N の低下) と相互変調 (2 × 低域変換周波数のモアレ) で近似する
//! 2. 媒体の欠陥: ドロップアウトとドロップアウト補償 (DOC)、しわ (クリース)、ヘッド目詰まり。
//!    どれもヘッドとテープの間隔 (スペーシング) が広がる現象として扱い、損失 e^{-kd} ([`head`]) で
//!    周波数の高い信号ほど大きく落とす (FM では搬送波の高い白から先に崩れ、浅いドロップアウトは白い部分だけに出る)。
//!    トラッキングずれは再生できるトラック幅が減るだけなので、周波数によらない RF レベルの低下にする。
//!    RF レベルの低下はノイズ・ドロップアウト・時間軸の乱れに波及させる
//! 3. 走行系: ジッタ、ワウフラッタ、スキュー、ヘッド切替、トラッキングずれ (時間軸誤差として
//!    ライン全体 = 同期・バーストごとずらす。補正は受像機の AFC/バースト同期に任せる)、垂直方向の揺れ。
//!    ヘッド切替では、ライン途中で次のヘッドの信号に変わる。再生信号の時間軸がヘッド間の時間差だけ飛び
//!    ([`HeadTiming`])、FM 搬送波の位相の飛びが復調出力に短いパルスを出す

pub use rarvs_tape::tape::{fm, head};
pub use rarvs_magnetic_core::magnetic;

use crate::filter::{Biquad, Cascade, fractional_shift};
use rarvs_composite::frame::Field;
use crate::params::{LumaModel, TapeFormat, TapeParams, TransportParams};
use fm::{FmChannel, FmConfig};
use crate::rng::Rng;
use crate::simd::LANES;
use crate::timing::*;
use magnetic::MagneticTransfer;
use rayon::prelude::*;

crate::simd::x8_kernel! {
    /// 8 ライン (ライン長 `ls` おき) にディエンファシス・シャープネス・EQ を掛ける (縦方向 SIMD)。
    /// 各レーンは `eq.process(sharp.process(de.process(x)))` をラインごとに回すのと同じ演算
    fn de_sharp_x8(de: &Biquad, sharp: &Biquad, eq: &Cascade, buf: &mut [f32], ls: usize) {
        use crate::simd::{F32x8, rows_mut};
        let mut rows = rows_mut(buf, ls);
        let mut f = Cascade::new(&[*de, *sharp]).lanes::<F32x8>();
        let mut eq = eq.lanes::<F32x8>();
        for n in 0..ls {
            let x = F32x8::from_fn(|l| rows[l][n]);
            eq.process(f.process(x)).scatter(&mut rows, n);
        }
    }
}

const STREAM_PATH: u64 = 1;
const STREAM_TRANSPORT: u64 = 3;
const STREAM_DROPOUT_NOISE: u64 = 6;

/// ドロップアウトの縁 (スペーシングが立ち上がるまで) の長さ [サンプル]
pub use rarvs_tape::tape::DROPOUT_EDGE;

/// ドロップアウト: [開始, 終了) [サンプル] と、その間のスペーシング [m]
pub use rarvs_tape::Dropout;
pub use rarvs_tape::deck::{self, TapeScan, TapeSpeed};
pub use rarvs_tape::tracking;
pub use rarvs_tape::defects::{DefectConfig, DefectReader, DefectTimeline};

/// トラックの並び: 隣り合うトラックの長手方向のずれ α [H] と、トラックピッチ [µm]。
/// α = 1 フィールドのテープ送り / 1H の記録長で、各方式とも水平同期が揃う値になっている。`speed` は VHS だけに効く
fn track_layout(format: TapeFormat, speed: TapeSpeed, pal: bool) -> (f32, f32) {
    match (format, pal) {
        // βII / PAL の標準
        (TapeFormat::Beta | TapeFormat::SuperBeta, false) => (0.75, 29.2),
        (TapeFormat::Beta | TapeFormat::SuperBeta, true) => (1.0, 32.8),
        (TapeFormat::Video8 | TapeFormat::Hi8, false) => (1.0, 20.5),
        (TapeFormat::Video8 | TapeFormat::Hi8, true) => (2.0, 34.4),
        // 輝度と色差の 1 組で 1 ピッチ
        (TapeFormat::Betacam | TapeFormat::BetacamSp, false) => (4.5, 161.0),
        (TapeFormat::Betacam | TapeFormat::BetacamSp, true) => (5.5, 166.0),
        (TapeFormat::Umatic | TapeFormat::UmaticSp, false) => (2.5, 137.0),
        (TapeFormat::Umatic | TapeFormat::UmaticSp, true) => (3.5, 165.0),
        (TapeFormat::TypeC, false) => (2.5, 182.0),
        (TapeFormat::TypeC, true) => (3.5, 215.0),
        // デジタル記録はこの欠陥を使わない
        (TapeFormat::Vhs | TapeFormat::Svhs | TapeFormat::Dv | TapeFormat::Digital8 | TapeFormat::Custom, _) => {
            let alpha = speed.alignment();
            (alpha, if pal { 49.0 } else { 58.0 } * alpha / 1.5)
        }
    }
}

/// 映像のテープ設定から、音声と共有する欠陥タイムラインの設定を作る
pub fn defect_config(tp: &TapeParams, tr: &TransportParams, speed: TapeSpeed, s: &Standard) -> DefectConfig {
    let (track_shift, track_pitch_um) = track_layout(tp.format, speed, s.is_pal());
    DefectConfig {
        raster_lines: s.raster_lines,
        line_samples: s.line_samples,
        field_rate: s.field_rate,
        tracking_error: tr.tracking_error,
        tracking_speed: tr.tracking_speed,
        crease_rate: tp.crease_rate,
        crease_fields: tp.crease_fields,
        head_clog_rate: tp.head_clog_rate,
        scratch_rate: tp.scratch_rate,
        scratch_fields: tp.scratch_fields,
        dropout_rate: tp.dropout_rate,
        dropout_length: tp.dropout_length,
        dropout_depth_um: tp.dropout_depth_um,
        writing_speed_mps: tp.writing_speed_mps.max(0.1),
        f_mid_hz: 0.5 * (tp.fm_sync_mhz + tp.fm_white_mhz) * 1e6,
        track_shift,
        track_pitch_um,
    }
}

/// スペーシング損失を見積もるための値 (フィールドごとに作る)
#[derive(Clone, Copy)]
struct SpacingModel {
    /// 書き込み速度 [m/s]
    speed: f32,
    /// 搬送波の中心周波数 [Hz] (DOC の検出と RF レベルの目安)
    f_mid: f32,
    /// 輝度レベル [IRE] → 搬送波周波数 [Hz]: f_sync + (y - sync) · hz_per_ire
    f_sync: f32,
    hz_per_ire: f32,
    sync_ire: f32,
    /// 低域変換周波数 [Hz]
    f_cu: f32,
}

impl SpacingModel {
    fn new(tp: &TapeParams, s: &Standard) -> Self {
        let lv = s.ire;
        Self {
            speed: tp.writing_speed_mps.max(0.1),
            f_mid: 0.5 * (tp.fm_sync_mhz + tp.fm_white_mhz) * 1e6,
            f_sync: tp.fm_sync_mhz * 1e6,
            hz_per_ire: (tp.fm_white_mhz - tp.fm_sync_mhz) * 1e6 / (lv.white - lv.sync),
            sync_ire: lv.sync,
            f_cu: tp.color_under_khz * 1e3,
        }
    }

    /// 輝度レベル [IRE] を記録した搬送波の周波数 [Hz]
    #[inline]
    fn carrier(&self, y: f32) -> f32 {
        (self.f_sync + (y - self.sync_ire) * self.hz_per_ire).max(0.0)
    }

    /// 周波数 f でスペーシング d のときの損失 (振幅比)
    #[inline]
    fn loss(&self, f: f32, d: f32) -> f32 {
        head::spacing_loss(f, self.speed, d)
    }
}

/// ヘッド切替の位置がフィールドごとにふらつく大きさ (rms) [ライン]。切替はドラムの回転で決まるのでほとんど動かない
const SWITCH_WANDER: f32 = 0.02;
/// ヘッド切替のパルスを計算する長さ [サンプル] (ディエンファシスの尾が消えるまで)
const SWITCH_CLICK_LEN: usize = 160;
const STREAM_HEAD_PASS: u64 = 0x4845_4144_0000;
const STREAM_HEAD_CLICK: u64 = 0x4845_4144_0001;

/// ヘッドの 1 回の走査 (切替から切替まで) の時間軸。
///
/// テープの伸縮や張力の違いで 1 走査の長さが記録時と `stretch` [サンプル] だけ違うと、再生信号は走査の間に
/// 少しずつずれていき、次のヘッドに替わるところで元へ飛ぶ。飛びの向きは毎回同じになる。
/// ヘッドの取付位置の誤差 `mount` は走査の間一定で、飛びの向きはフィールドごとに逆になる
#[derive(Clone, Copy, Debug)]
struct HeadTiming {
    stretch: f32,
    mount: f32,
}

impl HeadTiming {
    /// 通算 `pass` 番目の走査
    fn new(tr: &TransportParams, seed: u64, pass: u64) -> Self {
        let mut stretch = tr.head_switch_offset;
        if tr.head_switch_jitter > 0.0 {
            // 飛びは前後の走査の stretch の平均なので、rms が head_switch_jitter になるように √2 倍で引く
            let z = Rng::derive(seed, pass, 0, STREAM_HEAD_PASS).normal();
            stretch += std::f32::consts::SQRT_2 * tr.head_switch_jitter * z;
        }
        let side = if pass & 1 == 0 { 0.5 } else { -0.5 };
        Self { stretch, mount: side * tr.head_switch_alternate }
    }

    /// 走査の始まりから `t` (0..1) のところのずれ [サンプル]
    fn offset(&self, t: f32) -> f32 {
        self.stretch * (0.5 - t) + self.mount
    }
}

/// 走行系の時間軸誤差のうち、ラインごとのずれ以外の値
#[derive(Clone, Copy, Debug)]
struct TransportPlan {
    /// ヘッド切替のラインと、そのライン内のサンプル (ここから先は次のヘッドの信号)
    hs_start: usize,
    hs_from: usize,
    /// ヘッド切替のラインの、次のヘッドの信号のずれ [サンプル] (前のヘッドのずれは `offsets`)
    hs_offset: f32,
    /// 色のずれから輝度のずれを引いた差 [サンプル] (ヘッド切替の前 / 後)。[`TapeSim::chroma_lag`] を参照
    c_cur: f32,
    c_next: f32,
    /// 垂直揺れの遅れ [ライン] (ヘッド切替の前 / 後)
    v_cur: isize,
    v_next: isize,
}

/// RF レベルから、バーストがどれだけ読めるか (0..1)。−20 dB で読めなくなり、−10 dB からは普通に読める
fn burst_quality(rf_level: f32) -> f32 {
    let t = ((rf_level - 0.1) / 0.216).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 再生した色を基準の副搬送波へ合わせるループ (1 ラインに 1 回) の位相誤差 `phase` [rad] を 1 ライン進める。
///
/// バーストが読めないあいだは周波数の差 `drift` [rad/ライン] のぶんずれていき、読めるようになると `lines` ラインの
/// 時定数で戻る。位相の検出は sin なので、大きくずれたところからはゆっくり戻り始める。
/// ここの誤差はバーストに対する映像の色のずれで、受像機がバーストに合わせても消えない
fn step_color_lock(phase: f32, quality: f32, drift: f32, lines: f32) -> f32 {
    use std::f32::consts::TAU;
    let next = phase + drift * (1.0 - quality) - quality * phase.sin() / lines.max(1.0);
    // 戻りきったら 0 にする (欠陥のないテープでは何も変えない)
    if quality >= 1.0 && next.abs() < 1e-3 {
        return 0.0;
    }
    next - TAU * (next / TAU).round()
}

#[cfg(feature = "gpu")]
pub mod gpu;

pub struct TapeSim {
    y_buf: Vec<f32>,
    c_buf: Vec<f32>,
    /// テープの欠陥 (トラッキングずれ・しわ・目詰まり・ドロップアウト)。音声と共有するタイムラインと同じもの
    defects: DefectTimeline,
    offsets: Vec<f32>,
    /// 色の同期ループの位相誤差 [rad] (フィールドをまたいで連続) と、このフィールドのラインごとの値
    color_lock: f32,
    chroma_phase: Vec<f32>,
    /// ジッタのランダムウォーク状態 (フィールドをまたいで連続)
    jitter_state: f32,
    /// 色のずれから輝度のずれを引いた差 [サンプル] (±2 以内)。
    /// 低域変換の色は、再生時に APC が副搬送波の位相を保って元の周波数へ戻すので、ヘッド切替で時間軸が飛んでも
    /// 副搬送波の位相は飛ばない。飛びを副搬送波の周期 (4 サンプル) の倍数に丸めた位置へ色を置き、端数をここに持つ
    chroma_lag: f32,
    /// 垂直揺れの状態 [ライン]
    v_state: f32,
    /// 次のヘッドの信号の遅れ [ライン] (ヘッド切替から先、次のフィールドの垂直同期を含む部分に掛ける)
    v_next: Option<usize>,
    /// 直前のフィールドの再生信号 (垂直揺れでストリームの前のラインが入ってくるとき使う) と、その偶奇
    prev_y: Vec<f32>,
    prev_c: Vec<f32>,
    /// 前の世代までの色の搬送波のずれ ([`Field::chroma_skew`]、ダビングのとき) の、直前のフィールドの値
    prev_skew: Vec<f32>,
    prev_parity: Option<u8>,
    /// 特殊再生の走査 (None = 通常再生)
    scan: Option<TapeScan>,
    /// トラッキングのずれによるラインごとの RF レベル (空 = ずれなし)
    tracking: Vec<f32>,
    /// 録画時のテープ速度 (トラックの並びと幅が変わり、傷の出方に効く)
    tape_speed: TapeSpeed,
}

/// 色の低域変換記録 → 再生 (複素包絡線で等価的に扱う)
#[derive(Clone)]
struct ChromaRec {
    c_bp: Cascade,
    lp_i: Cascade,
    lp_q: Cascade,
    n_i: Cascade,
    n_q: Cascade,
    mag: MagneticTransfer,
    /// クロマノイズの rms [IRE]
    cn: f32,
}

impl ChromaRec {
    /// 1 サンプル進めて、再生した複素包絡線 (I, Q) を返す。`k` は副搬送波の位相象限
    #[inline(always)]
    fn step(&mut self, xv: f32, k: usize, rng: &mut Rng) -> (f32, f32) {
        let cr = self.c_bp.process(xv);
        let mut bi = self.lp_i.process(2.0 * cr * COS4[k]);
        let mut bq = self.lp_q.process(2.0 * cr * SIN4[k]);
        let a = (bi * bi + bq * bq).sqrt();
        if a > 1e-4 {
            let g = self.mag.amplitude(a) / a;
            bi *= g;
            bq *= g;
        }
        bi += self.n_i.process(rng.normal()) * self.cn;
        bq += self.n_q.process(rng.normal()) * self.cn;
        (bi, bq)
    }
}

/// Simple モデルで FM の RF に掛かる磁性体の伝達特性を近似する係数
#[derive(Clone, Copy)]
struct SimpleRf {
    /// 搬送波が飽和で縮んだぶんの S/N の低下 (輝度ノイズの倍率)
    noise_gain: f32,
    /// 相互変調による輝度の揺れの係数 [1/IRE]。クロマの複素包絡線の 2 乗に掛ける
    imd: f32,
    /// 低域変換周波数の 1 サンプルあたりの位相の進み [rad]
    dcu: f32,
}

impl SimpleRf {
    fn new(mag: &MagneticTransfer, tp: &TapeParams, s: &Standard) -> Self {
        use std::f32::consts::TAU;
        let dcu = TAU * tp.color_under_khz * 1e3 / s.fs;
        if mag.is_linear() {
            return Self { noise_gain: 1.0, imd: 0.0, dcu };
        }
        let k_cu = tp.color_under_level.max(0.0) / s.ire.burst.max(1e-3);
        let dev_hz = (tp.fm_white_mhz - tp.fm_sync_mhz).max(0.1) * 1e6;
        let ire_per_hz = (s.ire.white - s.ire.sync) / dev_hz;
        if mag.is_jiles_atherton() {
            // 状態付きの J-A で搬送波を記録して測る。基本波 F(c) は直流 c を重ねると偶関数で縮み
            // (F(c) ≈ F0 - F2 c²)、振幅 b の色を重ねると a ± 2c に (F0 - F(b)) / 4 の側波帯が立つ。
            // 小さい b は J-A の数値の揺れに埋もれるので、b = 0.1 で測って b² に比例させる
            let f0 = mag.carrier_fundamental(0.0).max(0.05);
            let b = k_cu.max(0.1);
            let side = (f0 - mag.carrier_fundamental(b)).abs() / 4.0 * (k_cu / b).powi(2) / f0;
            let imd = 0.5 * side * 2.0 * tp.color_under_khz * 1e3 * ire_per_hz;
            return Self { noise_gain: 1.0 / f0, imd, dcu };
        }
        // 搬送波 (振幅 1) の基本波の振幅 = 飽和後の再生 RF レベル
        const N: usize = 64;
        let fund = (0..N)
            .map(|k| {
                let th = TAU * (k as f32 + 0.5) / N as f32;
                mag.transfer(th.cos()) * th.cos()
            })
            .sum::<f32>()
            * 2.0
            / N as f32;
        // 3 次の相互変調: x = cos a + b cos c を S tanh(x / S) に通すと、a ± 2c に振幅 b² / (4 S²) の側波帯が立つ。
        // 対称な側波帯は AM でリミッタに消されるが、伝送路の傾きで半分ほどが PM になり、
        // 周波数偏移 r · 2 f_cu として復調される
        let sat = mag.saturation();
        let imd = 0.5 * k_cu * k_cu / (4.0 * sat * sat) * 2.0 * tp.color_under_khz * 1e3 * ire_per_hz;
        Self { noise_gain: 1.0 / fund.max(0.05), imd, dcu }
    }
}

/// Simple モデルの信号経路のうち、全ラインで共通の係数とフィルタ (状態は 0)
struct SimplePath {
    ls: usize,
    rec_notch: Biquad,
    rec_lp: Cascade,
    pre: Biquad,
    de: Biquad,
    noise_lp: Cascade,
    sharp: Biquad,
    /// 再生輝度のパラメトリック EQ (無効なら段数 0)
    eq: Cascade,
    c_bp: Cascade,
    c_lp: Cascade,
    cn_lp: Cascade,
    mag: MagneticTransfer,
    rf: SimpleRf,
    sm: SpacingModel,
    luma_noise_norm: f32,
    luma_noise_ire: f32,
    white_clip: f32,
    sync_floor: f32,
    beard_threshold: f32,
    beard_strength: f32,
    delay: i32,
    /// 再生 EQ が想定していないスペーシング [m]
    base_spacing: f32,
    /// クロマノイズの rms (帯域制限の補正込み) [IRE]
    chroma_noise: f32,
    /// 再生クロマの位相誤差の rms [rad]
    phase_noise: f32,
}

/// Simple モデルのラインごとの値と状態
struct SimpleLine {
    rng: Rng,
    base: usize,
    /// トラッキングずれによる輝度ノイズの倍率
    noise_gain: f32,
    spacing: f32,
    /// クロマノイズの rms [IRE]
    cn: f32,
    /// 再生時のクロマの位相誤差の cos, sin (バーストまで)
    cd: f32,
    sd: f32,
    /// `video` サンプルから先 (映像) の cos, sin。色の同期ループの誤差が加わる
    video_cd: f32,
    video_sd: f32,
    video: i32,
    cu_phase: f32,
    beard_left: u32,
}

impl SimpleLine {
    /// 過変調でキャリアが消え、復調出力が黒側へ跳ねる区間を始める
    #[inline(always)]
    fn start_beard(&mut self, p: &SimplePath, pe: f32) {
        if self.beard_left == 0 && pe > p.beard_threshold && self.rng.uniform() < 0.25 * p.beard_strength {
            self.beard_left = 4 + (self.rng.uniform() * 24.0 * p.beard_strength) as u32;
        }
    }

    /// 搬送波とクロマの相互変調: (bi + j bq)² e^{j 2 ω_cu t} の実部に比例する輝度の揺れ
    #[inline(always)]
    fn imd(&mut self, p: &SimplePath, bi: f32, bq: f32) -> f32 {
        self.cu_phase += p.rf.dcu;
        if self.cu_phase > std::f32::consts::TAU {
            self.cu_phase -= std::f32::consts::TAU;
        }
        if p.rf.imd > 0.0 {
            let (s2, c2) = (2.0 * self.cu_phase).sin_cos();
            p.rf.imd * ((bi * bi - bq * bq) * c2 - 2.0 * bi * bq * s2)
        } else {
            0.0
        }
    }

    #[inline(always)]
    fn bearded(&mut self, yd: f32) -> f32 {
        if self.beard_left > 0 {
            self.beard_left -= 1;
            yd * 0.15 - 5.0
        } else {
            yd
        }
    }

    /// 再生クロマを (遅延をつけて) 書き込む
    #[inline(always)]
    fn put_chroma(&self, p: &SimplePath, co: &mut [f32], n: usize, bi: f32, bq: f32) {
        let out_n = n as i32 + p.delay;
        if (0..p.ls as i32).contains(&out_n) {
            let m = out_n as usize;
            let (cd, sd) = if out_n < self.video { (self.cd, self.sd) } else { (self.video_cd, self.video_sd) };
            let (ri, rq) = (bi * cd - bq * sd, bi * sd + bq * cd);
            let km = (m + self.base) & 3;
            co[m] = ri * COS4[km] + rq * SIN4[km];
        }
    }
}

/// 1 ラインを記録・再生する。`co` は 0 で埋めてから渡す
fn simple_line(p: &SimplePath, x: &[f32], mut line: SimpleLine, yo: &mut [f32], co: &mut [f32]) {
    let (mut rec_notch, mut rec_lp, mut pre, mut de, mut noise_lp, mut sharp, mut eq) =
        (p.rec_notch, p.rec_lp, p.pre, p.de, p.noise_lp, p.sharp, p.eq);
    let c_lp = p.c_lp;
    let mut chroma =
        ChromaRec { c_bp: p.c_bp, lp_i: c_lp, lp_q: c_lp, n_i: p.cn_lp, n_q: p.cn_lp, mag: p.mag.clone(), cn: line.cn };
    for n in 0..p.ls {
        let xv = x[n];

        // ---- 輝度 (FM) ----
        let yr = rec_lp.process(rec_notch.process(xv));
        let pe = pre.process(yr).clamp(p.sync_floor, p.white_clip);
        line.start_beard(p, pe);
        let mut noise = noise_lp.process(line.rng.normal())
            * p.luma_noise_norm
            * p.luma_noise_ire
            * line.noise_gain
            * p.rf.noise_gain;
        if line.spacing > 0.0 {
            // その瞬間の搬送波周波数でのスペーシング損失ぶんノイズが増える (白ほど大きい)。
            // 搬送波がノイズに埋もれる先 (−34 dB) は砂嵐と同じなので頭打ちにする
            noise /= p.sm.loss(p.sm.carrier(pe), line.spacing).max(0.02);
        }

        // ---- 色 (低域変換) ----
        let (bi, bq) = chroma.step(xv, (n + line.base) & 3, &mut line.rng);
        line.put_chroma(p, co, n, bi, bq);

        let imd = line.imd(p, bi, bq);
        let yd = line.bearded(de.process(pe + noise + imd));
        yo[n] = eq.process(sharp.process(yd));
    }
}

crate::simd::x8_kernel! {
    /// [`simple_line`] を 8 ライン同時に回す (縦方向 SIMD)。フィルタはレーンで並列に、乱数と分岐はレーンごとに
    /// スカラー版と同じ順序で処理するので、出力はビット単位で一致する
    fn simple_lines_x8(p: &SimplePath, x: &[&[f32]; LANES], lines: &mut [SimpleLine; LANES], ys: &mut [f32], cs: &mut [f32]) {
        use crate::simd::{F32x8, rows_mut};
        let one = |b: &Biquad| Cascade::new(&[*b]).lanes::<F32x8>();
        let (mut rec_notch, mut pre, mut de, mut sharp, mut c_bp) =
            (one(&p.rec_notch), one(&p.pre), one(&p.de), one(&p.sharp), p.c_bp.lanes::<F32x8>());
        let (mut rec_lp, mut noise_lp) = (p.rec_lp.lanes::<F32x8>(), p.noise_lp.lanes::<F32x8>());
        let mut eq = p.eq.lanes::<F32x8>();
        let (mut lp_i, mut lp_q) = (p.c_lp.lanes::<F32x8>(), p.c_lp.lanes::<F32x8>());
        let (mut n_i, mut n_q) = (p.cn_lp.lanes::<F32x8>(), p.cn_lp.lanes::<F32x8>());
        let noise_gain = F32x8::from_fn(|l| lines[l].noise_gain);
        let cn = F32x8::from_fn(|l| lines[l].cn);
        let mut ys = rows_mut(ys, p.ls);
        let cs = rows_mut(cs, p.ls);

        for n in 0..p.ls {
            let xv = F32x8::gather(x, n);

            // ---- 輝度 (FM) ----
            let yr = rec_lp.process(rec_notch.process(xv));
            let pe = pre.process(yr);
            let pe = F32x8::from_fn(|l| pe.0[l].clamp(p.sync_floor, p.white_clip));
            let (mut zy, mut zi, mut zq) = (F32x8::splat(0.0), F32x8::splat(0.0), F32x8::splat(0.0));
            for (l, line) in lines.iter_mut().enumerate() {
                line.start_beard(p, pe.0[l]);
                zy.0[l] = line.rng.normal();
                zi.0[l] = line.rng.normal();
                zq.0[l] = line.rng.normal();
            }
            let mut noise = noise_lp.process(zy)
                * F32x8::splat(p.luma_noise_norm)
                * F32x8::splat(p.luma_noise_ire)
                * noise_gain
                * F32x8::splat(p.rf.noise_gain);
            for (l, line) in lines.iter().enumerate() {
                if line.spacing > 0.0 {
                    noise.0[l] /= p.sm.loss(p.sm.carrier(pe.0[l]), line.spacing).max(0.02);
                }
            }

            // ---- 色 (低域変換) ----
            let cr = F32x8::splat(2.0) * c_bp.process(xv);
            let k: [usize; LANES] = std::array::from_fn(|l| (n + lines[l].base) & 3);
            let bi = lp_i.process(cr * F32x8::from_fn(|l| COS4[k[l]]));
            let bq = lp_q.process(cr * F32x8::from_fn(|l| SIN4[k[l]]));
            let a2 = bi * bi + bq * bq;
            let g = F32x8::from_fn(|l| {
                let a = a2.0[l].sqrt();
                if a > 1e-4 { p.mag.amplitude(a) / a } else { 1.0 }
            });
            let bi = bi * g + n_i.process(zi) * cn;
            let bq = bq * g + n_q.process(zq) * cn;

            let mut imd = F32x8::splat(0.0);
            for (l, line) in lines.iter_mut().enumerate() {
                line.put_chroma(p, cs[l], n, bi.0[l], bq.0[l]);
                imd.0[l] = line.imd(p, bi.0[l], bq.0[l]);
            }
            let yd = de.process(pe + noise + imd);
            let yd = F32x8::from_fn(|l| lines[l].bearded(yd.0[l]));
            eq.process(sharp.process(yd)).scatter(&mut ys, n);
        }
    }
}

impl SimplePath {
    /// 全ラインで共通の係数とフィルタを作る (Fm モデルもフィルタと色の経路はここから使う)
    fn new(tp: &TapeParams, s: &Standard, sm: SpacingModel) -> Self {
        let (fs, ls) = (s.fs, s.line_samples);
        let lv = s.ire;
        let rec_notch = Biquad::notch_at(s.fsc, 1.2, fs);
        let rec_lp = Cascade::butter_lowpass_at(4, tp.luma_bw_mhz * 1e6, fs);
        let pre = Biquad::high_shelf_at(tp.emphasis_mhz * 1e6, tp.emphasis_db, fs);
        let de = Biquad::high_shelf_at(tp.emphasis_mhz * 1e6, -tp.emphasis_db, fs);
        let noise_lp = Cascade::butter_lowpass_at(2, tp.luma_bw_mhz * 1e6, fs);
        let sharp = Biquad::high_shelf_at(2.0e6, tp.sharpness_db, fs);
        let eq = tp.luma_eq.cascade(fs);
        let c_bp = Cascade::new(&[Biquad::bandpass_at(s.fsc, 2.5, fs)]);
        let c_lp = Cascade::butter_lowpass_at(2, tp.chroma_bw_khz * 1e3, fs);
        let cn_lp = Cascade::butter_lowpass_at(2, tp.chroma_bw_khz * 1e3, fs);
        // 色の包絡線の伝達特性。J-A では FM 搬送波がバイアスになり、色は搬送波に対して
        // color_under_level / バースト振幅 の割合で記録される
        let cu_per_ire = tp.color_under_level.max(0.0) / lv.burst.max(1e-3);
        let mag = MagneticTransfer::chroma(
            tp.magnetic_model,
            tp.magnetic_media,
            tp.saturation_ire.max(1.0),
            tp.rf_drive_hc,
            cu_per_ire,
        );
        let rf = SimpleRf::new(&rf_transfer(tp), tp, s);
        // 帯域制限した白色雑音の rms を 1 に戻す係数
        let luma_noise_norm = (0.5 * fs / (tp.luma_bw_mhz * 1e6)).sqrt();
        // VCR の Y/C 遅延の整合: 色の経路 (バンドパス + 低域変換のローパス) の遅れを輝度の経路
        // (ノッチ + ローパス) との差だけ打ち消し、残りの位置ずれは chroma_delay_samples だけにする
        let chroma_path = c_bp.group_delay(s.fsc, fs) + c_lp.group_delay(1e3, fs);
        let luma_path = rec_notch.group_delay(1e3, fs) + rec_lp.group_delay(1e3, fs);
        let delay = tp.chroma_delay_samples - (chroma_path - luma_path).round().max(0.0) as i32;
        Self {
            ls,
            rec_notch,
            rec_lp,
            pre,
            de,
            noise_lp,
            sharp,
            eq,
            c_bp,
            c_lp,
            cn_lp,
            mag,
            rf,
            sm,
            luma_noise_norm,
            luma_noise_ire: tp.luma_noise_ire,
            white_clip: tp.white_clip_ire,
            sync_floor: lv.sync - 20.0,
            beard_threshold: tp.bearding_threshold_ire,
            beard_strength: tp.bearding_strength,
            delay,
            // 余分なスペーシング (再生 EQ が想定していないぶん: ヘッドの汚れ + しわ・目詰まり) の損失。
            // ヘッドアンプのノイズは減らないので、信号が弱まったぶんだけ S/N が落ちる
            // (再生側の AGC/ACC がレベルを戻すとノイズが持ち上がる)
            base_spacing: tp.head_spacing_um.max(0.0) * 1e-6,
            chroma_noise: tp.chroma_noise_ire * (0.5 * fs / (tp.chroma_bw_khz * 1e3)).sqrt(),
            phase_noise: tp.chroma_phase_noise_deg.to_radians(),
        }
    }

    /// ライン l の値と乱数の初期状態 (Simple / Fm モデル共通の乱数の並び)
    fn line(&self, s: &Standard, defects: &DefectTimeline, chroma_phase: &[f32], seed: u64, index: u64, l: usize) -> SimpleLine {
        let (frame, parity) = (index / 2, (index & 1) as u8);
        let sm = &self.sm;
        let mut rng = Rng::derive(seed, index, l as u64, STREAM_PATH);
        // トラッキング (周波数によらない) とスペーシング (周波数ごと) は分けて掛ける
        let noise_gain = 1.0 / defects.rf_track[l];
        let spacing = self.base_spacing + defects.line_spacing[l];
        let cn = self.chroma_noise * noise_gain / sm.loss(sm.f_cu, spacing);
        // 再生時の低域変換クロマの位相誤差 (APC で取り切れない残留分)
        let dphi = rng.normal() * self.phase_noise * (1.0 / defects.rf_level[l]).min(4.0);
        let (cd, sd) = (dphi.cos(), dphi.sin());
        let video_phase = dphi + chroma_phase[l];
        // Fm モデルでは使わないが、同じ乱数の並びにするため引いておく
        let cu_phase = rng.uniform() * std::f32::consts::TAU;
        SimpleLine {
            base: s.line_phase_base(l, frame, parity),
            noise_gain,
            spacing,
            cn,
            cd,
            sd,
            video_cd: video_phase.cos(),
            video_sd: video_phase.sin(),
            video: ((s.burst_end + s.active_start) / 2) as i32,
            cu_phase,
            beard_left: 0,
            rng,
        }
    }
}

/// FM の RF の伝達特性 (搬送波の振幅 = 1 の尺度)
pub(crate) fn rf_transfer(tp: &TapeParams) -> MagneticTransfer {
    MagneticTransfer::rf(tp.magnetic_model, tp.magnetic_media, tp.rf_saturation.max(0.05), tp.rf_drive_hc, tp.ja_solver)
}

impl Default for TapeSim {
    fn default() -> Self {
        Self::new(&NTSC)
    }
}

impl TapeSim {
    pub fn new(s: &Standard) -> Self {
        let n = s.raster_lines * s.line_samples;
        Self {
            y_buf: vec![0.0; n],
            c_buf: vec![0.0; n],
            defects: DefectTimeline::new(s.raster_lines),
            offsets: vec![0.0; s.raster_lines],
            color_lock: 0.0,
            chroma_phase: vec![0.0; s.raster_lines],
            jitter_state: 0.0,
            chroma_lag: 0.0,
            v_state: 0.0,
            v_next: None,
            prev_y: vec![0.0; n],
            prev_c: vec![0.0; n],
            prev_skew: Vec::new(),
            prev_parity: None,
            scan: None,
            tracking: Vec::new(),
            tape_speed: TapeSpeed::default(),
        }
    }
}

impl TapeSim {
    /// 次に処理するフィールドの走査の状態 (特殊再生)。None で通常再生に戻す
    pub fn set_scan(&mut self, scan: Option<TapeScan>) {
        self.scan = scan;
    }

    /// トラッキングのずれによるラインごとの RF レベル ([`tracking::rf_profile`])。空ならずれなし
    pub fn set_tracking(&mut self, rf: &[f32]) {
        self.tracking.clear();
        self.tracking.extend_from_slice(rf);
    }

    /// 録画時のテープ速度
    pub fn set_tape_speed(&mut self, speed: TapeSpeed) {
        self.tape_speed = speed;
    }

    /// 走査とトラッキングによる RF レベルと、走査が踏むトラックを、欠陥のタイムラインに渡す
    fn plan_rf(&mut self, s: &Standard, parity: u8) {
        self.defects.scan_tracks = self.scan.as_ref().map_or_else(Vec::new, |q| q.tracks(s, parity));
        let out = &mut self.defects.scan_rf;
        out.clear();
        match &self.scan {
            Some(s) => {
                out.extend_from_slice(&s.rf);
                out.iter_mut().zip(&self.tracking).for_each(|(o, t)| *o *= t);
            }
            None => out.extend_from_slice(&self.tracking),
        }
    }

    /// 1 フィールドを記録・再生する。`field.separate` が立っていれば Y/C を分けたまま (S 映像) 出力する
    pub fn process(&mut self, field: &mut Field, tp: &TapeParams, tr: &TransportParams, seed: u64) {
        if self.y_buf.len() != field.data.len() {
            let (scan, tracking) = (self.scan.take(), std::mem::take(&mut self.tracking));
            *self = Self { scan, tracking, tape_speed: self.tape_speed, ..Self::new(field.std) };
        }
        self.plan_rf(field.std, field.parity);
        let sm = SpacingModel::new(tp, field.std);
        // 欠陥のタイムラインを進める (音声も同じ設定・シードで同じ欠陥を再生する)。
        // ドロップアウトはスペーシングの急な広がり。Fm モデルでは RF の損失として FM 復調に通す
        self.defects.step(&defect_config(tp, tr, self.tape_speed, field.std), seed, field.index, field.parity);
        self.lock_color(field.std, field.parity, tp);
        self.signal_path(field, tp, seed, &sm);
        self.apply_dropouts(field, tp, seed, &sm);
        self.transport(field, tp, tr, seed);
    }

    /// 色の同期ループを 1 フィールドぶん進めて、ラインごとの位相誤差を求める
    fn lock_color(&mut self, s: &Standard, parity: u8, tp: &TapeParams) {
        let drift = std::f32::consts::TAU * tp.chroma_lock_error_hz * s.line_time();
        let mut phase = self.color_lock;
        for l in 0..s.raster_lines {
            phase = step_color_lock(phase, burst_quality(self.defects.rf_level[l]), drift, tp.chroma_lock_lines);
            self.chroma_phase[l] = phase;
        }
        // 次のフィールドはストリームの続きから始まる
        self.color_lock = self.chroma_phase[s.stream_lines(parity).min(s.raster_lines) - 1];
    }

    fn signal_path(&mut self, field: &Field, tp: &TapeParams, seed: u64, sm: &SpacingModel) {
        let s = field.std;
        let ls = s.line_samples;
        let lv = s.ire;
        let path = SimplePath::new(tp, s, *sm);
        let index = field.index;
        let defects = &self.defects;
        let fm = (tp.luma_model == LumaModel::Fm).then(|| {
            FmChannel::new(&FmConfig {
                fs: s.fs,
                f_sync_hz: tp.fm_sync_mhz * 1e6,
                f_white_hz: tp.fm_white_mhz * 1e6,
                levels: lv,
                channel_bw_hz: tp.fm_channel_mhz * 1e6,
                luma_bw_hz: tp.luma_bw_mhz * 1e6,
                noise: tp.fm_noise.max(0.0),
                color_under_hz: tp.color_under_khz * 1e3,
                color_under_level: tp.color_under_level.max(0.0),
                mag: rf_transfer(tp),
                writing_speed: tp.writing_speed_mps,
                extra_spacing: tp.head_spacing_um * 1e-6,
                ja_oversample: tp.ja_oversample.factor(),
            })
        });
        let drops = &defects.drops;
        let (rf_track, line_spacing) = (&defects.rf_track, &defects.line_spacing);
        let (de, sharp, eq) = (path.de, path.sharp, path.eq);
        let chroma_phase = &self.chroma_phase;

        if let Some(fm) = &fm {
            // ---- Fm モデル: 記録する輝度と色をラインごとに作り、FM の伝送は 8 ラインずつまとめて回す ----
            let x8 = crate::simd::x8();
            self.y_buf.par_chunks_mut(LANES * ls).zip(self.c_buf.par_chunks_mut(LANES * ls)).enumerate().for_each(
                |(g, (ys, cs))| {
                    let nl = ys.len() / ls;
                    let l0 = g * LANES;
                    let mut rec = vec![0f32; nl * ls];
                    let mut cu_i = vec![0f32; nl * ls];
                    let mut cu_q = vec![0f32; nl * ls];
                    let mut rngs: Vec<Rng> = Vec::with_capacity(nl);
                    for k in 0..nl {
                        let l = l0 + k;
                        let r = k * ls..(k + 1) * ls;
                        let (co, rec, cu_i, cu_q) = (&mut cs[r.clone()], &mut rec[r.clone()], &mut cu_i[r.clone()], &mut cu_q[r]);
                        let x = field.line(l);
                        let line = path.line(s, defects, chroma_phase, seed, index, l);
                        let (mut rng, base, cn) = (line.rng.clone(), line.base, line.cn);
                        let (mut rec_notch, mut rec_lp, mut pre) = (path.rec_notch, path.rec_lp, path.pre);
                        let mut chroma = ChromaRec {
                            c_bp: path.c_bp,
                            lp_i: path.c_lp,
                            lp_q: path.c_lp,
                            n_i: path.cn_lp,
                            n_q: path.cn_lp,
                            mag: path.mag.clone(),
                            cn,
                        };
                        co.fill(0.0);
                        for n in 0..ls {
                            let xv = x[n];
                            let yr = rec_lp.process(rec_notch.process(xv));
                            rec[n] = pre.process(yr).clamp(lv.sync - 20.0, tp.white_clip_ire);
                            let (bi, bq) = chroma.step(xv, (n + base) & 3, &mut rng);
                            cu_i[n] = bi;
                            cu_q[n] = bq;
                            line.put_chroma(&path, co, n, bi, bq);
                        }
                        rngs.push(rng);
                    }
                    if x8 && nl == LANES {
                        let mut rngs: [Rng; LANES] = rngs.try_into().unwrap_or_else(|_| unreachable!());
                        let amp: [f32; LANES] = std::array::from_fn(|k| rf_track[l0 + k]);
                        let lsp: [f32; LANES] = std::array::from_fn(|k| line_spacing[l0 + k]);
                        let dr: [&[Dropout]; LANES] = std::array::from_fn(|k| drops[l0 + k].as_slice());
                        fm.process_lines_x8(ls, &rec, &cu_i, &cu_q, &amp, &lsp, &dr, &mut rngs, ys);
                        de_sharp_x8(&de, &sharp, &eq, ys, ls);
                    } else {
                        for (k, rng) in rngs.iter_mut().enumerate() {
                            let l = l0 + k;
                            let r = k * ls..(k + 1) * ls;
                            let yo = &mut ys[r.clone()];
                            fm.process_line(&rec[r.clone()], &cu_i[r.clone()], &cu_q[r], rf_track[l], line_spacing[l], &drops[l], rng, yo);
                            let (mut de, mut sharp, mut eq) = (de, sharp, eq);
                            for v in yo.iter_mut() {
                                *v = eq.process(sharp.process(de.process(*v)));
                            }
                        }
                    }
                },
            );
            return;
        }

        // ---- Simple モデル: 8 ラインずつまとめて回す (端数のラインは 1 本ずつ) ----
        let new_line = |l: usize| path.line(s, defects, chroma_phase, seed, index, l);
        debug_assert!(fm.is_none());

        let x8 = crate::simd::x8();
        self.y_buf.par_chunks_mut(LANES * ls).zip(self.c_buf.par_chunks_mut(LANES * ls)).enumerate().for_each(
            |(g, (ys, cs))| {
                let nl = ys.len() / ls;
                let l0 = g * LANES;
                cs.fill(0.0);
                if x8 && nl == LANES {
                    let mut lines: [SimpleLine; LANES] = std::array::from_fn(|k| new_line(l0 + k));
                    let x: [&[f32]; LANES] = std::array::from_fn(|k| field.line(l0 + k));
                    simple_lines_x8(&path, &x, &mut lines, ys, cs);
                } else {
                    for (k, (yo, co)) in ys.chunks_mut(ls).zip(cs.chunks_mut(ls)).enumerate() {
                        simple_line(&path, field.line(l0 + k), new_line(l0 + k), yo, co);
                    }
                }
            },
        );
    }

    /// ドロップアウトの再生側の処理。
    ///
    /// - RF レベルが DOC のしきい値 (中心搬送波で `doc_threshold_db`) より落ちたところは RF の欠落として検出し、
    ///   DOC が有効なら 1H 前のラインで置き換え、色は止める
    /// - しきい値より浅いところは検出されず、そのまま再生される: Fm モデルでは RF の損失がすでに復調に効いている
    ///   (白い部分だけノイズ・黒い筋が出る)。Simple モデルでは搬送波周波数ごとのノイズの増加で近似する。
    ///   低域変換クロマは損失のぶん薄くなる
    /// - 深いのに補償しないときは、FM 復調器がノイズのゼロ交差を拾った砂嵐になる (Fm モデルでは計算済み)
    fn apply_dropouts(&mut self, field: &Field, tp: &TapeParams, seed: u64, sm: &SpacingModel) {
        let ls = field.std.line_samples;
        let fm = tp.luma_model == LumaModel::Fm;
        for l in 0..field.std.raster_lines {
            if self.defects.drops[l].is_empty() {
                continue;
            }
            let mut rng = Rng::derive(seed, field.index, l as u64, STREAM_DROPOUT_NOISE);
            let rf = self.defects.rf_level[l];
            for &(start, end, depth) in &self.defects.drops[l] {
                let level = rf * sm.loss(sm.f_mid, depth);
                let detected = -20.0 * level.max(1e-9).log10() >= tp.doc_threshold_db;
                let cu_loss = sm.loss(sm.f_cu, depth);
                for n in start..end {
                    let i = l * ls + n;
                    if detected {
                        if tp.dropout_compensation && l > 0 {
                            self.y_buf[i] = self.y_buf[i - ls];
                        } else if !fm {
                            // RF が途切れると FM 復調器はリミッタ雑音を出す (白っぽいスパークル)
                            self.y_buf[i] = 75.0 + 30.0 * rng.normal();
                        }
                        self.c_buf[i] = 0.0;
                    } else {
                        if !fm {
                            let gain = 1.0 / sm.loss(sm.carrier(self.y_buf[i]), depth).max(0.02);
                            self.y_buf[i] += tp.luma_noise_ire * (gain - 1.0) * rng.normal();
                        }
                        self.c_buf[i] *= cu_loss;
                    }
                }
            }
        }
    }

    /// 走行系の時間軸誤差を求める: ラインごとのずれを `self.offsets` に書き、ヘッド切替の位置と垂直揺れの遅れを返す
    fn transport_plan(&mut self, s: &'static Standard, index: u64, parity: u8, tr: &TransportParams, seed: u64) -> TransportPlan {
        let mut rng = Rng::derive(seed, index, 0, STREAM_TRANSPORT);
        let rl = s.raster_lines;
        let rho = tr.jitter_correlation.clamp(0.0, 0.999);
        let innov = tr.jitter_samples * (1.0 - rho * rho).sqrt();
        // ヘッド切替は次のフィールドの垂直同期の少し前 (有効映像の下端) のライン途中で起き、
        // そこから先は次のヘッドの信号になる (VHS の規格は垂直同期の 6.5H 前)
        let active_end = s.active_raster_index(parity) + s.field_lines;
        let line = match &self.scan {
            // 特殊再生ではドラムの速度補正で 1 走査のライン数が変わり、切替の位置も動く
            Some(scan) => scan.head_switch,
            None => active_end.saturating_sub(tr.head_switch_lines),
        };
        let nominal = line as f32 + 0.5;
        let at = (nominal + SWITCH_WANDER * rng.normal()).max(0.0);
        let hs_start = (at as usize).min(rl);
        let hs_from = (at.fract() * s.line_samples as f32) as usize;
        let heads = [HeadTiming::new(tr, seed, index), HeadTiming::new(tr, seed, index + 1)];
        let pass_lines = 0.5 * s.frame_total_lines as f32;
        // ライン l を今のヘッド (0) / 次のヘッド (1) で再生したときのヘッドの時間軸のずれ
        let head_offset = |l: usize, next: usize| heads[next].offset((l as f32 - nominal) / pass_lines + (1 - next) as f32);
        let mut hs_offset = 0.0;
        // 垂直揺れ: フィールド単位で同期ごと信号全体が遅れる (整数ライン)。受像機は垂直同期に追従するので
        // 画面全体が上下に揺れる。進む側には動かせない (もう出力した前のフィールドに垂直同期が入ってしまう) ので
        // 遅れだけにし、有効映像がバッファに収まる範囲に抑える
        // 遅れが変わるのはヘッド切替のところ (次のヘッドの信号から)。ここで変えれば垂直同期のパルス列は切れない
        self.v_state = 0.7 * self.v_state + rng.normal() * tr.vertical_jitter * 0.714;
        let next = (self.v_state.abs().round() as usize).min(s.raster_slack(1 - parity));
        let v_cur = self.v_next.replace(next).unwrap_or(next).min(s.raster_slack(parity)) as isize;
        let v_next = next as isize;

        for l in 0..rl {
            self.jitter_state = rho * self.jitter_state + innov * rng.normal();
            let t = (index as f32 / s.field_rate) + l as f32 * s.line_time();
            let mut off = self.jitter_state + tr.wow_samples * (2.0 * std::f32::consts::PI * tr.wow_hz * t).sin();
            off += tr.skew_samples * (-(l as f32) / 10.0).exp();
            let rf = self.defects.rf_level[l];
            // 特殊再生やトラッキングのずれでヘッドがトラックを少し外しただけなら、リミッタが効いて同期は乱れない
            let loss = if self.scan.is_some() || !self.tracking.is_empty() { (1.0 - rf) * (1.0 - rf) } else { 1.0 - rf };
            off += loss * 6.0 * rng.normal();
            if let Some(skew) = self.scan.as_ref().and_then(|s| s.skew.get(l)) {
                off += skew;
            }
            if l == hs_start {
                hs_offset = off + head_offset(l, 1);
            }
            self.offsets[l] = off + head_offset(l, usize::from(l > hs_start));
        }
        let c_cur = self.chroma_lag;
        let lag = c_cur - (heads[1].offset(0.0) - heads[0].offset(1.0));
        let c_next = lag - 4.0 * (lag / 4.0).round();
        self.chroma_lag = c_next;
        TransportPlan { hs_start, hs_from, hs_offset, c_cur, c_next, v_cur, v_next }
    }

    /// このデッキが出す信号の [`Field::chroma_skew`]。`before` は録画した信号の値 (ダビングの前の世代のぶん)。
    /// ヘッド切替のラインの途中で変わるずれは副搬送波の周期の倍数だけ違うので、ラインの頭の値だけでよい
    fn chroma_skew(&self, s: &Standard, plan: &TransportPlan, before: &[f32]) -> Vec<f32> {
        let recorded = |src: isize| -> f32 {
            let (from, at) = match self.prev_parity {
                Some(pp) if src < 0 => (self.prev_skew.as_slice(), src + s.stream_lines(pp) as isize),
                _ => (before, src.clamp(0, s.raster_lines as isize - 1)),
            };
            usize::try_from(at).ok().and_then(|i| from.get(i)).copied().unwrap_or(0.0)
        };
        (0..s.raster_lines)
            .map(|l| {
                let (v, lag) = if l > plan.hs_start { (plan.v_next, plan.c_next) } else { (plan.v_cur, plan.c_cur) };
                recorded(l as isize - v) + self.offsets[l] + lag
            })
            .collect()
    }

    /// ヘッド切替の瞬間の FM 搬送波の位相の飛びが、復調・ディエンファシス後の輝度に出すパルス。
    /// 切替のサンプルから先に足す。飛びの大きさは 2 本のヘッドの再生信号の間で決まりがなく、毎回違う。
    /// 輝度のモデルや GPU によらず同じ波形になるように、中間の明るさを再生しているものとして計算する
    fn head_switch_click(s: &Standard, index: u64, tp: &TapeParams, tr: &TransportParams, seed: u64) -> Vec<f32> {
        if tr.head_switch_noise <= 0.0 {
            return Vec::new();
        }
        let fm = FmChannel::new(&FmConfig {
            fs: s.fs,
            f_sync_hz: tp.fm_sync_mhz * 1e6,
            f_white_hz: tp.fm_white_mhz * 1e6,
            levels: s.ire,
            channel_bw_hz: tp.fm_channel_mhz * 1e6,
            luma_bw_hz: tp.luma_bw_mhz * 1e6,
            noise: 0.0,
            color_under_hz: tp.color_under_khz * 1e3,
            color_under_level: 0.0,
            mag: MagneticTransfer::new(crate::params::MagneticModel::Linear, 1.0),
            writing_speed: tp.writing_speed_mps,
            extra_spacing: 0.0,
            ja_oversample: fm::OVERSAMPLE,
        });
        let mut rng = Rng::derive(seed, index, 0, STREAM_HEAD_CLICK);
        let jump = (rng.uniform() - 0.5) * std::f32::consts::TAU;
        let mut out = vec![0f32; SWITCH_CLICK_LEN];
        fm.switch_click(0.5 * (s.ire.black + s.ire.white), jump, &mut out);
        let mut de = Biquad::high_shelf_at(tp.emphasis_mhz * 1e6, -tp.emphasis_db, s.fs);
        let mut sharp = Biquad::high_shelf_at(2.0e6, tp.sharpness_db, s.fs);
        let mut eq = tp.luma_eq.cascade(s.fs);
        for v in &mut out {
            *v = eq.process(sharp.process(de.process(*v))) * tr.head_switch_noise;
        }
        out
    }

    fn transport(&mut self, field: &mut Field, tp: &TapeParams, tr: &TransportParams, seed: u64) {
        let s = field.std;
        let (rl, ls, lv) = (s.raster_lines, s.line_samples, s.ire);
        let TransportPlan { hs_start, hs_from, hs_offset, c_cur, c_next, v_cur, v_next } = self.transport_plan(s, field.index, field.parity, tr, seed);
        let click = Self::head_switch_click(s, field.index, tp, tr, seed);
        let plan = TransportPlan { hs_start, hs_from, hs_offset, c_cur, c_next, v_cur, v_next };
        let skew = self.chroma_skew(s, &plan, &field.chroma_skew);
        self.prev_skew = std::mem::replace(&mut field.chroma_skew, skew);
        let offsets = &self.offsets;
        let (y_buf, c_buf) = (&self.y_buf, &self.c_buf);
        // 前のフィールドの再生信号のうち、ストリームでこのフィールドの直前に来るライン
        let prev = self.prev_parity.map(|pp| (s.stream_lines(pp), &self.prev_y, &self.prev_c));
        let separate = field.separate;
        // S 映像なら C も同じ時間軸誤差で別に書き出す
        let mut c_dummy = Vec::new();
        let c_out = if separate { &mut field.chroma } else { &mut c_dummy };
        let c_chunks: Vec<Option<&mut [f32]>> = if separate {
            c_out.chunks_mut(ls).map(Some).collect()
        } else {
            (0..rl).map(|_| None).collect()
        };
        field.data.par_chunks_mut(ls).zip(c_chunks.into_par_iter()).enumerate().for_each(|(l, (out, c_out))| {
            // 遅れ v [ライン] の (Y, C) のライン
            let source = |v: isize| -> (&[f32], &[f32]) {
                let src = l as isize - v;
                if src < 0 {
                    match prev {
                        Some((pn, py, pc)) if pn as isize + src >= 0 => {
                            let b = (pn as isize + src) as usize * ls;
                            (&py[b..b + ls], &pc[b..b + ls])
                        }
                        _ => (&y_buf[..ls], &c_buf[..ls]),
                    }
                } else {
                    // ストリームの先 (次のフィールド) はまだないので最後のラインを繰り返す
                    let b = (src as usize).min(rl - 1) * ls;
                    (&y_buf[b..b + ls], &c_buf[b..b + ls])
                }
            };
            // 輝度を offset、色を offset + lag だけずらして書く
            let render = |v: isize, offset: f32, lag: f32, out: &mut [f32], c_out: Option<&mut [f32]>| {
                let (ys, cs) = source(v);
                if separate {
                    fractional_shift(ys, out, offset, lv.blank);
                } else if lag != 0.0 {
                    let mut c_buf = [0f32; MAX_LINE_SAMPLES];
                    fractional_shift(ys, out, offset, lv.blank);
                    fractional_shift(cs, &mut c_buf[..ls], offset + lag, 0.0);
                    for (o, c) in out.iter_mut().zip(&c_buf) {
                        *o += c;
                    }
                } else {
                    let mut comp_buf = [0f32; MAX_LINE_SAMPLES];
                    let comp = &mut comp_buf[..ls];
                    for n in 0..ls {
                        comp[n] = ys[n] + cs[n];
                    }
                    fractional_shift(comp, out, offset, lv.blank);
                }
                if let Some(c_out) = c_out {
                    fractional_shift(cs, c_out, offset + lag, 0.0);
                }
            };
            let mut c_out = c_out;
            let (v, lag) = if l > hs_start { (v_next, c_next) } else { (v_cur, c_cur) };
            render(v, offsets[l], lag, out, c_out.as_deref_mut());
            if l == hs_start && hs_from < ls {
                // ヘッド切替: ライン途中から次のヘッドの信号になる。TBC や受像機が次の同期を見るまで、ずれは直せない
                let (mut y2, mut c2) = ([0f32; MAX_LINE_SAMPLES], [0f32; MAX_LINE_SAMPLES]);
                render(v_next, hs_offset, c_next, &mut y2[..ls], separate.then_some(&mut c2[..ls]));
                out[hs_from..].copy_from_slice(&y2[hs_from..ls]);
                if let Some(c_out) = c_out {
                    c_out[hs_from..].copy_from_slice(&c2[hs_from..ls]);
                }
                for (v, d) in out[hs_from..].iter_mut().zip(&click) {
                    *v += d;
                }
            }
        });
        // 次のフィールドのために今の再生信号を取っておく (作業領域と入れ替えるだけ)
        std::mem::swap(&mut self.y_buf, &mut self.prev_y);
        std::mem::swap(&mut self.c_buf, &mut self.prev_c);
        self.prev_parity = Some(field.parity);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ノイズ帯の中で色の位相がずれ、抜けたあと `chroma_lock_lines` の時定数で 0 へ戻る。
    /// 欠陥がなければ誤差は出ない
    #[test]
    fn color_lock_drifts_in_a_noise_band_and_recovers() {
        let s = &NTSC;
        let tp = TapeParams { chroma_lock_error_hz: 200.0, chroma_lock_lines: 18.0, ..Default::default() };
        let mut sim = TapeSim::new(s);
        sim.defects.rf_level.fill(1.0);
        sim.lock_color(s, 0, &tp);
        assert!(sim.chroma_phase.iter().all(|&p| p == 0.0));

        sim.defects.rf_level[60..90].fill(0.02);
        sim.lock_color(s, 1, &tp);
        let p: Vec<f32> = sim.chroma_phase.iter().map(|v| v.to_degrees()).collect();
        // 30 ライン × 360° × 200 Hz × 63.6 µs = 137°
        assert!(p[59] == 0.0 && (p[89] - 137.0).abs() < 2.0, "{} {}", p[59], p[89]);
        // sin の検出では tan(φ/2) が指数で減る
        let half = |v: f32| (v.to_radians() / 2.0).tan();
        let fall = (half(p[89]) / half(p[107])).ln();
        assert!((fall - 1.0).abs() < 0.1, "fall {fall}");
        assert_eq!(sim.color_lock, sim.chroma_phase[s.stream_lines(1) - 1]);
        assert_eq!(p[s.stream_lines(1) - 1], 0.0);
    }

    /// ヘッド切替で時間軸が飛ぶ量は、張力のぶんは毎回同じ向き、取付位置のぶんはフィールドごとに逆になる。
    /// 走査の間は張力のぶんだけ直線で戻り、フィールドの境目では飛ばない
    #[test]
    fn head_switch_steps_the_time_base() {
        let s = &NTSC;
        let tr = TransportParams {
            jitter_samples: 0.0,
            head_switch_offset: 12.0,
            head_switch_alternate: 6.0,
            ..Default::default()
        };
        let mut sim = TapeSim::new(s);
        sim.defects.rf_level.fill(1.0);
        let mut last: Option<f32> = None;
        for index in 0..6u64 {
            let parity = (index & 1) as u8;
            let plan = sim.transport_plan(s, index, parity, &tr, 1);
            let off = &sim.offsets;
            assert_eq!(plan.hs_start, s.active_raster_index(parity) + s.field_lines - tr.head_switch_lines);
            assert!((plan.hs_from as f32 / s.line_samples as f32 - 0.5).abs() < 0.15, "{}", plan.hs_from);
            let jump = plan.hs_offset - off[plan.hs_start];
            let want = if parity == 0 { 12.0 - 6.0 } else { 12.0 + 6.0 };
            // 色は副搬送波の周期の倍数だけ飛ぶ
            let c_jump = jump + plan.c_next - plan.c_cur;
            assert!((c_jump / 4.0 - (c_jump / 4.0).round()).abs() < 0.01 && plan.c_next.abs() <= 2.01, "chroma {c_jump}");
            assert!((jump - want).abs() < 0.01, "field {index}: {jump}");
            assert!((off[plan.hs_start + 1] - plan.hs_offset).abs() < 0.1);
            if let Some(v) = last {
                assert!((off[0] - v).abs() < 0.1, "field {index}: {v} -> {}", off[0]);
            }
            last = Some(off[s.stream_lines(parity) - 1]);
        }
    }

    /// 切替のパルスは短く、フィールドごとに形が変わる。量を 0 にすると出ない
    #[test]
    fn head_switch_click_is_short() {
        let s = &NTSC;
        let (tp, mut tr) = (TapeParams::default(), TransportParams::default());
        let peak = |v: &[f32]| v.iter().fold(0f32, |m, x| m.max(x.abs()));
        let mut peaks: Vec<f32> = Vec::new();
        for index in 0..32 {
            let c = TapeSim::head_switch_click(s, index, &tp, &tr, 1);
            let (head, tail) = (peak(&c[..40]), peak(&c[120..]));
            eprintln!("{index}: peak {head:.1} IRE, tail {tail:.2} IRE, {:?}", c[..24].iter().map(|v| v.round() as i32).collect::<Vec<_>>());
            assert!(tail < 2.0 && head < 400.0, "field {index}: {head} / {tail}");
            peaks.push(head);
        }
        peaks.sort_by(f32::total_cmp);
        assert!(peaks[16] > 10.0 && peaks[31] > 2.0 * peaks[4], "{peaks:?}");
        tr.head_switch_noise = 0.0;
        assert!(TapeSim::head_switch_click(s, 0, &tp, &tr, 1).is_empty());
    }

    /// 音声が読む欠陥のタイムラインは、映像の `TapeSim` が実際に使ったものと同じになる
    #[test]
    fn audio_reader_sees_what_tapesim_used() {
        let mut tp = TapeParams::default();
        tp.dropout_rate = 0.02;
        tp.crease_rate = 600.0;
        tp.head_clog_rate = 300.0;
        let mut tr = TransportParams::default();
        tr.tracking_error = 0.6;
        let seed = 42;
        let std: &'static Standard = &NTSC;
        let cfg = defect_config(&tp, &tr, TapeSpeed::Sp, std);
        let mut sim = TapeSim::new(std);
        let mut field = Field::new(std);
        let mut reader = DefectReader::new(cfg, seed, 0, 1.0);
        let mut seen_drop = false;
        for i in 0..60u64 {
            field.set_index(i);
            sim.process(&mut field, &tp, &tr, seed);
            // フィールド i の各ラインの中ほどの時刻で、音声側と映像側の RF レベルを比べる
            for l in (0..std.raster_lines).step_by(13) {
                let t = (i as f64 + (l as f64 + 0.5) / std.raster_lines as f64) / std.field_rate as f64;
                let st = reader.at(t, 0.0);
                assert_eq!(st.rf, sim.defects.rf_level[l], "field {i} line {l}");
                seen_drop |= !sim.defects.drops[l].is_empty();
            }
        }
        assert!(seen_drop);
    }
}
