//! MUSE デコーダ（Phase 2: 静止部・動き部の適応混合）。
//!
//! 1. レベル推定（ライン 1 = 239、ライン 2 = 16、クランプライン = 128 の線形回帰）
//! 2. 非線形ディエンファシス → 線形ディエンファシス（C 区間と YM 区間で別々）→ 逆伝送ガンマ
//! 3. 制御信号の復号（3 回繰り返しの多数決）。各フィールドの制御信号は次のフィールドに適用する
//! 4. 動き部（フィールド内補間）: 1 フィールドの標本だけから、YM は 32.4 MHz の五の目格子、C は 8.1 MHz の
//!    五の目格子を埋めて画像にする。[中村93] の簡易型デコーダはこれだけで全画面を作る。
//! 5. 静止部（フレーム間・フィールド間補間）: 同じパリティの連続 2 フレームの標本を重ねて 32.4 MHz にし、
//!    24.3 MHz に変換してフィールドオフセット位相の列（48.6 MHz 格子の 1 つおき）に置き、残りを五の目補間で
//!    埋める。C は 4 フィールド分の標本を 16.2 MHz 格子に置いて補間する。前フレームは、伝送された全体
//!    動きベクトルの分ずらして使う（動き補償）。
//! 6. 動き検出: 2 フレーム前（標本位相が同じ）との差を低域通過し、しきい値で 0〜1 の動き量にする。
//!    制御信号の動き情報（完全静止・シーンチェンジ）、感度（b14）、2 フレーム検出禁止（b15）に従う。
//! 7. 動き量で静止部と動き部を線形に混ぜ、逆マトリクスと逆ガンマで R'G'B' にする。
//!
//! 補間・動き検出の方式は規格に記述がないため `reference` 実装（[`crate::interp`]）。

use crate::colorimetry::{c_inverse_transmission_gamma, gamma, inverse_matrix, ym_inverse_transmission_gamma, Ymc};
use crate::control::{self, ControlWord, SLOTS};
use crate::emphasis::{deemphasize_section, nonlinear_deemphasis_code};
use crate::encoder::{C_CODE_SCALE, C_GAIN, C_NORM};
use crate::format::{
    level, Chroma, Field, ACTIVE_LINES_PER_FIELD, CLOCKS_PER_LINE, C_SAMPLES_PER_LINE, DECODED_HEIGHT, DECODED_WIDTH,
    LINES_PER_FRAME, YM_SAMPLES_PER_LINE,
};
use crate::interp::{fill_quincunx, UniformResampler};
use crate::lattice::{self, Convention, Phases};
use crate::motion::{info, Vector};
use crate::signal::{frame_row, MuseFrame, Picture};
use rayon::prelude::*;

const ROWS: usize = ACTIVE_LINES_PER_FIELD as usize;
/// 16.2 MHz 格子の列数（YM 1 ライン分）。
const GRID16: usize = YM_SAMPLES_PER_LINE;
/// 32.4 MHz 格子の列数。
const GRID32: usize = 2 * YM_SAMPLES_PER_LINE;
/// 8.1 MHz 格子の列数（C の 1 フィールド内の格子）。
const GRID8: usize = 2 * C_SAMPLES_PER_LINE;
/// YM の符号値の振れ幅（差を符号値で測るため）。
const CODE_RANGE: f32 = level::YM_WHITE - level::YM_BLACK;

/// デコーダの種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DecoderMode {
    /// フルスペック: 静止部・動き部・動き検出・混合をすべて行う。
    #[default]
    Full,
    /// 簡易型（[中村93] の Home 1125 方式）: すべてフィールド内補間で作る。「すべて動き」に固定したのと同じ。
    IntraField,
    /// 「すべて静止」に固定する: すべてフレーム間・フィールド間補間で作る。
    InterFrame,
}

/// デコーダの設定。
#[derive(Debug, Clone, Copy)]
pub struct DecoderConfig {
    /// 位相ビットと標本位置の対応の規約。
    pub convention: Convention,
    /// エンファシスを戻す。
    pub emphasis: bool,
    /// ライン 1・2・クランプラインからレベルを推定する（偽なら入力を符号値とみなす）。
    pub estimate_levels: bool,
    /// デコーダの種類。
    pub mode: DecoderMode,
    /// 動き検出のしきい値（符号値の差、低域通過後）。この下限以下は静止、上限以上は動き。
    /// 制御信号で低感度（b14）が指定されたフィールドでは 2 倍にする。
    pub motion_threshold: (f32, f32),
}

