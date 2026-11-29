//! MUSE デコーダ（Phase 1: 静止画、伝送路劣化なし）。
//!
//! 1. レベル推定（ライン 1 = 239、ライン 2 = 16、クランプライン = 128 の線形回帰）
//! 2. 非線形ディエンファシス → 線形ディエンファシス（C 区間と YM 区間で別々）→ 逆伝送ガンマ
//! 3. 制御信号の復号（3 回繰り返しの多数決）。各フィールドの制御信号は次のフィールドに適用する
//! 4. 静止部の再構成: 同じパリティの連続 2 フレームの標本を重ねて 32.4 MHz にし、24.3 MHz に変換して
//!    フィールドオフセット位相の列（48.6 MHz 格子の 1 つおき）に置き、残りを五の目補間で埋める。
//!    C は 4 フィールド分の標本を 16.2 MHz 格子に置き、残りを線形補間する。
//!
//! 補間フィルタは規格に記述がないため、`reference` 実装（[`crate::interp`]）を使う。

use crate::colorimetry::{c_inverse_transmission_gamma, gamma, inverse_matrix, ym_inverse_transmission_gamma, Ymc};
use crate::control::{self, ControlWord, SLOTS};
use crate::emphasis::{deemphasize_section, nonlinear_deemphasis_code};
use crate::encoder::{C_CODE_SCALE, C_GAIN, C_NORM};
use crate::format::{
    level, Chroma, Field, ACTIVE_LINES_PER_FIELD, CLOCKS_PER_LINE, C_SAMPLES_PER_LINE, DECODED_HEIGHT, DECODED_WIDTH,
    LINES_PER_FRAME, YM_SAMPLES_PER_LINE,
};
use crate::interp::{eval_uniform, fill_quincunx};
use crate::lattice::{self, Convention, Phases};
use crate::signal::{frame_row, MuseFrame, Picture};

const ROWS: usize = ACTIVE_LINES_PER_FIELD as usize;
/// 16.2 MHz 格子の列数（YM 1 ライン分）。
const GRID16: usize = YM_SAMPLES_PER_LINE;

/// デコーダの設定。
#[derive(Debug, Clone, Copy)]
pub struct DecoderConfig {
    /// 位相ビットと標本位置の対応の規約。
    pub convention: Convention,
    /// エンファシスを戻す。
    pub emphasis: bool,
    /// ライン 1・2・クランプラインからレベルを推定する（偽なら入力を符号値とみなす）。
    pub estimate_levels: bool,
}

impl Default for DecoderConfig {
    fn default() -> Self {
        Self { convention: Convention::default(), emphasis: true, estimate_levels: true }
    }
}

/// 1 フレーム分の復号途中の標本。
#[derive(Clone)]
struct FieldSamples {
    /// フィールド 2 つ × 516 行 × 374: 線形 YM。
    ym: Vec<f32>,
    /// フィールド 2 つ × 516 行 × 94: 色差（+3 dB を戻した線形値）。
    c: Vec<f32>,
    phases: [Phases; 2],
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
    /// 第 1 フィールドの位相を、前フレームの制御信号ではなく第 2 フィールドから推定した。
    pub first_field_phase_inferred: bool,
}

/// MUSE デコーダ。
pub struct Decoder {
    cfg: DecoderConfig,
    prev: Option<FieldSamples>,
    /// 前フレームの第 2 フィールドの制御信号（このフレームの第 1 フィールド用）。
    pending: Option<ControlWord>,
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
    let polarity = |off: usize| -> Option<bool> {
        let a = &samples[off + 2..off + 4];
        let b = &samples[off + 7..off + 9];
        let mean = |s: &[f32]| s.iter().sum::<f32>() / s.len() as f32;
        let (lo, hi) = (mean(a), mean(b));
        let step = hi - lo;
        let flat = |s: &[f32], m: f32| s.iter().all(|&v| (v - m).abs() < 0.2 * step.abs());
        let mid = samples[off + 5];
        let centered = (mid - 0.5 * (lo + hi)).abs() < 0.25 * step.abs();
        if step.abs() < 1e-6 || !flat(a, lo) || !flat(b, hi) || !centered {
            None
        } else {
            Some(step > 0.0)
        }
    };
    let lines = (samples.len() - w) / w;
    // 映像のなだらかな傾斜でも単調になるので、「隣のラインと極性が逆」の数で位置を決める
    let best_px = (0..w).max_by_key(|&px| {
        (1..lines.min(400))
            .filter(|&l| matches!((polarity((l - 1) * w + px), polarity(l * w + px)), (Some(a), Some(b)) if a != b))
            .count()
    })?;
    let n_lines = (samples.len() - best_px - 8) / w;
    let pol: Vec<Option<bool>> = (0..n_lines).map(|l| polarity(l * w + best_px)).collect();
    // 立ち下がりが 2 ライン続く所がライン 2・3
    let start = (1..n_lines.saturating_sub(1)).find(|&l| pol[l] == Some(false) && pol[l + 1] == Some(false) && pol[l - 1] == Some(true))?;
    let line1 = start - 1;
    Some(line1 * w + best_px)
}

