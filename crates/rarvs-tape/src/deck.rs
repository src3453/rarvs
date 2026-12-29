//! VHS デッキの走行系と特殊再生 (キュー / レビュー / スチル) の幾何モデル。
//!
//! 画面の「早送り」を描くのではなく、テープの位置・キャプスタンのサーボ・ヘッドの走査を進め、
//! 各ラインでヘッドがどのトラックをどれだけ踏んでいるかを求める。ノイズバーの本数・位置・動きはその結果として出る。
//!
//! 記号 (長さの単位はトラックピッチ、1 トラック = 1 フィールド):
//! - `X`: テープの位置。通常再生では 1 走査で 1 進む
//! - `s`: 走査の進み (0 = ヘッド切替、1 = 次のヘッド切替)
//! - `u = X(s) - s`: ヘッドの中心があるトラック。録画時は一定 (= 録画したトラック) で、テープ速度が N 倍なら
//!   1 走査で N - 1 トラック横切る。静止 (N = 0) でも 1 トラック横切る (SMPTE 32M の 5°58'9.9" と 5°56'7.4" の差)
//! - `α`: 隣り合うトラックの長手方向のずれ [H]。1 フィールドのテープ送り / 1H の記録長で、SP なら 1.5H。
//!   `u` が 1 進むごとに、同じ走査位置で読めるラインが `α` だけずれる
//!
//! 出典と、資料にない仮定は docs/vcr-trick-play.md にまとめてある。

use rarvs_core::rng::Rng;
use rarvs_core::timing::Standard;
use serde::{Deserialize, Serialize};

const STREAM_DECK: u64 = 0x4445_434b;

/// ドラムの速度サーボ (再生した水平同期の周波数を一定にする) が追いつく時定数 [秒]
const DRUM_TAU_S: f32 = 0.08;
/// 再生リミッタが働かなくなる RF レベル (正常 = 1)。これより下は急に雑音になる
const LIMITER_LEVEL: f32 = 0.22;
/// ドラムの速度補正が残っているときの、AFC が引き込むまでの時間 [ライン] と、ずれの上限 [サンプル]
const AFC_LINES: f32 = 12.0;
const MAX_SKEW: f32 = 150.0;

/// デッキの動作
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TapeMode {
    #[default]
    Play,
    /// 映像を見ながらの早送り
    Cue,
    /// 映像を見ながらの巻き戻し
    Review,
    /// 一時停止 (スチル)
    Still,
    /// 停止 (テープをヘッドから離し、映像を出さない)
    Stop,
}

/// ビデオヘッドの構成
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HeadSet {
    /// 標準の 2 ヘッド。スチルでは片方のフィールドにクロスオーバーノイズが出る
    Two,
    /// 幅を広げた 2 ヘッド (トラックの 59/49 倍と 79/49 倍、下端を揃える)。フレームスチル
    WideTwo,
    /// ダブルアジマスの 4 ヘッド。スチルは同じアジマスの 2 ヘッドで 1 本のトラックを読むフィールドスチル
    #[default]
    Four,
}

/// 録画時のテープ速度
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TapeSpeed {
    #[default]
    Sp,
    Lp,
    Ep,
}

impl TapeSpeed {
    /// 隣り合うトラックのずれ [H]。方式が水平同期の揃う値に決めている (NTSC・PAL とも同じ)
    pub fn alignment(self) -> f32 {
        match self {
            Self::Sp => 1.5,
            Self::Lp => 0.75,
            Self::Ep => 0.5,
        }
    }

    /// 主ヘッドの幅 [トラックピッチ]。EP はトラック (19 µm) より広いヘッドで読む
    pub fn head_width(self) -> f32 {
        if self == Self::Ep { 1.35 } else { 1.0 }
    }
}

/// サーチ中のテープの送り方
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SearchServo {
    /// 分周した CTL パルスでキャプスタンをドラムに位相ロックする。ノイズバーが止まる
    #[default]
    Capstan,
    /// リールモータを CTL パルスの周波数だけで制御する。位相は合わないのでノイズバーが流れる
    Reel,
}