impl Default for DecoderConfig {
    fn default() -> Self {
        Self {
            convention: Convention::default(),
            emphasis: true,
            estimate_levels: true,
            mode: DecoderMode::default(),
            motion_threshold: (2.0, 6.0),
        }
    }
}

/// 1 フレーム分の復号途中の標本。
#[derive(Clone)]
struct FrameSamples {
    /// フィールド 2 つ × 516 行 × 374: 線形 YM。
    ym: Vec<f32>,
    /// フィールド 2 つ × 516 行 × 94: 色差（+3 dB を戻した線形値）。
    c: Vec<f32>,
    /// フィールドごとに、フィールド内補間で埋めた 32.4 MHz 格子の YM（516 行 × 748）。
    y32: [Vec<f32>; 2],
    /// 各フィールドに適用する制御語。
    ctl: [ControlWord; 2],
}

/// 線形光の YM と色差の平面（処理格子 1122 × 1032）。色差は R−YM と (B−YM)×4/5。
struct Planes {
    ym: Vec<f32>,
    cr: Vec<f32>,
    cb: Vec<f32>,
}

/// 1 フレームの復号情報。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameInfo {
    /// 推定したレベル（測定値 = a × 符号値 + b）の (a, b)。
    pub levels: (f32, f32),
    /// 第 1・第 2 フィールドに含まれていた制御信号の復号結果。
    pub control: [control::Decoded; 2],
    /// 第 1・第 2 フィールドに適用した位相ビット。
    pub phases: [Phases; 2],
    /// 第 1・第 2 フィールドに適用した全体動きベクトル。
    pub vectors: [Vector; 2],
    /// 第 1 フィールドの位相を、前フレームの制御信号ではなく第 2 フィールドから推定した。
    pub first_field_phase_inferred: bool,
    /// 動き部として扱った割合（動き量の平均、0〜1）。
    pub moving_fraction: f32,
}

/// MUSE デコーダ。
pub struct Decoder {
    cfg: DecoderConfig,
    /// 1 フレーム前。
    prev1: Option<FrameSamples>,
    /// 2 フレーム前（動き検出用）。
    prev2: Option<FrameSamples>,
    /// 前フレームの第 2 フィールドの制御信号（このフレームの第 1 フィールド用）。
    pending: Option<ControlWord>,
    /// 前フレームの動き量（時間方向に少し残すため）。
    prev_motion: Option<Vec<f32>>,
    last_info: Option<FrameInfo>,
}

/// ライン 1・2・クランプラインの平均から、測定値 = a × 符号値 + b を最小二乗で求める。
pub fn estimate_levels(frame: &MuseFrame) -> (f32, f32) {
    let mean = |line: u16, clocks: std::ops::RangeInclusive<u16>| {
        let n = clocks.clone().count() as f32;
        clocks.map(|c| frame.at(line, c)).sum::<f32>() / n
    };
    let high = mean(1, 20..=215);
    let low = mean(2, 20..=215);
    let gray = 0.5 * (mean(563, 128..=383) + mean(1125, 128..=383));
    let pts = [(level::LOW, low), (level::GRAY, gray), (level::HIGH, high)];
    let mx = pts.iter().map(|p| p.0).sum::<f32>() / 3.0;
    let my = pts.iter().map(|p| p.1).sum::<f32>() / 3.0;
    let sxy: f32 = pts.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum();
    let sxx: f32 = pts.iter().map(|p| (p.0 - mx) * (p.0 - mx)).sum();
    let a = sxy / sxx;
    (a, my - a * mx)
}