impl Decoder {
    /// デコーダを作る。
    pub fn new(cfg: DecoderConfig) -> Self {
        Self { cfg, prev: None, pending: None, last_info: None }
    }

    /// 直前に復号したフレームの情報。
    pub fn last_info(&self) -> Option<&FrameInfo> {
        self.last_info.as_ref()
    }

    /// 1 フレームを入力する。静止部の再構成には 2 フレーム要るので、最初のフレームでは `None` を返す。
    pub fn decode(&mut self, input: &MuseFrame) -> Option<Picture> {
        let levels = if self.cfg.estimate_levels { estimate_levels(input) } else { (1.0, 0.0) };
        let mut frame = input.clone();
        for v in frame.data.iter_mut() {
            *v = (*v - levels.1) / levels.0;
        }

        // 制御信号（ディエンファシスの影響を受けない区間）
        let ctl = [Field::First, Field::Second].map(|f| {
            let first = *f.control_lines().start();
            let mut slots = [0u8; SLOTS];
            for (s, slot) in slots.iter_mut().enumerate() {
                let (dl, clock) = control::slot_position(s);
                let line = frame.line(first + dl);
                *slot = control::levels_to_codeword(&line[clock as usize - 1..]);
            }
            control::decode_slots(&slots)
        });
        let to_phases = |w: &ControlWord| Phases { b1: w.ym_field_phase, b9: w.ym_frame_phase, b10: w.c_frame_phase };
        let second = to_phases(&ctl[0].word);
        let (first, inferred) = match self.pending {
            Some(w) => (to_phases(&w), false),
            // 前フレームが無いときは、同じフレームの第 2 フィールドから推定する（b1・b9・b10 ともフィールドごとに反転）
            None => (Phases { b1: !second.b1, b9: !second.b9, b10: !second.b10 }, true),
        };
        self.pending = Some(ctl[1].word);
        let phases = [first, second];

        let samples = self.demodulate(&frame, phases);
        self.last_info = Some(FrameInfo { levels, control: ctl, phases, first_field_phase_inferred: inferred });
        let out = self.prev.as_ref().map(|prev| self.reconstruct_still(prev, &samples));
        self.prev = Some(samples);
        out
    }