/// 一時停止で出す、フィールドメモリの絵
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DigitalStill {
    /// メモリを使わず、止めたテープを読み続ける
    #[default]
    Off,
    /// 1 フィールドを溜め、両方のフィールドで同じ行を繰り返し出す。動きのある場面でもぶれない
    Field,
    /// 1 フレーム (2 フィールド) を溜める。縦の解像度は落ちないが、動いているものは 2 フィールドの間で揺れる
    Frame,
}

/// 特殊再生の設定
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DeckParams {
    /// 一時停止をテープのスチル再生にし、早送り・巻き戻しを使えるようにする
    pub enabled: bool,
    pub heads: HeadSet,
    pub tape_speed: TapeSpeed,
    /// サーチの速さ (通常再生の倍数)
    pub search_speed: f32,
    pub servo: SearchServo,
    /// トラッキング (キャプスタンの位相) の手動の調整 [トラック]。ノイズバーの位置が動く
    pub tracking: f32,
    /// 読み込み・シーク・サーチ・停止の後の再生で、トラッキングがずれる量の上限 [トラック]。0 ならずれない
    pub tracking_shift: f32,
    /// ずれたトラッキングを、RF エンベロープを見て自動で合わせ直す
    pub auto_tracking: bool,
    /// 自動補正にかかる時間の目安 [秒]
    pub auto_tracking_s: f32,
    /// ヘッド切替から作った垂直同期を差し込む。切るとノイズバーが垂直同期に掛かったとき画面が流れる
    pub pseudo_vsync: bool,
    /// 通常の 9 倍まで加速するのにかかる時間 [ms]
    pub accel_ms: f32,
    /// 停止中に青一色の画面を出す (切ると黒)
    pub blue_back: bool,
    /// 一時停止のとき、テープを読み続ける代わりにフィールドメモリの絵を出す
    pub digital_still: DigitalStill,
    /// フィールドメモリの量子化ビット数 (0 で量子化しない)
    pub still_bits: u32,
}

impl Default for DeckParams {
    fn default() -> Self {
        Self {
            enabled: true,
            heads: HeadSet::Four,
            tape_speed: TapeSpeed::Sp,
            search_speed: 9.0,
            servo: SearchServo::Capstan,
            tracking: 0.0,
            tracking_shift: 0.0,
            auto_tracking: true,
            auto_tracking_s: 4.0,
            pseudo_vsync: true,
            accel_ms: 350.0,
            blue_back: true,
            digital_still: DigitalStill::Off,
            still_bits: 8,
        }
    }
}

/// 有効映像の 1 行に出す内容: トラック (= フィールド番号) と、そのトラックの何行目か
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowSource {
    pub track: i64,
    pub row: i32,
}

/// 画像の 1 行に出す内容: トラック (= フィールド番号) と、録画した画像の何行目か
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineSource {
    pub track: i64,
    pub line: usize,
}

/// 読めた行を、画像 (両フィールドぶんの行) の並びに直す。`parity` のフィールドの行に読んだ行を、対の行に元の隣の行を置く
pub fn image_lines(rows: &[Option<RowSource>], parity: u8) -> Vec<Option<LineSource>> {
    let (h, o) = (2 * rows.len(), parity as usize & 1);
    let mut out = vec![None; h];
    for (j, r) in rows.iter().enumerate() {
        let Some(r) = r else { continue };
        let Ok(row) = usize::try_from(r.row) else { continue };
        if row < rows.len() {
            let own = r.track.rem_euclid(2) as usize;
            out[2 * j + o] = Some(LineSource { track: r.track, line: 2 * row + own });
            out[2 * j + 1 - o] = Some(LineSource { track: r.track, line: 2 * row + 1 - own });
        }
    }
    out
}

/// 1 走査ぶんの再生信号の状態 (フィールドバッファのラインごと)。テープの処理に渡す
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TapeScan {
    /// RF レベル (1 = 正常)
    pub rf: Vec<f32>,
    /// 時間軸のずれ [サンプル]
    pub skew: Vec<f32>,
    /// ヘッド切替のライン (ドラムの速度補正で 1 走査のライン数が変わるので動く)
    pub head_switch: usize,
    /// 画像の各行の内容 (None = 映像なし)。録画した画像に焼き込んだ文字を並べ直すのに使う
    pub lines: Vec<Option<LineSource>>,
    /// 通常再生の速さと位相に入っている
    pub locked: bool,
    /// スチルでテープが止まっている
    pub still: bool,
}

