//! テープ媒体の欠陥のタイムライン (映像と音声で共有する)。
//!
//! 映像も音声も同じテープに記録されているので、トラッキングずれ・しわ・ヘッド目詰まり・
//! ドロップアウトは両方に同じ時刻に効く。この欠陥の履歴をフィールド単位で決定的に生成し
//! (`seed` とフィールド番号だけで決まり、乱数の系列は共有しない)、映像の `TapeSim` と
//! 音声の `AudioProcessor` がそれぞれ同じ設定・同じシードから同じタイムラインを再生する。
//!
//! 1 フィールドぶんの状態は、ラインごとの
//! - `rf_track`: トラッキングずれによる RF レベル (周波数によらない、1 = 正常)
//! - `line_spacing`: しわ・目詰まりでヘッドが浮いた量 [m]
//! - `rf_level`: 上の 2 つから決まる実効の RF レベル (中心搬送波)
//! - `drops`: ドロップアウトの区間とスペーシング
//!
//! で、時刻 (フィールド内の位置) からラインを引けば、そのときのテープの状態が分かる。
//!
//! ドロップアウトと縦傷は、画面のラインごとの乱数ではなくテープの上に置いた 2 次元の傷で、ヘッドがトラックに沿って
//! 横切った断面が区間になる。1 走査で読むのは 1 トラックで、隣のトラックは長手方向に α [H] ずれている
//! ([`DefectConfig::track_shift`]) ので、
//! - トラックより大きい傷は、次のフィールドでも α ラインだけ下に出る
//! - 1H の記録長より長い傷は、次のラインの頭へ続く
//! - テープの走行方向の傷 (縦傷) は、どのトラックでも同じ高さを横切るので、画面の同じ高さに出続ける
//!
//! 傷はトラック番号ごとの乱数で置く。どのフィールドからでも、前のフィールドを再生せずに同じ傷が求まる。

use rarvs_fm_core::head;
use rarvs_core::rng::Rng;

/// ドロップアウトの区間: [開始, 終了) [サンプル] と、その間のスペーシング [m]
pub use crate::Dropout;

const STREAM_DROPOUT: u64 = 2;
const STREAM_DAMAGE: u64 = 5;
const STREAM_SCRATCH: u64 = 0x5343_5254;
const STREAM_SCRATCH_TRACK: u64 = 0x5343_5255;

/// 傷の大きさの分布 (対数正規) の σ。実測の欠落長 (10〜90% 点で 18 倍) に合わせた
const FLAW_SIGMA: f32 = 0.9;
/// 傷のトラック方向の長さ / トラックを横切る方向の長さ
const FLAW_ASPECT: f32 = 2.2;
/// 傷が中心から何トラック外れるまで、いちばん深いところを読むか (0.5 = トラックの端まで)。
/// 端に掛かっただけの傷は振幅の一部しか落とさないので、トラックの半幅より小さい
const FLAW_REACH: f32 = 0.35;
/// 1 つの傷が掛かるトラック数の上限 (片側)
const FLAW_MAX_TRACKS: f32 = 4.0;
/// RF が落ちるほど浅い傷まで欠落になる: RF 0 での個数の増え方と、長さの伸び方
const WEAK_RF_COUNT: f32 = 30.0;
const WEAK_RF_LENGTH: f32 = 2.0;
/// 1 ラインあたりの欠落の上限
const MAX_PER_LINE: f32 = 3.0;
/// 断面 (中心が深く縁が浅い) を区間に分ける刻み [サンプル] と、区間数の上限
const PROFILE_STEP: f32 = 10.0;
const PROFILE_STEPS: usize = 9;

/// 縦傷がトラックに沿って占める長さ [H] の中央値と、対数正規の σ
const SCRATCH_LENGTH: f32 = 0.08;
const SCRATCH_SIGMA: f32 = 0.7;
/// 縦傷の位置のトラックごとのばらつき [H]
const SCRATCH_WANDER: f32 = 0.2;
/// 縦傷が 1 フィールドに上下へ動く量の上限 [H]
const SCRATCH_SLOPE: f32 = 0.01;

/// しわの中心でテープが浮く量 [m]。VHS の中心搬送波でおよそ −30 dB
const CREASE_SPACING: f32 = 0.85e-6;
/// 目詰まりでヘッドのギャップに付いた汚れの厚み [m] (ひどい側 / 軽い側の範囲)
const CLOG_SPACING_FULL: f32 = 0.95e-6;
const CLOG_SPACING_PARTIAL: (f32, f32) = (0.2e-6, 0.7e-6);
/// 固定ヘッドが読むテープの端に対応する走査の最初のライン数
const EDGE_LINES: usize = 8;
/// ノイズバーの高さ [ライン]
const BAR_HEIGHT: f32 = 24.0;