/// 連続した標本列からフレームの先頭（ライン 1 のクロック 1）を探す。標本は 16.2 MHz で位相が合っているとする。
///
/// HD の極性（ライン 1 立ち上がり、ライン 2・3 立ち下がり、以後交互）だけを使う。最低 2 フレーム分あるとよい。
pub fn find_frame_start(samples: &[f32]) -> Option<usize> {
    let w = CLOCKS_PER_LINE as usize;
    let frame_len = w * LINES_PER_FRAME as usize;
    if samples.len() < frame_len + w {
        return None;
    }
    // ヘッダの形: クロック 2〜5 と 7〜10 が平ら、クロック 6 がその中間。
    // 帯域制限された実信号では平らな区間の端がなまるので、内側のクロック 3・4 と 8・9 だけを見る
    // 戻り値は (左の平らな区間の平均, 右の平らな区間の平均)
    let plateaus = |off: usize| -> Option<(f32, f32)> {
        let a = &samples[off + 2..off + 4];
        let b = &samples[off + 7..off + 9];
        let mean = |s: &[f32]| s.iter().sum::<f32>() / s.len() as f32;
        let (lo, hi) = (mean(a), mean(b));
        let step = hi - lo;
        let flat = |s: &[f32], m: f32| s.iter().all(|&v| (v - m).abs() < 0.2 * step.abs());
        let mid = samples[off + 5];
        let centered = (mid - 0.5 * (lo + hi)).abs() < 0.25 * step.abs();
        if step.abs() < 1e-6 || !flat(a, lo) || !flat(b, hi) || !centered { None } else { Some((lo, hi)) }
    };
    let polarity = |off: usize| plateaus(off).map(|(lo, hi)| hi > lo);
    let lines = (samples.len() - w) / w;
    // 本物のヘッダは、隣のラインで左右の平らな区間の値がそっくり入れ替わる（64/192 ↔ 192/64）。
    // ヘッダの右端と C 区間（灰色で平らなとき）の組み合わせも極性は交互になるが、片側しか変わらない
    let swapped = |p: Option<(f32, f32)>, q: Option<(f32, f32)>| match (p, q) {
        (Some((a0, b0)), Some((a1, b1))) => {
            let tol = 0.25 * (b0 - a0).abs();
            (a0 - b1).abs() < tol && (b0 - a1).abs() < tol
        }
        _ => false,
    };
    let best_px = (0..w).max_by_key(|&px| {
        (1..lines.min(400)).filter(|&l| swapped(plateaus((l - 1) * w + px), plateaus(l * w + px))).count()
    })?;
    let n_lines = (samples.len() - best_px - 10) / w;
    let pol: Vec<Option<bool>> = (0..n_lines).map(|l| polarity(l * w + best_px)).collect();
    // 立ち下がりが 2 ライン続く所がライン 2・3
    let start = (1..n_lines.saturating_sub(1)).find(|&l| pol[l] == Some(false) && pol[l + 1] == Some(false) && pol[l - 1] == Some(true))?;
    let line1 = start - 1;
    Some(line1 * w + best_px)
}

fn phases_of(w: &ControlWord) -> Phases {
    Phases { b1: w.ym_field_phase, b9: w.ym_frame_phase, b10: w.c_frame_phase }
}

fn vector_of(w: &ControlWord) -> Vector {
    Vector { h: w.motion_h, v: w.motion_v }
}

/// 処理格子の行 `r` が、どのフィールドの何行目か。
fn field_of_frame_row(r: usize) -> (usize, usize) {
    if r % 2 == 1 { (0, (r - 1) / 2) } else { (1, r / 2) }
}

const FIELDS: [Field; 2] = [Field::First, Field::Second];

impl Decoder {
    /// デコーダを作る。
    pub fn new(cfg: DecoderConfig) -> Self {
        Self { cfg, prev1: None, prev2: None, pending: None, prev_motion: None, last_info: None }
    }

    /// 設定を変える（前フレームなどの状態は保つ）。
    pub fn set_config(&mut self, cfg: DecoderConfig) {
        self.cfg = cfg;
    }

    /// 直前に復号したフレームの情報。
    pub fn last_info(&self) -> Option<&FrameInfo> {
        self.last_info.as_ref()
    }

    /// 1 フレームを復号する。前フレームが無い最初のフレームは、フィールド内補間だけで作る。
    pub fn decode(&mut self, input: &MuseFrame) -> Option<Picture> {
        let levels = if self.cfg.estimate_levels { estimate_levels(input) } else { (1.0, 0.0) };
        let mut frame = input.clone();
        for v in frame.data.iter_mut() {
            *v = (*v - levels.1) / levels.0;
        }

        // 制御信号（ディエンファシスの影響を受けない区間）
        let ctl = FIELDS.map(|f| {
            let first = *f.control_lines().start();
            let mut slots = [0u8; SLOTS];
            for (s, slot) in slots.iter_mut().enumerate() {
                let (dl, clock) = control::slot_position(s);
                let line = frame.line(first + dl);
                *slot = control::levels_to_codeword(&line[clock as usize - 1..]);
            }
            let mut d = control::decode_slots(&slots);
            // 値を決められなかった群があれば、動きベクトルは使わず、動き情報は「通常」にする
            if d.lost_groups > 0 {
                d.word.motion_h = 0;
                d.word.motion_v = 0;
                d.word.motion_info = info::NORMAL;
            }
            d
        });
        let second = ctl[0].word;
        let (first, inferred) = match self.pending {
            Some(w) => (w, false),
            // 前フレームが無いときは、同じフレームの第 2 フィールドから推定する（b1・b9・b10 ともフィールドごとに反転）
            None => (
                ControlWord {
                    ym_field_phase: !second.ym_field_phase,
                    ym_frame_phase: !second.ym_frame_phase,
                    c_frame_phase: !second.c_frame_phase,
                    ..second
                },
                true,
            ),
        };
        self.pending = Some(ctl[1].word);
        let applied = [first, second];

        let cur = self.demodulate(&frame, applied);
        let moving = self.intra_picture(&cur);
        let (planes, moving_fraction) = match (self.cfg.mode, &self.prev1) {
            (DecoderMode::IntraField, _) | (_, None) => (moving, 1.0),
            (DecoderMode::InterFrame, Some(prev)) => (self.still_picture(prev, &cur), 0.0),
            (DecoderMode::Full, Some(prev)) => {
                let still = self.still_picture(prev, &cur);
                let (m, detected) = self.detect_motion(&cur);
                let frac = m.iter().sum::<f32>() / m.len() as f32;
                let mix = |s: Vec<f32>, mv: Vec<f32>| -> Vec<f32> {
                    s.par_iter().zip(&mv).zip(&m).map(|((&s, &v), &k)| s + (v - s) * k).collect()
                };
                let p = Planes { ym: mix(still.ym, moving.ym), cr: mix(still.cr, moving.cr), cb: mix(still.cb, moving.cb) };
                self.prev_motion = if detected { Some(m) } else { None };
                (p, frac)
            }
        };

        self.last_info = Some(FrameInfo {
            levels,
            control: ctl,
            phases: applied.map(|w| phases_of(&w)),
            vectors: applied.map(|w| vector_of(&w)),
            first_field_phase_inferred: inferred,
            moving_fraction,
        });
        self.prev2 = self.prev1.take();
        self.prev1 = Some(cur);
        Some(to_picture(&planes))
    }