impl TapeScan {
    /// フィールドバッファの各ラインが、どのトラックの何ライン目か ([`crate::defects::DefectTimeline::scan_tracks`])。
    /// 通常再生に入っていれば空: テープの傷は、音声と同じくフィールド番号のトラックから読む
    pub fn tracks(&self, s: &Standard, parity: u8) -> Vec<Option<(i64, usize)>> {
        if self.locked || self.lines.is_empty() {
            return Vec::new();
        }
        let first = s.active_raster_index(parity);
        let mut out = vec![None; s.raster_lines];
        for (j, o) in out[first..].iter_mut().enumerate().take(s.field_lines) {
            let line = self.lines.get(2 * j + (parity as usize & 1)).copied().flatten();
            *o = line.map(|q| (q.track, s.active_raster_index((q.track & 1) as u8) + q.line / 2));
        }
        out
    }
}

/// 1 走査の結果
#[derive(Clone, Debug, Default)]
pub struct DeckScan {
    pub tape: TapeScan,
    /// 有効映像の各行の内容 (None = 映像なし)
    pub rows: Vec<Option<RowSource>>,
}

/// ヘッドが覆う範囲 [中心からのトラックピッチ]
#[derive(Clone, Copy)]
pub(crate) struct Head {
    lo: f32,
    hi: f32,
    /// 読めるアジマス (トラック番号の偶奇)
    azimuth: i64,
}

impl Head {
    pub(crate) fn centered(width: f32, azimuth: i64) -> Self {
        Self { lo: -0.5 * width, hi: 0.5 * width, azimuth }
    }

    /// 中心が `u` にあるとき、同じアジマスで最も大きく踏んでいるトラックと、その割合
    fn read(&self, u: f64) -> (i64, f32) {
        let mid = u + 0.5 * (self.lo + self.hi) as f64;
        // 偶奇の合う最も近いトラック
        let k = 2 * ((mid - self.azimuth as f64) / 2.0).round() as i64 + self.azimuth;
        (k, self.overlap(u, k))
    }

    pub(crate) fn overlap(&self, u: f64, track: i64) -> f32 {
        let c = (u - track as f64) as f32;
        ((c + self.hi).min(0.5) - (c + self.lo).max(-0.5)).clamp(0.0, 1.0)
    }
}

/// リミッタに入る RF の割合から、復調後の S/N に効く実効のレベルを求める
pub(crate) fn limiter(rf: f32) -> f32 {
    let r = LIMITER_LEVEL / rf.max(1e-3);
    (rf / (1.0 + r.powi(4))).max(0.02)
}

/// 走行系の状態
#[derive(Clone, Debug)]
pub struct Deck {
    mode: TapeMode,
    /// テープの位置 [トラック] (走査の始まり)
    pos: f64,
    /// 速さ [トラック/走査]
    vel: f64,
    /// ドラムの速度補正が追従している速さ
    drum: f64,
    /// スチルで止める位置
    stop_at: Option<f64>,
    /// サーチ・再生の位相の基準
    reference: f64,
    /// 目標の速さに着いて位相の制御に入った
    engaged: bool,
    /// 通常再生の位相に入っている
    locked: bool,
    scans: u64,
}

impl Deck {
    /// `pos` [トラック] から始める。`playing` なら通常再生の速さで走っている
    pub fn new(pos: f64, playing: bool) -> Self {
        let vel = if playing { 1.0 } else { 0.0 };
        Self { mode: TapeMode::Play, pos: pos.max(0.0), vel, drum: vel, stop_at: None, reference: 0.0, engaged: false, locked: false, scans: 0 }
    }