/// 欠陥の生成に必要な設定 (映像のテープ設定から写し取る)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DefectConfig {
    pub raster_lines: usize,
    pub line_samples: usize,
    pub field_rate: f32,
    /// トラッキングずれ (0..1)
    pub tracking_error: f32,
    /// ノイズバーの移動速度 [ライン/フィールド]
    pub tracking_speed: f32,
    /// しわの発生頻度 [回/分]
    pub crease_rate: f32,
    /// 1 回のしわが続く長さ [フィールド]
    pub crease_fields: f32,
    /// ヘッド目詰まりの発生頻度 [回/分]
    pub head_clog_rate: f32,
    /// 縦傷 (テープの走行方向の傷) の発生頻度 [回/分]
    pub scratch_rate: f32,
    /// 1 本の縦傷が続く長さ [フィールド]
    pub scratch_fields: f32,
    /// 1 ラインあたりのドロップアウト発生確率
    pub dropout_rate: f32,
    /// ドロップアウト平均長 (半値幅) [サンプル]
    pub dropout_length: f32,
    /// ドロップアウトの浮きの目安 [µm]
    pub dropout_depth_um: f32,
    /// 書き込み速度 [m/s]
    pub writing_speed_mps: f32,
    /// 搬送波の中心周波数 [Hz] (RF レベルの目安)
    pub f_mid_hz: f32,
    /// 隣り合うトラックの長手方向のずれ α [H]。次のトラックでは同じ傷がこのぶん下のラインに出る
    pub track_shift: f32,
    /// トラックピッチ [µm]
    pub track_pitch_um: f32,
}

/// 固定ヘッドが読む傷: (始まり [0,1)、終わり、スペーシング [m])。時刻はフィールド内の位置
type TapeFlaw = (f32, f32, f32);

#[derive(Clone, Debug)]
pub struct DefectTimeline {
    pub rf_track: Vec<f32>,
    pub line_spacing: Vec<f32>,
    /// `line_spacing` のうち、テープ表面のしわによるぶん (回転ヘッドだけの目詰まりを含まない)。
    /// 固定ヘッドのリニア音声トラックにも効く
    pub crease_spacing: Vec<f32>,
    pub rf_level: Vec<f32>,
    /// ドロップアウトと縦傷。1 つの傷の断面を深さの違う数区間に分けてある (区間は隣り合い、重ならない)
    pub drops: Vec<Vec<Dropout>>,
    /// このトラックに中心がある傷。同じ傷は隣のトラックの `drops` にも出るが、ここには 1 回しか出ない
    tape_flaws: Vec<TapeFlaw>,
    /// 走査の始まり (固定ヘッドの読むテープの端) に掛かる縦傷のスペーシング [m]
    edge_scratch: f32,
    /// 特殊再生でヘッドが各ラインに読むもの: (トラック番号, そのトラックの何ライン目か)。空 = 通常再生
    /// (フィールド番号のトラックを頭から読む)。次の `step` で使う
    pub scan_tracks: Vec<Option<(i64, usize)>>,
    /// 特殊再生でヘッドがトラックを踏む割合による RF レベル (空 = 通常再生)。次の `step` で `rf_track` に掛ける
    pub scan_rf: Vec<f32>,
    /// 進行中のしわ: (残りフィールド数, 中心ライン, 1 フィールドあたりの移動量, 帯の高さ)
    crease: Option<(f32, f32, f32, f32)>,
    /// ヘッド目詰まりの残りフィールド数
    clog_left: f32,
}

impl DefectTimeline {
    pub fn new(raster_lines: usize) -> Self {
        Self {
            rf_track: vec![1.0; raster_lines],
            line_spacing: vec![0.0; raster_lines],
            crease_spacing: vec![0.0; raster_lines],
            rf_level: vec![1.0; raster_lines],
            drops: vec![Vec::new(); raster_lines],
            tape_flaws: Vec::new(),
            edge_scratch: 0.0,
            scan_tracks: Vec::new(),
            scan_rf: Vec::new(),
            crease: None,
            clog_left: 0.0,
        }
    }

    /// 進行中のしわ・目詰まりを忘れる (シークの後など)
    pub fn reset(&mut self) {
        self.crease = None;
        self.clog_left = 0.0;
    }

    /// 次のフィールド (番号 `index`、偶奇 `parity`) へ進める。
    /// 状態を持つのはしわと目詰まりだけで、どちらも数十フィールドで終わる
    pub fn step(&mut self, cfg: &DefectConfig, seed: u64, index: u64, parity: u8) {
        if self.rf_level.len() != cfg.raster_lines {
            let (scan_rf, scan_tracks) = (std::mem::take(&mut self.scan_rf), std::mem::take(&mut self.scan_tracks));
            *self = Self { scan_rf, scan_tracks, ..Self::new(cfg.raster_lines) };
        }
        let te = cfg.tracking_error.clamp(0.0, 1.0);
        let period = cfg.raster_lines as f32 + 2.0 * BAR_HEIGHT;
        let center = (index as f32 * cfg.tracking_speed).rem_euclid(period) - BAR_HEIGHT;
        for (l, rf) in self.rf_track.iter_mut().enumerate() {
            let d = (l as f32 - center) / BAR_HEIGHT;
            let bump = (-d * d * 2.0).exp();
            // トラッキングがずれると全体の RF もいくらか落ちる
            *rf = (1.0 - te * (0.3 + 0.7 * bump)).max(0.02);
        }
        for (rf, scan) in self.rf_track.iter_mut().zip(&self.scan_rf) {
            *rf = (*rf * scan).max(0.02);
        }
        self.line_spacing.fill(0.0);
        self.crease_spacing.fill(0.0);
        self.damage(cfg, seed, index, parity);
        let speed = cfg.writing_speed_mps.max(0.1);
        for ((rf, &track), &d) in self.rf_level.iter_mut().zip(&self.rf_track).zip(&self.line_spacing) {
            *rf = (track * head::spacing_loss(cfg.f_mid_hz, speed, d)).max(1e-3);
        }
        self.drops.iter_mut().for_each(Vec::clear);
        self.plan_dropouts(cfg, seed, index);
        self.add_scratches(cfg, seed, index);
    }