    /// ディエンファシスと逆ガンマで、フィールドごとの標本にする。
    fn demodulate(&self, frame: &MuseFrame, phases: [Phases; 2]) -> FieldSamples {
        let mut ym = vec![0.0; 2 * ROWS * YM_SAMPLES_PER_LINE];
        let mut c = vec![0.0; 2 * ROWS * C_SAMPLES_PER_LINE];
        let mut nl = [0.0f32; CLOCKS_PER_LINE as usize];
        for (fp, field) in [Field::First, Field::Second].into_iter().enumerate() {
            for r in 0..ROWS {
                let line = field.ym_line(r as u16);
                let src = frame.line(line);
                let out = &mut ym[(fp * ROWS + r) * YM_SAMPLES_PER_LINE..][..YM_SAMPLES_PER_LINE];
                if self.cfg.emphasis {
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
                let out = &mut c[(fp * ROWS + r) * C_SAMPLES_PER_LINE..][..C_SAMPLES_PER_LINE];
                if self.cfg.emphasis {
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
            }
        }
        FieldSamples { ym, c, phases }
    }

    /// 連続 2 フレーム（`prev`, `cur`）の静止部を再構成する。
    fn reconstruct_still(&self, prev: &FieldSamples, cur: &FieldSamples) -> Picture {
        let conv = self.cfg.convention;
        let (w, h) = (DECODED_WIDTH, DECODED_HEIGHT);
        let mut ym = vec![0.0f32; w * h];
        let mut b1_of_row = [false; 2]; // [偶数行, 奇数行]
        let mut s32 = vec![0.0f32; 2 * YM_SAMPLES_PER_LINE];
        let mut filled = vec![false; 2 * YM_SAMPLES_PER_LINE];

        for (fp, field) in [Field::First, Field::Second].into_iter().enumerate() {
            let b1 = cur.phases[fp].b1;
            b1_of_row[frame_row(field, 0) % 2] = b1;
            for r in 0..ROWS {
                let line = field.ym_line(r as u16);
                filled.iter_mut().for_each(|f| *f = false);
                for fs in [prev, cur] {
                    let b9 = fs.phases[fp].b9;
                    let src = &fs.ym[(fp * ROWS + r) * YM_SAMPLES_PER_LINE..][..YM_SAMPLES_PER_LINE];
                    for (i, &v) in src.iter().enumerate() {
                        let k = ((lattice::ym_position(line, i, b9, conv) - lattice::YM_LEFT) / 3) as usize;
                        s32[k] = v;
                        filled[k] = true;
                    }
                }
                // 位相が揃っていない（同じ位相が 2 回来た）ときは隣の平均で埋める
                for k in 0..s32.len() {
                    if !filled[k] {
                        let a = if k > 0 { s32[k - 1] } else { s32[k + 1] };
                        let b = if k + 1 < s32.len() { s32[k + 1] } else { s32[k - 1] };
                        s32[k] = 0.5 * (a + b);
                    }
                }
                let fr = frame_row(field, r);
                for j in 0..w / 2 {
                    let col = 2 * j + b1 as usize;
                    let pos = lattice::YM_LEFT as f64 + 2.0 * col as f64;
                    ym[fr * w + col] = eval_uniform(&s32, lattice::YM_LEFT as f64, 3.0, pos);
                }
            }
        }
        fill_quincunx(&mut ym, w, h, |y, x| (x % 2 == 1) == b1_of_row[y % 2]);

        // 色差: 16.2 MHz 格子（位置 6n）に 4 フィールド分を置く
        let mut planes = [vec![0.0f32; GRID16 * h], vec![0.0f32; GRID16 * h]];
        let mut known = [vec![false; GRID16 * h], vec![false; GRID16 * h]];
        for (fp, field) in [Field::First, Field::Second].into_iter().enumerate() {
            for fs in [prev, cur] {
                let b10 = fs.phases[fp].b10;
                for r in 0..ROWS {
                    let cline = field.c_line(r as u16);
                    let ci = match Chroma::of_line(cline) {
                        Chroma::RMinusY => 0,
                        Chroma::BMinusY => 1,
                    };
                    let fr = frame_row(field, r);
                    let src = &fs.c[(fp * ROWS + r) * C_SAMPLES_PER_LINE..][..C_SAMPLES_PER_LINE];
                    for (i, &v) in src.iter().enumerate() {
                        let n = (lattice::c_position(cline, i, b10, conv) / 6) as usize;
                        if n < GRID16 {
                            planes[ci][fr * GRID16 + n] = v;
                            known[ci][fr * GRID16 + n] = true;
                        }
                    }
                }
            }
        }
        for ci in 0..2 {
            fill_sparse_rows(&mut planes[ci], &known[ci], GRID16, h);
        }

        let mut data = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                // 48.6 MHz の列 x は位置 2 + 2x、16.2 MHz の列 n は位置 6n
                let fx = ((2.0 + 2.0 * x as f32) / 6.0).min((GRID16 - 1) as f32);
                let n0 = fx.floor() as usize;
                let n1 = (n0 + 1).min(GRID16 - 1);
                let t = fx - n0 as f32;
                let lerp = |p: &[f32]| p[y * GRID16 + n0] * (1.0 - t) + p[y * GRID16 + n1] * t;
                let rgb = inverse_matrix(Ymc { ym: ym[y * w + x], r_ym: lerp(&planes[0]), b_ym: lerp(&planes[1]) });
                data.push(rgb.map(|v| gamma(v.clamp(0.0, 1.0))));
            }
        }
        Picture { width: w, height: h, data }
    }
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