    /// ディエンファシスと逆ガンマで、フィールドごとの標本にする。フィールド内補間の 32.4 MHz 格子も作る。
    fn demodulate(&self, frame: &MuseFrame, ctl: [ControlWord; 2]) -> FrameSamples {
        let mut ym = vec![0.0; 2 * ROWS * YM_SAMPLES_PER_LINE];
        let mut c = vec![0.0; 2 * ROWS * C_SAMPLES_PER_LINE];
        let emphasis = self.cfg.emphasis;
        // 行 = フィールド fp の r 行目（fp * ROWS + r）
        ym.par_chunks_mut(YM_SAMPLES_PER_LINE).zip(c.par_chunks_mut(C_SAMPLES_PER_LINE)).enumerate().for_each(
            |(idx, (out, c_out))| {
                let (fp, r) = (idx / ROWS, idx % ROWS);
                let field = FIELDS[fp];
                let mut nl = [0.0f32; CLOCKS_PER_LINE as usize];
                let line = field.ym_line(r as u16);
                let src = frame.line(line);
                if emphasis {
                    for (n, &v) in nl[106..].iter_mut().zip(&src[106..]) {
                        *n = nonlinear_deemphasis_code(v);
                    }
                    deemphasize_section(&nl[106..], [level::GRAY; 3], [level::GRAY; 3], out);
                } else {
                    out.copy_from_slice(&src[106..]);
                }
                for v in out.iter_mut() {
                    *v = ym_inverse_transmission_gamma(level::code_to_ym(v.clamp(level::YM_BLACK, level::YM_WHITE)));
                }

                let cline = field.c_line(r as u16);
                let src = frame.line(cline);
                let out = c_out;
                if emphasis {
                    for (n, &v) in nl[11..105].iter_mut().zip(&src[11..105]) {
                        *n = nonlinear_deemphasis_code(v);
                    }
                    deemphasize_section(&nl[11..105], [src[10], src[9], src[8]], [level::GRAY; 3], out);
                } else {
                    out.copy_from_slice(&src[11..105]);
                }
                for v in out.iter_mut() {
                    let y = ((*v - level::GRAY) / C_CODE_SCALE).clamp(-1.0, 1.0);
                    *v = c_inverse_transmission_gamma(y) / (C_GAIN * C_NORM);
                }
            },
        );
        let y32 = [0, 1].map(|fp| self.field_y32(&ym, fp, phases_of(&ctl[fp]).b9));
        FrameSamples { ym, c, y32, ctl }
    }