    /// しわ・ヘッド目詰まりのイベントを進め、ラインごとのスペーシングに足す
    fn damage(&mut self, cfg: &DefectConfig, seed: u64, index: u64, parity: u8) {
        let mut rng = Rng::derive(seed, index, 0, STREAM_DAMAGE);
        let per_field = |per_min: f32| (per_min / 60.0 / cfg.field_rate).clamp(0.0, 1.0);

        if self.crease.is_none() && rng.uniform() < per_field(cfg.crease_rate) {
            let len = cfg.crease_fields.max(1.0) * (0.5 + rng.uniform());
            let center = rng.uniform() * cfg.raster_lines as f32;
            // しわはテープを斜めに横切るので、再生中は画面上をゆっくり上下に流れる
            let drift = (rng.uniform() - 0.5) * 3.0;
            let height = 4.0 + rng.uniform() * 14.0;
            self.crease = Some((len, center, drift, height));
        }
        if let Some((left, center, drift, height)) = self.crease.as_mut() {
            // 出始めと終わりは弱い
            let env = (*left / 3.0).min(1.0);
            // しわの山でテープがヘッドから浮く
            for (l, (sp, cs)) in self.line_spacing.iter_mut().zip(self.crease_spacing.iter_mut()).enumerate() {
                let d = (l as f32 - *center).abs() / *height;
                if d < 1.5 {
                    let depth = env * (1.0 - (d / 1.5).powi(2)) * (0.7 + 0.3 * rng.uniform());
                    *sp += CREASE_SPACING * depth;
                    *cs += CREASE_SPACING * depth;
                }
            }
            *center += *drift + rng.normal() * 0.7;
            *left -= 1.0;
            if *left <= 0.0 {
                self.crease = None;
            }
        }

        if self.clog_left <= 0.0 && rng.uniform() < per_field(cfg.head_clog_rate) {
            self.clog_left = 3.0 + rng.exponential(12.0);
        }
        if self.clog_left > 0.0 {
            // ギャップに付いた汚れの厚みがスペーシングになる。片側ヘッドだけ詰まることが多いので、フィールドごとに程度が変わる
            let (lo, hi) = CLOG_SPACING_PARTIAL;
            let d = if parity == 0 { CLOG_SPACING_FULL } else { lo + (hi - lo) * rng.uniform() };
            for sp in self.line_spacing.iter_mut() {
                *sp += d;
            }
            self.clog_left -= 1.0;
        }
    }

    /// このフィールドで読むトラック: (トラック番号, 最初のライン, ライン数, トラックの何ライン目から読むか)
    fn runs(&self, index: u64) -> Vec<Run> {
        let whole = Run { track: index as i64, first: 0, lines: self.rf_level.len(), row: 0 };
        if self.scan_tracks.is_empty() {
            return vec![whole];
        }
        let mut out: Vec<Run> = Vec::new();
        for (l, t) in self.scan_tracks.iter().enumerate().take(self.rf_level.len()) {
            let Some((track, row)) = *t else { continue };
            match out.last_mut() {
                Some(r) if r.track == track && r.first + r.lines == l && r.row + r.lines == row => r.lines += 1,
                _ => out.push(Run { track, first: l, lines: 1, row }),
            }
        }
        out
    }

    /// 傷を置き、ヘッドの通るトラックで切った断面を `drops` に足す。ドロップアウトはテープの傷・磁性体の欠け・ゴミで
    /// テープがヘッドから浮くこと (スペーシング) として扱う。浅いものは白い部分だけが崩れ、深いものは RF が消える
    fn plan_dropouts(&mut self, cfg: &DefectConfig, seed: u64, index: u64) {
        self.tape_flaws.clear();
        let Some(field) = FlawField::new(cfg) else { return };
        let ls = cfg.line_samples as f32;
        for run in self.runs(index) {
            let rf = &self.rf_level[run.first..run.first + run.lines];
            let weak = 1.0 - rf.iter().cloned().fold(1.0, f32::min);
            let drops = &mut self.drops[run.first..run.first + run.lines];
            field.each(seed, run.track, 1.0 + WEAK_RF_COUNT * weak, |f| {
                let at = f.line - run.row as f32;
                let weak = 1.0 - rf[(at.max(0.0) as usize).min(run.lines - 1)];
                if f.mark < 1.0 + WEAK_RF_COUNT * weak {
                    let half = f.half * (1.0 + WEAK_RF_LENGTH * weak);
                    add_profile(drops, cfg.line_samples, at * ls, half, f.offset, f.depth);
                }
            });
        }
        if self.scan_tracks.is_empty() {
            let (tape, rl) = (&mut self.tape_flaws, self.rf_level.len() as f32);
            field.each(seed, index as i64, 1.0, |f| {
                if f.own {
                    let half = 0.5 * f.half / ls;
                    tape.push(((f.line - half) / rl, (f.line + half) / rl, f.depth));
                }
            });
        }
    }

