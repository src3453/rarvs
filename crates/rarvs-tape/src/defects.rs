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

use crate::tape::head;
use rarvs_core::rng::Rng;

/// ドロップアウトの区間: [開始, 終了) [サンプル] と、その間のスペーシング [m]
pub use crate::Dropout;

const STREAM_DROPOUT: u64 = 2;
const STREAM_DAMAGE: u64 = 5;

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
    /// 1 ラインあたりのドロップアウト発生確率
    pub dropout_rate: f32,
    /// ドロップアウト平均長 [サンプル]
    pub dropout_length: f32,
    /// ドロップアウトの浮きの目安 [µm]
    pub dropout_depth_um: f32,
    /// 書き込み速度 [m/s]
    pub writing_speed_mps: f32,
    /// 搬送波の中心周波数 [Hz] (RF レベルの目安)
    pub f_mid_hz: f32,
}

#[derive(Clone, Debug)]
pub struct DefectTimeline {
    pub rf_track: Vec<f32>,
    pub line_spacing: Vec<f32>,
    /// `line_spacing` のうち、テープ表面のしわによるぶん (回転ヘッドだけの目詰まりを含まない)。
    /// 固定ヘッドのリニア音声トラックにも効く
    pub crease_spacing: Vec<f32>,
    pub rf_level: Vec<f32>,
    pub drops: Vec<Vec<Dropout>>,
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
            *self = Self::new(cfg.raster_lines);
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
        self.plan_dropouts(cfg, seed, index);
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

    /// ラインごとのドロップアウトを決める。ドロップアウトはテープの傷・磁性体の欠け・ゴミでテープが
    /// ヘッドから浮くこと (スペーシングの急な広がり) として扱う。浅いものは白い部分だけが崩れ、深いものは RF が消える
    fn plan_dropouts(&mut self, cfg: &DefectConfig, seed: u64, index: u64) {
        let ls = cfg.line_samples;
        for (l, segs) in self.drops.iter_mut().enumerate() {
            segs.clear();
            if cfg.dropout_rate <= 0.0 {
                continue;
            }
            let mut rng = Rng::derive(seed, index, l as u64, STREAM_DROPOUT);
            let rf = self.rf_level[l];
            let prob = (cfg.dropout_rate * (1.0 + 30.0 * (1.0 - rf))).min(1.0);
            while segs.len() < 3 && rng.uniform() < prob {
                let start = (rng.uniform() * ls as f32) as usize;
                let len = rng.exponential(cfg.dropout_length * (1.0 + 2.0 * (1.0 - rf))) as usize + 2;
                // 浮きの量: 最低でも平均の 0.3 倍、裾の長い分布 (平均 1.3 倍)
                let depth = cfg.dropout_depth_um.max(0.0) * 1e-6 * (0.3 + rng.exponential(1.0));
                segs.push((start, (start + len).min(ls), depth));
            }
        }
    }

    /// フィールド内の位置 (0..1) に対応するラインの実効 RF レベル
    pub fn rf_at(&self, frac: f32) -> f32 {
        let n = self.rf_level.len();
        self.rf_level[((frac.clamp(0.0, 0.999_999) * n as f32) as usize).min(n - 1)]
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
    /// 固定ヘッドの位置 (走査の始まり) を通るしわの浮き [m]
    edge_crease: f32,
    /// このフィールドのドロップアウトを時刻順に並べたもの: (開始 [0,1), 終了 [0,1), スペーシング [m])
    spans: Vec<(f32, f32, f32)>,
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
    /// 固定ヘッドの位置を通るしわによる浮き [m]。固定ヘッドはテープの端にあるので、映像の 1 フィールドが
    /// テープの端から端まで走査するうち、しわが画面の上端 (走査の始まり) を通る間だけ効く。フィールド内では一定
    pub tape_spacing: f32,
    /// 回転ヘッドがドロップアウトを横切っているときのスペーシング [m] (なければ 0)
    pub dropout: f32,
    /// 固定ヘッドがドロップアウトの上にあるときのスペーシング [m] (なければ 0)。
    /// 傷の長さは同じでも、固定ヘッドの上をテープがゆっくり通るので、通過に `tape_stretch` 倍かかる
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
            edge_crease: 0.0,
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
        let k = self.tape_stretch;
        for &(a, b, d) in &self.spans {
            if frac < b && frac + wide >= a {
                dropout = dropout.max(d);
            }
            if frac < a + (b - a) * k && frac + wide >= a {
                tape_dropout = tape_dropout.max(d);
            }
        }
        let rf = self.timeline.rf_level[line];
        let spacing = self.timeline.line_spacing[line];
        TapeState {
            track: self.timeline.rf_track[line],
            rf,
            spacing,
            tape_spacing: self.edge_crease,
            dropout,
            tape_dropout,
        }
    }