    /// 1 フィールドの YM 標本を 32.4 MHz の五の目格子（行ごとに位相が 1 標本ずれる）に置き、残りを埋める。
    fn field_y32(&self, ym: &[f32], fp: usize, b9: bool) -> Vec<f32> {
        let conv = self.cfg.convention;
        let field = FIELDS[fp];
        let mut grid = vec![0.0f32; ROWS * GRID32];
        let mut phase = [false; 2]; // 行の偶奇ごとの「右側」
        for r in 0..ROWS {
            let line = field.ym_line(r as u16);
            let k0 = ((lattice::ym_first_position(line, b9, conv) - lattice::YM_LEFT) / 3) as usize;
            phase[r % 2] = k0 == 1;
            let src = &ym[(fp * ROWS + r) * YM_SAMPLES_PER_LINE..][..YM_SAMPLES_PER_LINE];
            for (i, &v) in src.iter().enumerate() {
                grid[r * GRID32 + k0 + 2 * i] = v;
            }
        }
        fill_quincunx(&mut grid, GRID32, ROWS, |r, k| (k % 2 == 1) == phase[r % 2]);
        grid
    }

    /// 動き部: フィールド内補間だけで作った画像。
    fn intra_picture(&self, cur: &FrameSamples) -> Planes {
        let conv = self.cfg.convention;
        let (w, h) = (DECODED_WIDTH, DECODED_HEIGHT);
        // YM: 32.4 MHz 格子（位置 2 + 3k）から処理格子の列 x（位置 2 + 2x）へ
        let left = lattice::YM_LEFT as f64;
        let ym_rs = UniformResampler::new(GRID32, left, 3.0, (0..w).map(|x| left + 2.0 * x as f64));
        let mut ym = vec![0.0f32; w * h];
        ym.par_chunks_mut(w).enumerate().for_each(|(fr, out)| {
            let (fp, r) = field_of_frame_row(fr);
            ym_rs.apply(&cur.y32[fp][r * GRID32..(r + 1) * GRID32], out);
        });

        // C: 同じ色のライン（1 つおき）を、8.1 MHz 格子（位置 6·fp + 12n）の五の目格子に置いて埋める。
        // grids[fp][ci] = (先頭行 r0, 行数, 埋めた格子)
        let grids: Vec<Vec<(usize, usize, Vec<f32>)>> = FIELDS
            .into_iter()
            .enumerate()
            .map(|(fp, field)| {
                let b10 = phases_of(&cur.ctl[fp]).b10;
                (0..2)
                    .map(|ci| {
                        let want = if ci == 0 { Chroma::RMinusY } else { Chroma::BMinusY };
                        let r0 = if Chroma::of_line(field.c_line(0)) == want { 0 } else { 1 };
                        let q_rows = (ROWS - r0).div_ceil(2);
                        let mut grid = vec![0.0f32; q_rows * GRID8];
                        let mut known = vec![false; q_rows * GRID8];
                        for q in 0..q_rows {
                            let r = r0 + 2 * q;
                            let cline = field.c_line(r as u16);
                            let src = &cur.c[(fp * ROWS + r) * C_SAMPLES_PER_LINE..][..C_SAMPLES_PER_LINE];
                            for (i, &v) in src.iter().enumerate() {
                                let n = ((lattice::c_position(cline, i, b10, conv) - 6 * fp as u32) / 12) as usize;
                                if n < GRID8 {
                                    grid[q * GRID8 + n] = v;
                                    known[q * GRID8 + n] = true;
                                }
                            }
                        }
                        fill_quincunx(&mut grid, GRID8, q_rows, |q, n| known[q * GRID8 + n]);
                        (r0, q_rows, grid)
                    })
                    .collect()
            })
            .collect();
        let c_rs = [0, 1].map(|fp| UniformResampler::new(GRID8, 6.0 * fp as f64, 12.0, (0..w).map(|x| 2.0 + 2.0 * x as f64)));
        let mut cplanes = [vec![0.0f32; w * h], vec![0.0f32; w * h]];
        for (ci, plane) in cplanes.iter_mut().enumerate() {
            plane.par_chunks_mut(w).enumerate().for_each(|(fr, out)| {
                let (fp, r) = field_of_frame_row(fr);
                let (r0, q_rows, grid) = &grids[fp][ci];
                let (r0, q_rows) = (*r0, *q_rows);
                let qf = ((r as f32 - r0 as f32) / 2.0).clamp(0.0, (q_rows - 1) as f32);
                let q0 = qf.floor() as usize;
                let q1 = (q0 + 1).min(q_rows - 1);
                let t = qf - q0 as f32;
                let mut row = [0.0f32; GRID8];
                for (n, v) in row.iter_mut().enumerate() {
                    *v = grid[q0 * GRID8 + n] * (1.0 - t) + grid[q1 * GRID8 + n] * t;
                }
                c_rs[fp].apply(&row, out);
            });
        }
        let [cr, cb] = cplanes;
        Planes { ym, cr, cb }
    }