    /// 縦傷を `drops` に足す。[`Self::step`] から呼ぶ。隣り合うトラックを読む別のヘッド (ベータカムの色差) が
    /// 同じ縦傷を見るようにするときだけ、もう一方のタイムラインから直接呼ぶ
    pub fn add_scratches(&mut self, cfg: &DefectConfig, seed: u64, index: u64) {
        self.edge_scratch = 0.0;
        if cfg.scratch_rate <= 0.0 || cfg.dropout_depth_um <= 0.0 {
            return;
        }
        let ls = cfg.line_samples as f32;
        for run in self.runs(index) {
            let drops = &mut self.drops[run.first..run.first + run.lines];
            let edge = &mut self.edge_scratch;
            each_scratch(cfg, seed, run.track, |line, half, depth| {
                if line < EDGE_LINES as f32 {
                    *edge = edge.max(depth);
                }
                add_profile(drops, cfg.line_samples, (line - run.row as f32) * ls, half * ls, 0.0, depth);
            });
        }
    }

    /// フィールド内の位置 (0..1) に対応するラインの実効 RF レベル
    pub fn rf_at(&self, frac: f32) -> f32 {
        let n = self.rf_level.len();
        self.rf_level[((frac.clamp(0.0, 0.999_999) * n as f32) as usize).min(n - 1)]
    }
}

/// 1 本のトラックを続けて読む区間
#[derive(Clone, Copy, Debug, PartialEq)]
struct Run {
    track: i64,
    first: usize,
    lines: usize,
    row: usize,
}

/// 奇数番のトラックは垂直同期が半ライン遅れて始まる (1 フィールドは 262.5H / 312.5H)。
/// トラックの頭からの距離 [H] とフィールドバッファのラインの差
fn half_line(track: i64) -> f32 {
    0.5 * (track & 1) as f32
}

/// トラック番号ごとの乱数で置いた傷の集まり
struct FlawField {
    /// 傷を置く範囲 (トラックの頭からの距離) [H]
    from: f32,
    span: f32,
    /// 1 トラックあたりの傷の数 (目印の幅 1 につき)
    density: f32,
    /// 目印の上限 (1 ラインあたりの個数を [`MAX_PER_LINE`] に抑える)
    max_mark: f32,
    /// 平均の大きさの傷の、半値幅 [サンプル] とトラックを横切る方向の半径 [トラック]
    length: f32,
    cross: f32,
    /// 何本先のトラックの傷まで掛かるか
    reach: i64,
    shift: f32,
    depth: f32,
}

/// あるトラックに掛かる傷
struct Flaw {
    /// 中心のライン (フィールドバッファの座標、小数)
    line: f32,
    /// 断面の半分の長さ (= 半値幅) [サンプル]
    half: f32,
    /// 傷の中心からの外れ (0 = 中心、1 = 傷の縁)
    offset: f32,
    /// いちばん深いところのスペーシング [m]
    depth: f32,
    /// 傷の弱さ。1 未満は RF が正常でも欠落になり、大きいものほど RF が落ちたときにだけ出る
    mark: f32,
    /// 中心がこのトラックの上にある
    own: bool,
}

impl FlawField {
    fn new(cfg: &DefectConfig) -> Option<Self> {
        if cfg.dropout_rate <= 0.0 {
            return None;
        }
        let rate = cfg.dropout_rate.min(MAX_PER_LINE);
        let mean = cfg.dropout_length.max(1.0);
        // 1 サンプルの記録長 [µm]。1 フィールドは半ライン少ない
        let fs = cfg.line_samples as f32 * cfg.field_rate * (cfg.raster_lines as f32 - 0.5);
        let sample = cfg.writing_speed_mps.max(0.1) * 1e6 / fs;
        // 半値幅 1 サンプルあたりの、横切る方向の半径 [トラック]
        let k = sample / (FLAW_ASPECT * cfg.track_pitch_um.max(1.0));
        // 大きい傷ほど多くのトラックに掛かって長く見える。見える欠落の平均が `dropout_length` になる大きさを逆算する:
        // 掛かるトラック数で重みを付けた平均長 L (w + g k L) / (w + k L) = mean (縁の断面は平均で π/4 倍に縮む)
        let g = std::f32::consts::FRAC_PI_4 * (FLAW_SIGMA * FLAW_SIGMA).exp();
        let (a, b, c) = (g * k, FLAW_REACH - mean * k, mean * FLAW_REACH);
        let length = ((b * b + 4.0 * a * c).sqrt() - b) / (2.0 * a);
        let cross = k * length;
        let largest = (cross * (3.0 * FLAW_SIGMA).exp()).min(FLAW_MAX_TRACKS);
        let reach = (FLAW_REACH + largest + 0.5).ceil();
        // 端のトラックへ α ずつずれるぶんと、長い傷のぶん外側まで置く
        let margin = cfg.track_shift.abs() * reach + 4.0;
        let span = cfg.raster_lines as f32 + 2.0 * margin;
        Some(Self {
            from: -margin,
            span,
            // 1 つの傷は平均 2 (w + b) トラックに掛かる。フィールドごとに見える数が `dropout_rate` になるように割る
            density: rate * span / (2.0 * (FLAW_REACH + cross)),
            max_mark: (MAX_PER_LINE / rate).max(1.0),
            length,
            cross,
            reach: reach as i64,
            shift: cfg.track_shift,
            depth: cfg.dropout_depth_um.max(0.0) * 1e-6,
        })
    }