    fn advance_to(&mut self, field: u64) {
        match self.current {
            Some(c) if c == field => return,
            Some(c) if field > c && field - c <= 4096 => {
                for i in c + 1..=field {
                    self.timeline.step(&self.cfg, self.seed, i, (i & 1) as u8);
                }
            }
            _ => {
                // 初回・遡り・大きな飛び: しわ・目詰まりが収まる程度の助走から再生する
                self.timeline.reset();
                let from = field.saturating_sub(96);
                for i in from..=field {
                    self.timeline.step(&self.cfg, self.seed, i, (i & 1) as u8);
                }
            }
        }
        self.current = Some(field);
        self.edge_crease = self.timeline.crease_spacing.iter().take(EDGE_LINES).cloned().fold(0.0, f32::max);
        self.collect_spans();
    }

    fn collect_spans(&mut self) {
        self.spans.clear();
        let rl = self.cfg.raster_lines as f32;
        let ls = self.cfg.line_samples as f32;
        for (l, segs) in self.timeline.drops.iter().enumerate() {
            for &(s, e, d) in segs {
                let a = (l as f32 + s as f32 / ls) / rl;
                let b = (l as f32 + e as f32 / ls) / rl;
                self.spans.push((a, b, d));
            }
        }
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
            dropout_rate: 0.002,
            dropout_length: 40.0,
            dropout_depth_um: 0.8,
            writing_speed_mps: 5.8,
            f_mid_hz: 3.9e6,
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

    /// ドロップアウトは映像側が見るのと同じ区間・スペーシングで音声側にも出る。
    /// 固定ヘッドでは同じ傷が `tape_stretch` 倍の時間続く
    #[test]
    fn dropouts_match_timeline() {
        let c = cfg();
        let mut tl = DefectTimeline::new(c.raster_lines);
        let (field, l, s, e, d) = (0..2000u64)
            .find_map(|f| {
                tl.step(&c, 3, f, (f & 1) as u8);
                tl.drops.iter().enumerate().find_map(|(l, v)| v.first().map(|&(s, e, d)| (f, l, s, e, d)))
            })
            .expect("a dropout somewhere");
        let (a, b) = (
            (l as f32 + s as f32 / c.line_samples as f32) / c.raster_lines as f32,
            (l as f32 + e as f32 / c.line_samples as f32) / c.raster_lines as f32,
        );
        let at = |frac: f32| (field as f64 + frac as f64) / c.field_rate as f64;
        let mut r = DefectReader::new(c, 3, 0, 10.0);
        let mid = 0.5 * (a + b);
        assert_eq!(r.at(at(mid), 0.0).dropout, d);
        // 回転ヘッドは傷の後ろでは外れ、固定ヘッドはまだ傷の上にいる
        let after = b + 0.5 * (b - a);
        if after < 1.0 {
            let st = r.at(at(after), 0.0);
            assert_eq!(st.dropout, 0.0);
            assert_eq!(st.tape_dropout, d);
        }
        // 窓が傷にかかれば拾う (傷より短い窓でも落とさない)
        let before = a - 1e-4;
        if before > 0.0 {
            assert_eq!(r.at(at(before), 2e-4 / c.field_rate as f64).dropout, d);
        }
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