    /// 静止部: 連続 2 フレーム（`prev`, `cur`）から再構成する。前フレームは全体動きベクトルの分ずらして使う。
    fn still_picture(&self, prev: &FrameSamples, cur: &FrameSamples) -> Planes {
        let conv = self.cfg.convention;
        let (w, h) = (DECODED_WIDTH, DECODED_HEIGHT);
        let mut ym = vec![0.0f32; w * h];
        let mut b1_of_row = [false; 2]; // [偶数行, 奇数行]
        for (fp, field) in FIELDS.into_iter().enumerate() {
            b1_of_row[frame_row(field, 0) % 2] = phases_of(&cur.ctl[fp]).b1;
        }
        // 32.4 MHz 格子（位置 2 + 3k）から、フィールドオフセット位相の列 2j + b1（位置 2 + 2·列）へ
        let left = lattice::YM_LEFT as f64;
        let rs = [false, true]
            .map(|b1| UniformResampler::new(GRID32, left, 3.0, (0..w / 2).map(|j| left + 2.0 * (2 * j + b1 as usize) as f64)));
        ym.par_chunks_mut(w).enumerate().for_each(|(fr, out)| {
            let (fp, r) = field_of_frame_row(fr);
            let field = FIELDS[fp];
            let ph = phases_of(&cur.ctl[fp]);
            let mv = vector_of(&cur.ctl[fp]);
            let mut s32 = [0.0f32; GRID32];
            // 前フレームの、動きの分だけ戻した位置（現フレームの位置 p ← 前フレームの p − d）
            let src_row = (fr as isize - mv.v as isize).clamp(0, h as isize - 1) as usize;
            let (sfp, sr) = field_of_frame_row(src_row);
            let prow = &prev.y32[sfp][sr * GRID32..(sr + 1) * GRID32];
            for (k, s) in s32.iter_mut().enumerate() {
                *s = prow[(k as isize - mv.h as isize).clamp(0, GRID32 as isize - 1) as usize];
            }
            let line = field.ym_line(r as u16);
            let src = &cur.ym[(fp * ROWS + r) * YM_SAMPLES_PER_LINE..][..YM_SAMPLES_PER_LINE];
            for (i, &v) in src.iter().enumerate() {
                let k = ((lattice::ym_position(line, i, ph.b9, conv) - lattice::YM_LEFT) / 3) as usize;
                s32[k] = v;
            }
            let rs = &rs[ph.b1 as usize];
            for j in 0..w / 2 {
                out[2 * j + ph.b1 as usize] = rs.eval(&s32, j);
            }
        });
        fill_quincunx(&mut ym, w, h, |y, x| (x % 2 == 1) == b1_of_row[y % 2]);

        // 色差: 16.2 MHz 格子（位置 6n）に 4 フィールド分を置く。前フレームは動きの分ずらして置く
        let mut planes = [vec![0.0f32; GRID16 * h], vec![0.0f32; GRID16 * h]];
        let mut known = [vec![false; GRID16 * h], vec![false; GRID16 * h]];
        for (fs, is_prev) in [(prev, true), (cur, false)] {
            for (fp, field) in FIELDS.into_iter().enumerate() {
                let b10 = phases_of(&fs.ctl[fp]).b10;
                let mv = if is_prev { vector_of(&cur.ctl[fp]) } else { Vector::default() };
                for r in 0..ROWS {
                    let cline = field.c_line(r as u16);
                    let ci = match Chroma::of_line(cline) {
                        Chroma::RMinusY => 0,
                        Chroma::BMinusY => 1,
                    };
                    let fr = frame_row(field, r) as isize + mv.v as isize;
                    if fr < 0 || fr >= h as isize {
                        continue;
                    }
                    let fr = fr as usize;
                    let src = &fs.c[(fp * ROWS + r) * C_SAMPLES_PER_LINE..][..C_SAMPLES_PER_LINE];
                    for (i, &v) in src.iter().enumerate() {
                        let pos = lattice::c_position(cline, i, b10, conv) as f32 + 3.0 * mv.h as f32;
                        let n = (pos / 6.0).round();
                        if n >= 0.0 && (n as usize) < GRID16 {
                            planes[ci][fr * GRID16 + n as usize] = v;
                            known[ci][fr * GRID16 + n as usize] = true;
                        }
                    }
                }
            }
        }
        planes.par_iter_mut().zip(known.par_iter()).for_each(|(p, k)| fill_sparse_rows(p, k, GRID16, h));
        // 48.6 MHz の列 x は位置 2 + 2x、16.2 MHz の列 n は位置 6n
        let lerp: Vec<(usize, usize, f32)> = (0..w)
            .map(|x| {
                let fx = ((2.0 + 2.0 * x as f32) / 6.0).min((GRID16 - 1) as f32);
                let n0 = fx.floor() as usize;
                (n0, (n0 + 1).min(GRID16 - 1), fx - n0 as f32)
            })
            .collect();
        let mut cplanes = [vec![0.0f32; w * h], vec![0.0f32; w * h]];
        for (out, p) in cplanes.iter_mut().zip(&planes) {
            out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
                let src = &p[y * GRID16..(y + 1) * GRID16];
                for (o, &(n0, n1, t)) in row.iter_mut().zip(&lerp) {
                    *o = src[n0] * (1.0 - t) + src[n1] * t;
                }
            });
        }
        let [cr, cb] = cplanes;
        Planes { ym, cr, cb }
    }

    /// 動き量（0〜1、処理格子 1122 × 1032）を求める。
    ///
    /// 標準は 2 フレーム前（標本位相が同じ）との差。2 フレーム検出禁止（b15）のフィールドでは 1 フレーム前との差
    /// （前フレームはフィールド内補間した値なので、細かい模様では動きと判定されやすい）を使う。
    /// どちらも全体動きベクトルで補償した位置と比べる。
    /// 戻り値の 2 つ目は、実際に差から検出できたか（2 フレーム前が無く「全部動き」とした場合は偽）。
    fn detect_motion(&self, cur: &FrameSamples) -> (Vec<f32>, bool) {
        let conv = self.cfg.convention;
        let (w, h) = (DECODED_WIDTH, DECODED_HEIGHT);
        let prev1 = self.prev1.as_ref().expect("detect_motion needs the previous frame");
        let mut m = vec![1.0f32; w * h];
        let mut d = vec![0.0f32; ROWS * GRID16];
        let mut tmp = vec![0.0f32; ROWS * GRID16];
        let mut detected = true;
        let mut forced_of_field = [None; 2];
        for (fp, field) in FIELDS.into_iter().enumerate() {
            let ctl = &cur.ctl[fp];
            let two_frame = !ctl.inhibit_two_frame_detection;
            let (reference, mv) = match (two_frame, &self.prev2) {
                (true, Some(p2)) => {
                    let a = vector_of(ctl);
                    let b = vector_of(&prev1.ctl[fp]);
                    (p2, (a.h as isize + b.h as isize, a.v as isize + b.v as isize))
                }
                (true, None) => {
                    // 2 フレーム前が無い: 全部動きとする
                    detected = false;
                    continue;
                }
                (false, _) => {
                    let a = vector_of(ctl);
                    (prev1, (a.h as isize, a.v as isize))
                }
            };
            let ph = phases_of(ctl);
            for r in 0..ROWS {
                let fr = frame_row(field, r);
                let src_row = (fr as isize - mv.1).clamp(0, h as isize - 1) as usize;
                let (sfp, sr) = field_of_frame_row(src_row);
                let rrow = &reference.y32[sfp][sr * GRID32..(sr + 1) * GRID32];
                let line = field.ym_line(r as u16);
                let src = &cur.ym[(fp * ROWS + r) * YM_SAMPLES_PER_LINE..][..YM_SAMPLES_PER_LINE];
                for (i, &v) in src.iter().enumerate() {
                    let k = ((lattice::ym_position(line, i, ph.b9, conv) - lattice::YM_LEFT) / 3) as isize;
                    let rv = rrow[(k - mv.0).clamp(0, GRID32 as isize - 1) as usize];
                    d[r * GRID16 + i] = (v - rv).abs() * CODE_RANGE;
                }
                // 色差の差（同じ位相の 2 フレーム前と、ずれが無いときだけ）
                if two_frame && mv == (0, 0) {
                    let cs = &cur.c[(fp * ROWS + r) * C_SAMPLES_PER_LINE..][..C_SAMPLES_PER_LINE];
                    let cr = &reference.c[(fp * ROWS + r) * C_SAMPLES_PER_LINE..][..C_SAMPLES_PER_LINE];
                    for (i, (a, b)) in cs.iter().zip(cr).enumerate() {
                        let dc = (a - b).abs() * CODE_RANGE;
                        for j in 4 * i..(4 * i + 4).min(GRID16) {
                            d[r * GRID16 + j] = d[r * GRID16 + j].max(dc);
                        }
                    }
                }
            }
            // 低域通過: 水平 5 標本、垂直 3 行（フィールド内）の箱型
            for r in 0..ROWS {
                for i in 0..GRID16 {
                    let lo = i.saturating_sub(2);
                    let hi = (i + 2).min(GRID16 - 1);
                    tmp[r * GRID16 + i] = d[r * GRID16 + lo..=r * GRID16 + hi].iter().sum::<f32>() / (hi - lo + 1) as f32;
                }
            }
            for r in 0..ROWS {
                let r0 = r.saturating_sub(1);
                let r1 = (r + 1).min(ROWS - 1);
                for i in 0..GRID16 {
                    d[r * GRID16 + i] = (r0..=r1).map(|rr| tmp[rr * GRID16 + i]).sum::<f32>() / (r1 - r0 + 1) as f32;
                }
            }
            let (mut t0, mut t1) = self.cfg.motion_threshold;
            if ctl.low_motion_sensitivity {
                t0 *= 2.0;
                t1 *= 2.0;
            }
            let forced = match ctl.motion_info {
                info::STILL => Some(0.0),
                info::SCENE_CHANGE => Some(1.0),
                _ => None,
            };
            forced_of_field[fp] = forced;
            for r in 0..ROWS {
                let fr = frame_row(field, r);
                for x in 0..w {
                    let i = (x / 3).min(GRID16 - 1);
                    m[fr * w + x] = ((d[r * GRID16 + i] - t0) / (t1 - t0)).clamp(0.0, 1.0);
                }
            }
        }
        // 静止部は隣の行（別フィールド）と隣の列も使うので、動き量を 3 行 × 7 列に広げる
        let mut wide = vec![0.0f32; w * h];
        for y in 0..h {
            for x in 0..w {
                let (x0, x1) = (x.saturating_sub(3), (x + 3).min(w - 1));
                wide[y * w + x] = m[y * w + x0..=y * w + x1].iter().cloned().fold(0.0, f32::max);
            }
        }
        for y in 0..h {
            let (y0, y1) = (y.saturating_sub(1), (y + 1).min(h - 1));
            for x in 0..w {
                m[y * w + x] = (y0..=y1).map(|yy| wide[yy * w + x]).fold(0.0, f32::max);
            }
        }
        // 前フレームの動き量を半分残す（動きの止まり際のちらつきを抑える）
        if let Some(pm) = &self.prev_motion {
            for (a, &b) in m.iter_mut().zip(pm) {
                *a = a.max(0.5 * b);
            }
        }
        // 制御信号の動き情報（完全静止・シーンチェンジ）は最後に上書きする
        for (fp, field) in FIELDS.into_iter().enumerate() {
            if let Some(v) = forced_of_field[fp] {
                for r in 0..ROWS {
                    let fr = frame_row(field, r);
                    m[fr * w..(fr + 1) * w].fill(v);
                }
            }
        }
        (m, detected)
    }
}