    /// `track` に掛かる、目印が `max_mark` 未満の傷を順に渡す
    fn each(&self, seed: u64, track: i64, max_mark: f32, mut f: impl FnMut(Flaw)) {
        let max_mark = max_mark.min(self.max_mark);
        for home in track - self.reach..=track + self.reach {
            let mut rng = Rng::derive(seed, home as u64, 0, STREAM_DROPOUT);
            let mut mark = 0.0;
            loop {
                // 目印の小さい順に引くので、上限を超えたら終わり
                mark += rng.exponential(1.0 / self.density);
                if mark >= max_mark {
                    break;
                }
                let at = rng.uniform() - 0.5;
                let line = self.from + rng.uniform() * self.span;
                let size = (FLAW_SIGMA * rng.normal() - 0.5 * FLAW_SIGMA * FLAW_SIGMA).exp();
                // 浮きの量: 最低でも平均の 0.3 倍、裾の長い分布 (平均 1.3 倍)
                let depth = self.depth * (0.3 + rng.exponential(1.0));
                let across = (track - home) as f32 - at;
                let offset = (across.abs() - FLAW_REACH).max(0.0) / (self.cross * size).min(FLAW_MAX_TRACKS);
                if offset < 1.0 || home == track {
                    f(Flaw {
                        line: line + self.shift * across + half_line(track),
                        half: self.length * size,
                        offset,
                        depth,
                        mark,
                        own: home == track,
                    });
                }
            }
        }
    }
}

/// `track` に掛かる縦傷を順に渡す: (ライン、断面の半分の長さ [H]、スペーシング [m])。
/// トラックを区切りごとに分けて傷の始まりを引くので、前のフィールドを再生しなくてよい
fn each_scratch(cfg: &DefectConfig, seed: u64, track: i64, mut f: impl FnMut(f32, f32, f32)) {
    let mean = cfg.scratch_fields.max(2.0);
    // 傷は長くても平均の 1.5 倍なので、1 つ前の区切りまで見ればよい
    let block = (1.5 * mean).ceil() as i64;
    let gap = 60.0 * cfg.field_rate / cfg.scratch_rate;
    let here = track.div_euclid(block);
    for k in here - 1..=here {
        let mut rng = Rng::derive(seed, k as u64, 0, STREAM_SCRATCH);
        let mut start = 0.0;
        for n in 0..64 {
            start += rng.exponential(gap);
            if start >= block as f32 {
                break;
            }
            let length = mean * (0.5 + rng.uniform());
            let line = rng.uniform() * cfg.raster_lines as f32;
            let slope = (2.0 * rng.uniform() - 1.0) * SCRATCH_SLOPE;
            let half = SCRATCH_LENGTH * (SCRATCH_SIGMA * rng.normal()).exp();
            let depth = cfg.dropout_depth_um * 1e-6 * (0.6 + rng.exponential(0.7));
            let age = (track - k * block) as f32 - start;
            if age < 0.0 || age >= length {
                continue;
            }
            // 傷の縁は毛羽立っていて、トラックごとに深さも位置も違う。出始めと終わりは浅い
            let mut rng = Rng::derive(seed, track as u64, (k as u64) << 6 | n, STREAM_SCRATCH_TRACK);
            let ends = ((age + 1.0).min(length - age) / 4.0).min(1.0);
            let rough = 1.6 * rng.uniform();
            f(line + slope * age + SCRATCH_WANDER * rng.normal() + half_line(track), half, depth * ends * rough);
        }
    }
}

/// 傷の断面を区間にして足す。`center` は `drops` の先頭からの位置 [サンプル]、`half` は傷の中心を通る断面の半分の長さ、
/// `offset` は中心からの外れ (0..1)。浮きは中心から縁へまっすぐ浅くなる (突起に乗り上げたテープの形)
fn add_profile(drops: &mut [Vec<Dropout>], line_samples: usize, center: f32, half: f32, offset: f32, depth: f32) {
    if offset >= 1.0 || depth <= 0.0 {
        return;
    }
    let reach = (half * (1.0 - offset * offset).sqrt()).max(1.0);
    // 奇数に分けて、いちばん深いところを 1 区間にする
    let steps = ((reach / PROFILE_STEP) as usize * 2 + 1).min(PROFILE_STEPS);
    let total = (drops.len() * line_samples) as f32;
    let edge = |i: usize| (center + reach * (2.0 * i as f32 / steps as f32 - 1.0)).clamp(0.0, total).round() as usize;
    for i in 0..steps {
        let x = (2.0 * (i as f32 + 0.5) / steps as f32 - 1.0) * reach / half.max(1.0);
        let d = depth * (1.0 - (x * x + offset * offset).sqrt());
        let (mut a, b) = (edge(i), edge(i + 1));
        // ラインの終わりで切って次のラインへ続ける
        while a < b && d > 0.0 {
            let l = a / line_samples;
            let end = b.min((l + 1) * line_samples);
            drops[l].push((a - l * line_samples, end - l * line_samples, d));
            a = end;
        }
    }
}