    pub fn mode(&self) -> TapeMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: TapeMode) {
        if mode != self.mode {
            self.mode = mode;
            self.stop_at = None;
            self.locked = false;
            self.engaged = false;
        }
    }

    /// テープの位置 [トラック = フィールド]
    pub fn position(&self) -> f64 {
        self.pos
    }

    pub fn velocity(&self) -> f64 {
        self.vel
    }

    /// 通常再生の速さと位相に落ち着いた
    pub fn locked(&self) -> bool {
        self.mode == TapeMode::Play && self.locked
    }

    /// テープを `pos` に置き直す (速さはそのまま)
    pub fn seek(&mut self, pos: f64) {
        self.pos = pos.max(0.0);
        self.stop_at = None;
        self.locked = false;
        self.engaged = false;
    }

    /// 1 走査進め、その走査で読めるものを返す。`parity` は走査するヘッド (= 出力フィールドの偶奇)、
    /// `head_switch_lines` は有効映像の下端からヘッド切替までのライン数
    pub fn step(&mut self, p: &DeckParams, s: &Standard, parity: u8, head_switch_lines: usize, seed: u64) -> DeckScan {
        let mut rng = Rng::derive(seed, self.scans, 0, STREAM_DECK);
        self.servo(p, s, parity, &mut rng);
        let scan = self.scan(p, s, parity, head_switch_lines);
        self.pos = (self.pos + self.vel).max(0.0);
        // 停止位置に届いたら止める (次の走査からスチル)
        if self.stop_at.is_some_and(|t| (t - self.pos).abs() < 1e-3) {
            self.vel = 0.0;
        }
        self.drum += (self.vel - self.drum) * (1.0 - (-1.0 / (DRUM_TAU_S * s.field_rate)).exp()) as f64;
        self.scans += 1;
        scan
    }

    /// キャプスタン (リール) の速さを決める
    fn servo(&mut self, p: &DeckParams, s: &Standard, parity: u8, rng: &mut Rng) {
        let accel = 9.0 / (p.accel_ms.max(20.0) as f64 * 1e-3 * s.field_rate as f64);
        let n = p.search_speed.clamp(2.0, 31.0) as f64;
        let target = match self.mode {
            TapeMode::Play => 1.0,
            TapeMode::Cue => n,
            TapeMode::Review => -n,
            TapeMode::Still | TapeMode::Stop => return self.brake(p, accel),
        };
        self.vel += (target - self.vel).clamp(-accel, accel);
        if (self.vel - target).abs() > 1e-6 && !self.engaged {
            self.locked = false;
            self.engaged = false;
            return;
        }
        if !self.engaged {
            // 位相の基準はヘッドの偶奇 (走査の始まりで自分のアジマスのトラックに乗る)。
            // 奇数倍なら次の走査でもそのまま合うので、ノイズバーは両フィールドで同じ位置に出る
            self.engaged = true;
            self.reference = parity as f64;
        }
        // CTL パルスは 1 フレーム (2 トラック) に 1 つなので、位相誤差は 2 トラックで一周する
        let tracking = p.tracking as f64;
        let phase = self.pos - self.reference - tracking;
        let err = phase - 2.0 * (phase / 2.0).round();
        if self.mode == TapeMode::Play || p.servo == SearchServo::Capstan {
            self.vel -= (0.12 * err).clamp(-0.25, 0.25);
            self.locked = err.abs() < 0.08;
        } else {
            // 周波数だけの制御: 負荷の変動ぶん速さがふらつき、位相は決まらない
            self.vel *= 1.0 + 0.004 * rng.normal() as f64 + 0.0015;
        }
        self.reference = (self.reference + target).rem_euclid(2.0);
    }

    /// スチル: 減速し、ノイズの少ない位置 (サーボが決める) に止める
    fn brake(&mut self, p: &DeckParams, accel: f64) {
        let target = *self.stop_at.get_or_insert_with(|| {
            let natural = self.pos + self.vel * self.vel.abs() / (2.0 * accel);
            let snap = |step: f64, phase: f64| {
                let k = (natural - phase) / step;
                step * if self.vel < 0.0 { k.floor() } else { k.ceil() } + phase
            };
            let t = match p.heads {
                // 止めた位置のまま (標準の 2 ヘッドに位置決めはない)
                HeadSet::Two => natural,
                // Ch.1 (偶数) のトラックに合わせ、Ch.2 が隣を読む
                HeadSet::WideTwo => snap(2.0, 0.75 + p.tracking as f64),
                // 走査の中央でトラックの中心を通る
                HeadSet::Four => snap(1.0, 0.5 + p.tracking as f64),
            };
            // テープの頭より前には止まれない
            if t < 0.0 { t + 2.0 } else { t }
        });
        let rem = target - self.pos;
        let speed = (2.0 * accel * rem.abs()).sqrt().min(self.vel.abs().max(0.3)).min(rem.abs());
        self.vel = speed * rem.signum();
    }

    fn scan(&self, p: &DeckParams, s: &Standard, parity: u8, head_switch_lines: usize) -> DeckScan {
        let alpha = p.tape_speed.alignment();
        let width = p.tape_speed.head_width();
        let (hf, vel) = (s.total_lines_per_field as f32, self.vel);
        // ドラムの速度補正の後、1 走査で出てくるライン数 (キューで減り、レビューで増える)
        let lines_per_scan = hf - alpha * (vel as f32 - 1.0);
        let active = s.active_raster_index(parity);
        let active_end = active + s.field_lines;
        // バッファの先頭が走査の何ライン目か (前のバッファの下端でヘッドが切り替わっている)
        let lead = (s.stream_lines(1 - parity) - (s.active_raster_index(1 - parity) + s.field_lines)) + head_switch_lines;
        // 1 走査が長くなっても、切替は垂直同期の手前まで (その先は画面の外)
        let head_switch = (((active_end - head_switch_lines) as f32 - alpha * (vel as f32 - 1.0)).round().max(0.0) as usize).min(active_end + 3);

        let main = match p.heads {
            HeadSet::WideTwo if parity == 0 => Head { lo: -0.5, hi: 59.0 / 49.0 - 0.5, azimuth: 0 },
            HeadSet::WideTwo => Head { lo: -0.5, hi: 79.0 / 49.0 - 0.5, azimuth: 1 },
            _ => Head::centered(width, parity as i64),
        };
        // 4 ヘッドのスチルは、止まっているトラックと同じアジマスのヘッドで両フィールドとも読む
        let rest = (p.heads == HeadSet::Four && vel == 0.0).then(|| (self.pos - 0.5).round() as i64);
        let head = rest.map_or(main, |k| {
            let az = k.rem_euclid(2);
            // もう片方の組 (EP 用) のヘッドは幅が狭い
            Head::centered(if az == parity as i64 { width } else { 0.8 * width }, az)
        });

        // ドラムの補正が追いついていないぶんの水平周波数のずれ
        let slip = alpha * (vel - self.drum) as f32 / hf * s.line_samples as f32;
        let bend = (slip * AFC_LINES).clamp(-MAX_SKEW, MAX_SKEW);

        let u0 = self.pos;
        let mut out = DeckScan {
            tape: TapeScan { rf: vec![1.0; s.raster_lines], skew: vec![0.0; s.raster_lines], head_switch, lines: Vec::new(), locked: self.locked(), still: self.mode == TapeMode::Still && vel == 0.0 },
            rows: vec![None; s.field_lines],
        };
        for l in 0..s.raster_lines {
            out.tape.skew[l] = bend * (1.0 - (-(l as f32) / AFC_LINES).exp());
            let (u, next) = if l < head_switch {
                let n = (l + lead) as f64;
                (u0 + (vel - 1.0) * n / lines_per_scan as f64, false)
            } else {
                // 次のヘッドの走査の始まり
                (u0 + vel + (vel - 1.0) * (l - head_switch) as f64 / lines_per_scan as f64, true)
            };
            if next {
                let az = if rest.is_some() { head.azimuth } else { 1 - parity as i64 };
                let (k, overlap) = Head::centered(width, az).read(u);
                // 切替の直後はトラックの頭にある、1 つ前のフィールドの終わりの行
                let row = (s.field_lines + l - head_switch) as i32 - head_switch_lines as i32
                    + (alpha as f64 * (k as f64 - u0 - vel)).round() as i32;
                let picture = l < active_end && row < s.field_lines as i32;
                if picture {
                    out.rows[l - active] = Some(RowSource { track: k - 1, row });
                }
                // 垂直同期の区間は、差し込んだ同期で置き換えるなら常に読める
                if picture || !p.pseudo_vsync {
                    out.tape.rf[l] = limiter(overlap);
                }
                continue;
            }
            let (track, overlap) = match rest {
                Some(k) => (k, head.overlap(u, k)),
                None => head.read(u),
            };
            out.tape.rf[l] = limiter(overlap);
            if (active..active_end).contains(&l) {
                // 水平同期の揃うトラック配置なので、トラックを移っても行は整数で飛ぶ (LP の半ラインは補正済みとする)
                let shift = (alpha as f64 * (track as f64 - u0)).round() as i32;
                out.rows[l - active] = Some(RowSource { track, row: (l - active) as i32 + shift });
            }
        }
        out.tape.lines = image_lines(&out.rows, parity);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rarvs_core::timing::{NTSC, PAL};

    /// テープの傷を引くトラック: 通常再生はフィールド番号に任せ、4 ヘッドのスチルは同じトラックの同じ行を読み続ける
    #[test]
    fn tracks_for_the_flaws() {
        let p = DeckParams { enabled: true, ..Default::default() };
        let (_, play) = settle(&p, TapeMode::Play, 2);
        assert!(play.iter().all(|s| s.tape.tracks(&NTSC, 0).is_empty()));
        let (_, still) = settle(&p, TapeMode::Still, 2);
        let picture = |i: usize| {
            let a = NTSC.active_raster_index(i as u8);
            still[i].tape.tracks(&NTSC, i as u8)[a + 20..a + 200].to_vec()
        };
        let (a, b) = (picture(0), picture(1));
        assert!(a.iter().all(Option::is_some));
        assert_eq!(a, b);
    }

    /// `mode` に落ち着くまで回してから n 走査を返す
    fn settle(p: &DeckParams, mode: TapeMode, n: usize) -> (Deck, Vec<DeckScan>) {
        let mut d = Deck::new(100_000.0, true);
        d.set_mode(mode);
        for i in 0..240u64 {
            d.step(p, &NTSC, (i & 1) as u8, 5, 1);
        }
        let v = (0..n).map(|i| d.step(p, &NTSC, (i & 1) as u8, 5, 1)).collect();
        (d, v)
    }

    /// 有効映像の中で RF が落ちている帯の数と中心
    fn bars(s: &DeckScan) -> Vec<f32> {
        let a = NTSC.active_raster_index(0);
        let mut v = Vec::new();
        let mut start = None;
        for l in a..=a + NTSC.field_lines {
            let low = l < a + NTSC.field_lines && s.tape.rf[l] < 0.15;
            match (low, start) {
                (true, None) => start = Some(l),
                (false, Some(b)) => {
                    v.push(0.5 * (b + l) as f32);
                    start = None;
                }
                _ => {}
            }
        }
        v
    }

    /// トラックのずれ α は、テープ速度と 1H の記録長から決まる値と一致する
    #[test]
    fn alignment_follows_from_tape_speed() {
        for (std, writing, speeds) in [
            (&NTSC, 5.80, vec![(TapeSpeed::Sp, 33.35), (TapeSpeed::Lp, 16.67), (TapeSpeed::Ep, 11.12)]),
            (&PAL, 4.85, vec![(TapeSpeed::Sp, 23.39), (TapeSpeed::Lp, 11.70)]),
        ] {
            for (speed, mm_s) in speeds {
                let h = mm_s * 1e-3 / std.field_rate / (writing * std.line_time());
                assert!((h / speed.alignment() - 1.0).abs() < 0.02, "{speed:?}: {h}");
            }
        }
    }

    /// 9 倍のキューは 8 トラック横切って 4 本、レビューは 10 トラックで 5 本のノイズバーになる
    #[test]
    fn noise_bar_count_follows_track_crossings() {
        let p = DeckParams::default();
        let (_, cue) = settle(&p, TapeMode::Cue, 2);
        let (_, rev) = settle(&p, TapeMode::Review, 2);
        for s in &cue {
            assert_eq!(bars(s).len(), 4, "{:?}", bars(s));
        }
        for s in &rev {
            assert_eq!(bars(s).len(), 5, "{:?}", bars(s));
        }
    }

    /// キャプスタンを CTL にロックするとノイズバーは止まり、リール駆動では流れる
    #[test]
    fn capstan_lock_holds_noise_bars() {
        let drift = |servo| {
            let p = DeckParams { servo, ..Default::default() };
            let (_, v) = settle(&p, TapeMode::Cue, 90);
            let first = bars(&v[0])[1];
            v.iter().map(|s| bars(s).iter().map(|b| (b - first).abs()).fold(f32::MAX, f32::min)).fold(0.0, f32::max)
        };
        assert!(drift(SearchServo::Capstan) < 1.0);
        assert!(drift(SearchServo::Reel) > 8.0);
    }

    /// ドラムの速度補正で、1 走査のライン数はキューで約 5% 減り、レビューで約 6% 増える
    #[test]
    fn drum_correction_changes_scan_length() {
        let a = TapeSpeed::Sp.alignment();
        let h = NTSC.total_lines_per_field as f32;
        assert!((a * 9.0 / h - 0.05).abs() < 0.003);
        assert!((a * 11.0 / h - 0.06).abs() < 0.004);
        let p = DeckParams::default();
        let (_, play) = settle(&p, TapeMode::Play, 1);
        let (_, cue) = settle(&p, TapeMode::Cue, 1);
        assert_eq!(play[0].tape.head_switch - cue[0].tape.head_switch, 12);
    }

    /// 通常再生は 1 走査 1 トラックで、行もずれない
    #[test]
    fn still_only_while_stopped() {
        let p = DeckParams::default();
        let mut d = Deck::new(100.0, true);
        let mut run = |mode, n: u64| -> Vec<bool> {
            d.set_mode(mode);
            (0..n).map(|i| d.step(&p, &NTSC, (i & 1) as u8, 7, 1).tape.still).collect()
        };
        assert!(run(TapeMode::Play, 60).iter().all(|s| !s));
        assert!(run(TapeMode::Still, 60)[40..].iter().all(|s| *s));
        assert!(run(TapeMode::Play, 60).iter().all(|s| !s));
        assert!(run(TapeMode::Cue, 60).iter().all(|s| !s));
    }

    #[test]
    fn play_reads_one_track() {
        let (d, v) = settle(&DeckParams::default(), TapeMode::Play, 4);
        assert!(d.locked());
        for w in v.windows(2) {
            let t: Vec<i64> = w.iter().map(|s| s.rows[0].unwrap().track).collect();
            assert_eq!(t[1], t[0] + 1);
        }
        for s in &v {
            let t = s.rows[0].unwrap().track;
            for (j, r) in s.rows.iter().enumerate() {
                assert_eq!(*r, Some(RowSource { track: t, row: j as i32 }));
            }
            assert!(s.tape.rf.iter().all(|&r| r > 0.9));
        }
    }

    /// 4 ヘッドのスチルは両フィールドとも 1 本のトラックをノイズなしで読む。2 ヘッドでは消える部分が出る
    #[test]
    fn still_depends_on_heads() {
        let low = |heads| {
            let p = DeckParams { heads, ..Default::default() };
            let (d, v) = settle(&p, TapeMode::Still, 2);
            assert_eq!(d.velocity(), 0.0);
            let tracks: Vec<_> = v.iter().flat_map(|s| s.rows[..230].iter().flatten().map(|r| r.track)).collect();
            let single = tracks.iter().all(|t| *t == tracks[0]);
            let a = NTSC.active_raster_index(0);
            (v.iter().flat_map(|s| s.tape.rf[a..a + 230].iter().copied()).fold(1.0, f32::min), single)
        };
        let (four, single) = low(HeadSet::Four);
        assert!(four > 0.3 && single, "{four} {single}");
        assert!(low(HeadSet::WideTwo).0 > 0.2);
        assert!(low(HeadSet::Two).0 < 0.05);
    }

    /// 切り替えはすぐには終わらず、行き過ぎずに目標へ着く
    #[test]
    fn transitions_have_inertia() {
        let p = DeckParams::default();
        let mut d = Deck::new(100_000.0, true);
        d.set_mode(TapeMode::Cue);
        let mut n = 0;
        while d.velocity() < 8.7 {
            d.step(&p, &NTSC, (n & 1) as u8, 5, 1);
            n += 1;
            assert!(n < 100);
        }
        assert!(n > 10, "{n}");
        d.set_mode(TapeMode::Review);
        for i in 0..200 {
            d.step(&p, &NTSC, (i & 1) as u8, 5, 1);
        }
        assert!((d.velocity() + 9.0).abs() < 0.05);
        d.set_mode(TapeMode::Play);
        for i in 0..200 {
            d.step(&p, &NTSC, (i & 1) as u8, 5, 1);
        }
        assert!(d.locked());
    }
}