fn to_picture(p: &Planes) -> Picture {
    let (w, h) = (DECODED_WIDTH, DECODED_HEIGHT);
    let data = (0..w * h)
        .into_par_iter()
        .map(|i| inverse_matrix(Ymc { ym: p.ym[i], r_ym: p.cr[i], b_ym: p.cb[i] }).map(|v| gamma(v.clamp(0.0, 1.0))))
        .collect();
    Picture { width: w, height: h, data }
}

/// 疎な格子を埋める: 行内は既知点の間を線形補間し、既知点の無い行は上下の行から線形補間する。
fn fill_sparse_rows(plane: &mut [f32], known: &[bool], w: usize, h: usize) {
    let mut row_has = vec![false; h];
    for y in 0..h {
        let row = &mut plane[y * w..(y + 1) * w];
        let k = &known[y * w..(y + 1) * w];
        let idx: Vec<usize> = (0..w).filter(|&x| k[x]).collect();
        if idx.is_empty() {
            continue;
        }
        row_has[y] = true;
        for x in 0..w {
            if k[x] {
                continue;
            }
            let p = idx.partition_point(|&i| i < x);
            row[x] = if p == 0 {
                row[idx[0]]
            } else if p == idx.len() {
                row[idx[p - 1]]
            } else {
                let (a, b) = (idx[p - 1], idx[p]);
                row[a] + (row[b] - row[a]) * (x - a) as f32 / (b - a) as f32
            };
        }
    }
    let rows: Vec<usize> = (0..h).filter(|&y| row_has[y]).collect();
    if rows.is_empty() {
        return;
    }
    for y in 0..h {
        if row_has[y] {
            continue;
        }
        let p = rows.partition_point(|&r| r < y);
        let (a, b) = if p == 0 {
            (rows[0], rows[0])
        } else if p == rows.len() {
            (rows[p - 1], rows[p - 1])
        } else {
            (rows[p - 1], rows[p])
        };
        let t = if a == b { 0.0 } else { (y - a) as f32 / (b - a) as f32 };
        for x in 0..w {
            plane[y * w + x] = plane[a * w + x] * (1.0 - t) + plane[b * w + x] * t;
        }
    }
}