/// 映像と音声が同じ欠陥を見るためのタイムラインの読み手。音声の時刻 (秒) から、
/// フィールド番号とフィールド内の位置を引いてテープの状態を返す
#[derive(Clone, Debug)]
pub struct DefectReader {
    cfg: DefectConfig,
    seed: u64,
    timeline: DefectTimeline,
    /// 現在のタイムラインのフィールド番号
    current: Option<u64>,
    /// 時刻 0 のフィールド番号
    start_field: u64,
    /// 固定ヘッドの傷の通過時間の倍率
    tape_stretch: f32,
    /// 固定ヘッドの位置 (走査の始まり) を通るしわ・縦傷の浮き [m]
    edge_spacing: f32,
    /// 固定ヘッドの上を通っている傷。前のフィールドから続くものは始まりが負になる
    spans: Vec<TapeFlaw>,
}

/// ある時刻 (窓) のテープの状態
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TapeState {
    /// トラッキングずれによる RF レベル (周波数によらない、1 = 正常)。回転ヘッドだけに効く
    pub track: f32,
    /// 実効 RF レベル (中心搬送波、1 = 正常)。トラッキングずれ・しわ・目詰まりを含む
    pub rf: f32,
    /// 回転ヘッドの余分な浮き [m] (しわ + 目詰まり)
    pub spacing: f32,
    /// 固定ヘッドの位置を通るしわ・縦傷による浮き [m]。固定ヘッドはテープの端にあるので、映像の 1 フィールドが
    /// テープの端から端まで走査するうち、しわや傷が画面の上端 (走査の始まり) を通る間だけ効く。フィールド内では一定
    pub tape_spacing: f32,
    /// 回転ヘッドがドロップアウトを横切っているときのスペーシング [m] (なければ 0)
    pub dropout: f32,
    /// 固定ヘッドがドロップアウトの上にあるときのスペーシング [m] (なければ 0)。
    /// 傷の長さは同じでも、固定ヘッドの上をテープがゆっくり通るので、通過に `tape_stretch` 倍かかる。
    /// 回転ヘッドは何本ものトラックで同じ傷を読み直すが、固定ヘッドの上は 1 回しか通らない
    pub tape_dropout: f32,
}

impl DefectReader {
    /// `tape_stretch`: 固定ヘッドが傷を通過するのにかかる時間が、回転ヘッドの何倍か
    /// (= 回転ヘッドの書き込み速度 / テープ走行速度)
    pub fn new(cfg: DefectConfig, seed: u64, start_field: u64, tape_stretch: f32) -> Self {
        Self {
            timeline: DefectTimeline::new(cfg.raster_lines),
            cfg,
            seed,
            current: None,
            start_field,
            tape_stretch: tape_stretch.max(1.0),
            edge_spacing: 0.0,
            spans: Vec::new(),
        }
    }

    pub fn config(&self) -> &DefectConfig {
        &self.cfg
    }

    /// 時刻 `t` [秒] から幅 `dt` [秒] の窓のテープの状態。`t` は単調に増やすこと (遡るとタイムラインを作り直す)。
    /// 窓の中に少しでもかかるドロップアウトは拾う (音声の 1 サンプルより短い傷も落とさない)
    pub fn at(&mut self, t: f64, dt: f64) -> TapeState {
        let pos = t.max(0.0) * self.cfg.field_rate as f64;
        let field = self.start_field + pos.floor() as u64;
        let frac = (pos - pos.floor()) as f32;
        let wide = (dt * self.cfg.field_rate as f64) as f32;
        self.advance_to(field);
        let rl = self.cfg.raster_lines as f32;
        let n = self.timeline.rf_level.len();
        let line = ((frac * rl) as usize).min(n - 1);
        let (mut dropout, mut tape_dropout) = (0.0f32, 0.0f32);
        // 回転ヘッド: 窓の掛かるラインの区間だけを見る
        let (x0, x1) = (frac * rl, (frac + wide) * rl);
        let ls = self.cfg.line_samples as f32;
        for l in line..=(x1 as usize).min(n - 1) {
            for &(s, e, d) in &self.timeline.drops[l] {
                if x0 < l as f32 + e as f32 / ls && x1 >= l as f32 + s as f32 / ls {
                    dropout = dropout.max(d);
                }
            }
        }
        for &(a, b, d) in &self.spans {
            if frac < b && frac + wide >= a {
                tape_dropout = tape_dropout.max(d);
            }
        }
        let rf = self.timeline.rf_level[line];
        let spacing = self.timeline.line_spacing[line];
        TapeState {
            track: self.timeline.rf_track[line],
            rf,
            spacing,
            tape_spacing: self.edge_spacing,
            dropout,
            tape_dropout,
        }
    }

    fn advance_to(&mut self, field: u64) {
        let from = match self.current {
            Some(c) if c == field => return,
            Some(c) if field > c && field - c <= 4096 => c + 1,
            _ => {
                // 初回・遡り・大きな飛び: しわ・目詰まりが収まる程度の助走から再生する
                self.timeline.reset();
                self.spans.clear();
                field.saturating_sub(96)
            }
        };
        for i in from..=field {
            self.timeline.step(&self.cfg, self.seed, i, (i & 1) as u8);
            self.collect_spans();
        }
        self.current = Some(field);
        let crease = self.timeline.crease_spacing.iter().take(EDGE_LINES).cloned().fold(0.0, f32::max);
        self.edge_spacing = crease + self.timeline.edge_scratch;
    }

    /// 固定ヘッドの上を通る傷を 1 フィールド進める。通過に 1 フィールドより長くかかる傷もある
    fn collect_spans(&mut self) {
        self.spans.retain_mut(|(a, b, _)| {
            *a -= 1.0;
            *b -= 1.0;
            *b > 0.0
        });
        let k = self.tape_stretch;
        self.spans.extend(self.timeline.tape_flaws.iter().map(|&(a, b, d)| (a, a + (b - a) * k, d)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> DefectConfig {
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
            dropout_rate: 0.002,
            dropout_length: 40.0,
            dropout_depth_um: 0.8,
            writing_speed_mps: 5.8,
            f_mid_hz: 3.9e6,
            track_shift: 1.5,
            track_pitch_um: 58.0,
        }
    }

    /// 同じシードなら、いつ・どこから読んでも同じ状態になる
    #[test]
    fn reader_is_deterministic() {
        let mut c = cfg();
        c.crease_rate = 600.0;
        c.head_clog_rate = 300.0;
        let mut a = DefectReader::new(c, 7, 0, 1.0);
        let mut b = DefectReader::new(c, 7, 0, 1.0);
        let ts: Vec<f64> = (0..400).map(|i| i as f64 * 0.01).collect();
        let va: Vec<_> = ts.iter().map(|&t| a.at(t, 0.0)).collect();
        let vb: Vec<_> = ts.iter().map(|&t| b.at(t, 0.0)).collect();
        assert_eq!(va, vb);
        assert!(va.iter().any(|s| s.rf < 0.9), "crease/clog never appeared");
    }

    /// 欠落 1 つの (中心 [ライン], 長さ [サンプル]) を取り出す。1 つの傷の区間は隣り合っている
    fn events(tl: &DefectTimeline, ls: usize) -> Vec<(f32, usize)> {
        let mut v: Vec<(usize, usize)> =
            tl.drops.iter().enumerate().flat_map(|(l, s)| s.iter().map(move |&(a, b, _)| (l * ls + a, l * ls + b))).collect();
        v.sort_unstable();
        let mut out: Vec<(usize, usize)> = Vec::new();
        for (a, b) in v {
            match out.last_mut() {
                Some(e) if a <= e.1 => e.1 = e.1.max(b),
                _ => out.push((a, b)),
            }
        }
        out.iter().map(|&(a, b)| (0.5 * (a + b) as f32 / ls as f32, b - a)).collect()
    }

    /// 映像側の区間は音声側にも同じ時刻に出る。窓が傷にかかれば拾う (傷より短い窓でも落とさない)
    #[test]
    fn dropouts_match_timeline() {
        let c = DefectConfig { dropout_rate: 0.01, ..cfg() };
        let mut tl = DefectTimeline::new(c.raster_lines);
        let mut r = DefectReader::new(c, 3, 0, 10.0);
        let mut seen = 0;
        for f in 0..40u64 {
            tl.step(&c, 3, f, (f & 1) as u8);
            for (l, segs) in tl.drops.iter().enumerate() {
                for &(s, e, _) in segs {
                    let x = (l as f64 + 0.5 * (s + e) as f64 / c.line_samples as f64) / c.raster_lines as f64;
                    let deepest = segs.iter().filter(|q| (q.0..q.1).contains(&((s + e) / 2))).map(|q| q.2).fold(0.0, f32::max);
                    // 1 サンプルの 1/100 ほどの丸めは、窓の幅で吸収する
                    let got = r.at((f as f64 + x) / c.field_rate as f64, 1e-9).dropout;
                    assert!(got >= deepest, "field {f} line {l}: {got} < {deepest}");
                    seen += 1;
                }
            }
        }
        assert!(seen > 50, "{seen}");
    }

    /// 固定ヘッドでは同じ傷が `tape_stretch` 倍の時間続き、フィールドをまたいでも切れない
    #[test]
    fn fixed_head_reads_each_flaw_once_and_slowly() {
        let c = DefectConfig { dropout_rate: 0.001, dropout_length: 400.0, ..cfg() };
        let time = |k: f32| {
            let mut r = DefectReader::new(c, 3, 0, k);
            (0..400_000).filter(|i| r.at(*i as f64 * 1e-4, 0.0).tape_dropout > 0.0).count() as f32
        };
        let (one, ten) = (time(20.0), time(200.0));
        // 重なりのぶん 10 倍よりいくらか短い
        assert!((7.0..10.5).contains(&(ten / one)), "{one} {ten}");
    }

    /// 見える欠落の数と平均の長さは設定のとおり (長さは半値幅なので、区間の全長の半分)
    #[test]
    fn dropout_rate_and_length_are_what_is_seen() {
        for (length, pitch) in [(40.0, 58.0), (400.0, 58.0), (60.0, 19.3)] {
            let c = DefectConfig { dropout_length: length, track_pitch_um: pitch, ..cfg() };
            let mut tl = DefectTimeline::new(c.raster_lines);
            let (mut n, mut len) = (0, 0);
            for f in 0..20_000 {
                tl.step(&c, 5, f, (f & 1) as u8);
                for (_, l) in events(&tl, c.line_samples) {
                    n += 1;
                    len += l;
                }
            }
            let (per_line, mean) = (n as f32 / (20_000.0 * 263.0), 0.5 * len as f32 / n as f32);
            assert!((per_line / c.dropout_rate - 1.0).abs() < 0.12, "length {length} pitch {pitch}: {per_line} per line");
            assert!((mean / length - 1.0).abs() < 0.15, "length {length} pitch {pitch}: mean {mean}");
        }
    }

    /// 同じ傷は次のトラックで α (奇数トラックの半ラインを含めて 1 と 2 ライン交互) だけ下に出る
    #[test]
    fn flaw_moves_down_by_the_track_shift() {
        for (shift, pitch, length, lag, want) in [(1.5, 58.0, 400.0, 2, 3.0), (0.5, 19.3, 100.0, 2, 1.0), (1.5, 58.0, 400.0, 1, 1.5)] {
            let c = DefectConfig { dropout_length: length, track_shift: shift, track_pitch_um: pitch, dropout_rate: 0.0005, ..cfg() };
            let mut tl = DefectTimeline::new(c.raster_lines);
            let fields: Vec<_> = (0..6000).map(|f| { tl.step(&c, 9, f, (f & 1) as u8); events(&tl, c.line_samples) }).collect();
            let mut hits = 0;
            let mut total = 0;
            for w in fields.windows(lag + 1) {
                for a in &w[0] {
                    total += 1;
                    // 1 フィールド先は半ラインぶん行き来する
                    let tol = if lag == 1 { 0.51 } else { 0.05 };
                    hits += usize::from(w[lag].iter().any(|b| (b.0 - a.0 - want).abs() < tol));
                }
            }
            let p = hits as f32 / total as f32;
            assert!(p > 0.2, "shift {shift} lag {lag}: recurs {p}");
        }
    }

    /// 縦傷は何フィールドも同じ高さに出続ける
    #[test]
    fn scratch_stays_on_the_same_line() {
        let c = DefectConfig { dropout_rate: 0.0, scratch_rate: 20.0, scratch_fields: 80.0, ..cfg() };
        let mut tl = DefectTimeline::new(c.raster_lines);
        let fields: Vec<_> = (0..4000).map(|f| { tl.step(&c, 1, f, (f & 1) as u8); events(&tl, c.line_samples) }).collect();
        let count: usize = fields.iter().map(Vec::len).sum();
        // 20 回/分 × 80 フィールド = 平均 0.44 本が見えている
        assert!((0.25..0.7).contains(&(count as f32 / 4000.0)), "{count}");
        let (mut near, mut total) = (0, 0);
        for (a, b) in fields.iter().zip(&fields[20..]) {
            for e in a {
                total += 1;
                near += usize::from(b.iter().any(|x| (x.0 - e.0).abs() < 1.5));
            }
        }
        assert!(near as f32 / total as f32 > 0.6, "{near}/{total}");
    }

    /// 特殊再生では読んだトラックの傷が出る: スチルは同じ傷のまま止まる
    #[test]
    fn still_repeats_the_flaws_of_its_track() {
        let c = DefectConfig { dropout_rate: 0.02, scratch_rate: 100.0, ..cfg() };
        let (mut a, mut b) = (DefectTimeline::new(263), DefectTimeline::new(263));
        a.step(&c, 4, 700, 0);
        for f in 0..4 {
            b.scan_tracks = (0..263).map(|l| Some((700, l))).collect();
            b.step(&c, 4, f, (f & 1) as u8);
            assert_eq!(a.drops, b.drops);
        }
        // 途中で別のトラックへ移り、行も飛ぶ
        b.scan_tracks = (0..263).map(|l| if l < 100 { None } else { Some((700, l - 3)) }).collect();
        b.step(&c, 4, 5, 1);
        assert!(b.drops[..100].iter().all(Vec::is_empty));
        let count = |t: &DefectTimeline, r: std::ops::Range<usize>| t.drops[r].iter().map(Vec::len).sum::<usize>();
        assert_eq!(count(&b, 110..263), count(&a, 107..260));
    }

    /// トラッキングずれはノイズバーの位置で RF を落とす
    #[test]
    fn tracking_bar_lowers_rf() {
        let mut c = cfg();
        c.tracking_error = 0.8;
        c.dropout_rate = 0.0;
        let mut tl = DefectTimeline::new(c.raster_lines);
        tl.step(&c, 0, 100, 0);
        let lo = tl.rf_level.iter().cloned().fold(f32::MAX, f32::min);
        let hi = tl.rf_level.iter().cloned().fold(0.0, f32::max);
        assert!(lo < 0.4 && hi > lo + 0.2, "lo={lo} hi={hi}");
    }
}
