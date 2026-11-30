//! MUSE エンコーダ（Phase 1: 静止画、動き補償なし）。
//!
//! 入力は MUSE 処理格子（48.6 MHz 相当 1122 × 1032、[`frame_row`] の行配置）のガンマ補正済み R'G'B'。
//! スタジオ解像度（1920 × 1035）からの変換は前段（[`Picture::resize`] など）で行う。
//!
//! YM: 逆ガンマ → マトリクス → 48.6 MHz 格子からフィールドオフセット位相の列を取り（24.3 MHz）→
//! 32.4 MHz に周波数変換 → フレームオフセット位相で 16.2 MHz に間引き → YM 伝送ガンマ。
//! 32.4 MHz の標本は直接、伝送標本位置（[`lattice::ym_position`]）で評価する。
//!
//! C: 線形の R−YM, (B−YM)×4/5 を YM と同じ符号値の尺度で +3 dB → 帯域制限 → 伝送標本位置で評価 → C 伝送ガンマ → 16/239 クリップ。
//!
//! 規格に記述がないプリフィルタは最小限にしている（YM は無し、C は水平 8.1 MHz・垂直 1/4 の低域）。

use crate::colorimetry::{c_transmission_gamma, inverse_gamma, matrix, ym_transmission_gamma};
use crate::control::{self, ControlWord};
use crate::emphasis::{emphasize_section, nonlinear_emphasis_code};
use crate::format::{
    level, Chroma, Field, ACTIVE_LINES_PER_FIELD, CLOCKS_PER_LINE, C_SAMPLES_PER_LINE, DECODED_HEIGHT, DECODED_WIDTH,
    FRAME_PULSE_START_CLOCK, LINES_PER_FRAME, VITS_CLOCKS, VITS_IMPULSE_CLOCK, YM_SAMPLES_PER_LINE,
};
use crate::interp::{filter_1d, lowpass_taps, UniformResampler};
use crate::lattice::{self, Convention, PhaseSequence, Phases};
use crate::motion::{self, classify_motion, estimate_global_vector, Vector};
use crate::signal::{frame_row, MuseFrame, Picture};
use rayon::prelude::*;

/// 色差信号に加える利得（+3 dB）。
pub const C_GAIN: f32 = std::f32::consts::SQRT_2;
/// C 伝送ガンマの入出力 ±1 に当たる符号値の振れ幅（128 ± 112、フルスケールの半分）。
pub const C_CODE_SCALE: f32 = 112.0;
/// 線形の色差（YM の黒 0・白 1 と同じ尺度）を、C 伝送ガンマの入力（±1 = ±112 符号値）に直す係数。
///
/// 色差は YM と同じ符号値の尺度（白 − 黒 = 223）で測り、+3 dB してから ±112 で正規化する。
/// 原色に近い高彩度の色（|R−YM| > 0.36 程度）は ±1 を超えてクリップする。実信号を復号できている
/// museld の色差の扱い（逆 C ガンマ後の符号値差 × 0.707 を YM の符号値に足す）と一致する読み方。
pub const C_NORM: f32 = (level::YM_WHITE - level::YM_BLACK) / C_CODE_SCALE;

/// エンコーダの設定。
#[derive(Debug, Clone, Copy)]
pub struct EncoderConfig {
    /// 位相ビットの初期値。
    pub phases: PhaseSequence,
    /// 位相ビットと標本位置の対応の規約。
    pub convention: Convention,
    /// 線形・非線形エンファシスをかける。
    pub emphasis: bool,
    /// 位相ビット・動きベクトル・動き情報以外の制御ビット（感度など）。`auto_motion_info` が偽なら動き情報もここから取る。
    pub control: ControlWord,
    /// 全体動きベクトルの決め方。
    pub vectors: VectorMode,
    /// 動き情報（b16–b18）を前フレームとの差から自動で決める。
    pub auto_motion_info: bool,
}

/// 全体動きベクトルの決め方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VectorMode {
    /// 常にゼロ（ハイビジョン LD の実信号はこれだった）。
    Off,
    /// 前フレームとの全探索で推定する。
    Estimate,
    /// 固定値を送る（誤ったベクトルの影響を見るため）。
    Fixed(Vector),
}

impl Default for EncoderConfig {
    fn default() -> Self {
        Self {
            phases: PhaseSequence::default(),
            convention: Convention::default(),
            emphasis: true,
            control: ControlWord::default(),
            vectors: VectorMode::Estimate,
            auto_motion_info: true,
        }
    }
}

/// MUSE エンコーダ。1 回の [`Encoder::encode`] で 1 フレームを出す。
pub struct Encoder {
    cfg: EncoderConfig,
    frame_index: u64,
    prev_last_sample: f32,
    /// 前フレームの線形 YM 平面（動き推定用）。
    prev_ym: Option<Vec<f32>>,
    /// 現フレームの (動きベクトル, 動き情報)。
    motion: (Vector, u8),
    /// [`Encoder::push`] で受け取り、次の画像を待っているフレーム。
    pending: Option<Planes>,
    /// 先読みで求めた「このフレーム → 次のフレーム」の (動きベクトル, 動き情報)。次の
    /// [`Encoder::encode_planes`] で `prev_ym` と現フレームの間の値としてそのまま使う（同じ計算を 2 回しない）。
    lookahead_motion: Option<(Vector, u8)>,
}

/// 線形光の YM と、+3 dB 済みで帯域制限した色差の平面（処理格子上）。
struct Planes {
    ym: Vec<f32>,
    cr: Vec<f32>,
    cb: Vec<f32>,
}

fn planes(pic: &Picture) -> Planes {
    assert_eq!((pic.width, pic.height), (DECODED_WIDTH, DECODED_HEIGHT), "picture must be on the MUSE grid");
    let (w, h) = (pic.width, pic.height);
    let n = w * h;
    let (mut ym, mut cr, mut cb) = (vec![0.0; n], vec![0.0; n], vec![0.0; n]);
    ym.par_iter_mut().zip(cr.par_iter_mut()).zip(cb.par_iter_mut()).zip(pic.data.par_iter()).for_each(
        |(((ym, cr), cb), p)| {
            let c = matrix(inverse_gamma(p[0]), inverse_gamma(p[1]), inverse_gamma(p[2]));
            *ym = c.ym;
            *cr = C_GAIN * C_NORM * c.r_ym;
            *cb = C_GAIN * C_NORM * c.b_ym;
        },
    );
    // 色差の帯域制限: 水平は 16.2 MHz 格子のナイキスト（8.1 MHz = 48.6 MHz の 1/6）、垂直は同色ラインの間隔に合わせて 1/4
    let htaps = lowpass_taps(1.0 / 6.0, 12);
    let vtaps = lowpass_taps(0.25, 6);
    let vhalf = (vtaps.len() / 2) as isize;
    for plane in [&mut cr, &mut cb] {
        plane.par_chunks_mut(w).for_each(|row| {
            let mut row_out = vec![0.0; w];
            filter_1d(row, &htaps, &mut row_out);
            row.copy_from_slice(&row_out);
        });
        // 垂直: filter_1d と同じ順に足す（列を取り出さず行単位で処理する）
        let src = plane.clone();
        plane.par_chunks_mut(w).enumerate().for_each(|(y, out)| {
            out.fill(0.0);
            for (k, &t) in vtaps.iter().enumerate() {
                let j = (y as isize + k as isize - vhalf).clamp(0, h as isize - 1) as usize;
                for (o, &v) in out.iter_mut().zip(&src[j * w..(j + 1) * w]) {
                    *o += t * v;
                }
            }
        });
    }
    Planes { ym, cr, cb }
}

/// ヘッダ（HD）の極性。ライン 1 は立ち上がり、ライン 2・3 は立ち下がり、以後は交互（偶数ラインが立ち上がり）。
pub fn hd_rising(line: u16) -> bool {
    match line {
        1 => true,
        2 => false,
        l => l % 2 == 0,
    }
}

/// ヘッダのクロック 2〜10 の値（Fig.10）。クロック 1・11 は前後の平均なので含めない。
pub fn hd_value(line: u16, clock: u16) -> f32 {
    let (lo, hi) = if hd_rising(line) { (level::HD_LOW, level::HD_HIGH) } else { (level::HD_HIGH, level::HD_LOW) };
    match clock {
        2..=5 => lo,
        6 => level::GRAY,
        7..=10 => hi,
        _ => unreachable!("HD clock {clock}"),
    }
}

impl Encoder {
    /// エンコーダを作る。
    pub fn new(cfg: EncoderConfig) -> Self {
        Self { cfg, frame_index: 0, prev_last_sample: level::GRAY, prev_ym: None, motion: (Vector::default(), 0), pending: None, lookahead_motion: None }
    }

    /// 次に出すフレームの通し番号。
    pub fn frame_index(&self) -> u64 {
        self.frame_index
    }

    /// フィールド通し番号の位相ビット。
    pub fn phases(&self, field_index: u64) -> Phases {
        self.cfg.phases.phases(field_index)
    }

    /// 直前にエンコードしたフレームの (動きベクトル, 動き情報)。
    pub fn last_motion(&self) -> (Vector, u8) {
        self.motion
    }

    /// フィールド `field_index` に対する制御語（動きベクトルと動き情報は `motion`）。
    pub fn control_word(&self, field_index: u64, motion: (Vector, u8)) -> ControlWord {
        let p = self.phases(field_index);
        let (vec, info) = motion;
        let motion_info = if self.cfg.auto_motion_info { info } else { self.cfg.control.motion_info };
        ControlWord {
            ym_field_phase: p.b1,
            ym_frame_phase: p.b9,
            c_frame_phase: p.b10,
            motion_h: vec.h,
            motion_v: vec.v,
            motion_info,
            ..self.cfg.control
        }
    }

    /// 前後 2 フレームの YM から (動きベクトル, 動き情報) を決める。
    fn motion_between(&self, prev: Option<&[f32]>, cur: &[f32]) -> (Vector, u8) {
        let vector = match (self.cfg.vectors, prev) {
            (VectorMode::Off, _) | (VectorMode::Estimate, None) => Vector::default(),
            (VectorMode::Estimate, Some(prev)) => estimate_global_vector(prev, cur, DECODED_WIDTH, DECODED_HEIGHT),
            (VectorMode::Fixed(v), _) => v,
        };
        let info = prev.map_or(motion::info::NORMAL, |prev| classify_motion(prev, cur));
        (vector, info)
    }

    /// 1 フレームをエンコードする（先読みなし）。
    ///
    /// 制御信号は 1 フィールド前に送るので、次のフレームの第 1 フィールド用の動きベクトル・動き情報は、
    /// このフレームの値で代用する（一定速度のパンでは同じ値だが、シーンチェンジ直後の第 1 フィールドは
    /// 「静止」のまま送られる）。正確に送るには [`Encoder::push`] を使う。
    pub fn encode(&mut self, pic: &Picture) -> MuseFrame {
        // 先読みの結果は push で次に渡す画像に対するものなので使わない
        self.lookahead_motion = None;
        self.encode_planes(planes(pic), None)
    }

    /// 1 フレーム先読みしてエンコードする。前に渡した画像のフレームを返す（最初の呼び出しでは `None`）。
    /// 最後に [`Encoder::finish`] で残りの 1 フレームを取り出す。
    pub fn push(&mut self, pic: &Picture) -> Option<MuseFrame> {
        let pl = planes(pic);
        let out = self.pending.take().map(|prev| self.encode_planes(prev, Some(&pl.ym)));
        self.pending = Some(pl);
        out
    }

    /// [`Encoder::push`] で待っている最後のフレームを出す。
    pub fn finish(&mut self) -> Option<MuseFrame> {
        self.pending.take().map(|p| self.encode_planes(p, None))
    }

    fn encode_planes(&mut self, pl: Planes, next_ym: Option<&[f32]>) -> MuseFrame {
        let conv = self.cfg.convention;
        self.motion = match self.lookahead_motion.take() {
            Some(m) => m,
            None => self.motion_between(self.prev_ym.as_deref(), &pl.ym),
        };
        // 次のフレームの第 1 フィールド用（このフレームの第 2 フィールドで送る）
        let next_motion = match next_ym {
            Some(n) => {
                let m = self.motion_between(Some(&pl.ym), n);
                self.lookahead_motion = Some(m);
                m
            }
            None => self.motion,
        };
        let w = DECODED_WIDTH;
        let mut frame = MuseFrame::default();
        // 映像区間の目標値（エンファシス前の符号値）
        let rows = ACTIVE_LINES_PER_FIELD as usize;
        let mut ym_target = vec![[0.0f32; YM_SAMPLES_PER_LINE]; 2 * rows];
        let mut c_target = vec![[0.0f32; C_SAMPLES_PER_LINE]; 2 * rows];
        // 24.3 MHz 標本（位置 first + 4j、first = 2 + 2·b1）から伝送標本位置（先頭 k0 + 6i）へ。[b1][先頭が右か]
        let ym_rs = [false, true].map(|b1| {
            [lattice::YM_LEFT, lattice::YM_RIGHT].map(|k0| {
                let first = 2.0 + 2.0 * b1 as u8 as f64;
                let pos = (0..YM_SAMPLES_PER_LINE).map(move |i| (k0 + lattice::YM_PERIOD * i as u32) as f64);
                UniformResampler::new(w / 2, first, 4.0, pos)
            })
        });
        let phases = [0, 1].map(|fp| self.phases(2 * self.frame_index + fp as u64));

        ym_target.par_iter_mut().zip(c_target.par_iter_mut()).enumerate().for_each(|(idx, (ym_tgt, c_tgt))| {
            let (fp, r) = (idx / rows, (idx % rows) as u16);
            let field = [Field::First, Field::Second][fp];
            let ph = phases[fp];
            {
                let fr = frame_row(field, r as usize);
                let row = &pl.ym[fr * w..(fr + 1) * w];
                // 48.6 MHz 格子の列 c は位置 2 + 2c。フィールドオフセット位相の列が 24.3 MHz 標本になる
                let mut s24 = [0.0f32; DECODED_WIDTH / 2];
                for (j, s) in s24.iter_mut().enumerate() {
                    *s = row[2 * j + ph.b1 as usize];
                }
                let line = field.ym_line(r);
                let right = lattice::ym_first_position(line, ph.b9, conv) == lattice::YM_RIGHT;
                let rs = &ym_rs[ph.b1 as usize][right as usize];
                for (i, t) in ym_tgt.iter_mut().enumerate() {
                    let v = rs.eval(&s24, i).clamp(0.0, 1.0);
                    *t = level::ym_to_code(ym_transmission_gamma(v));
                }

                let cline = field.c_line(r);
                let plane = match Chroma::of_line(cline) {
                    Chroma::RMinusY => &pl.cr,
                    Chroma::BMinusY => &pl.cb,
                };
                let crow = &plane[fr * w..(fr + 1) * w];
                for (i, t) in c_tgt.iter_mut().enumerate() {
                    let pos = lattice::c_position(cline, i, ph.b10, conv) as f32;
                    // 48.6 MHz 格子（位置 2 + 2c）上で線形補間（帯域制限済み）
                    let fc = ((pos - 2.0) / 2.0).clamp(0.0, (w - 1) as f32);
                    let c0 = fc.floor() as usize;
                    let c1 = (c0 + 1).min(w - 1);
                    let v = crow[c0] + (crow[c1] - crow[c0]) * (fc - c0 as f32);
                    *t = (level::GRAY + C_CODE_SCALE * c_transmission_gamma(v.clamp(-1.0, 1.0))).clamp(level::LOW, level::HIGH);
                }
            }
        });

        self.write_fixed_lines(&mut frame);
        self.write_control(&mut frame, [self.motion, next_motion]);

        // 映像区間・HD をライン順に書く（クロック 1 は前ラインのクロック 480 を使うため）
        // ライン内で閉じる部分（HD のクロック 2〜10、C 区間、YM 区間）はラインごとに並列に書く
        frame.data.par_chunks_mut(CLOCKS_PER_LINE as usize).enumerate().for_each(|(idx, out)| {
            let line = idx as u16 + 1;
            for clock in 2..=10 {
                out[clock as usize - 1] = hd_value(line, clock);
            }
            let field = Field::of_line(line);
            let fp = match field {
                Field::First => 0,
                Field::Second => 1,
            };
            if field.c_lines().contains(&line) {
                let tgt = &c_target[fp * rows + (line - field.first_c_line()) as usize];
                self.write_c_section(out, line, tgt);
            }
            if field.ym_lines().contains(&line) {
                let tgt = &ym_target[fp * rows + (line - field.first_ym_line()) as usize];
                self.write_ym_section(out, tgt);
            }
        });
        let mut prev_last = self.prev_last_sample;
        for line in 1..=LINES_PER_FRAME {
            frame.set(line, 11, 0.5 * (frame.at(line, 10) + frame.at(line, 12)));
            frame.set(line, 1, 0.5 * (frame.at(line, 2) + prev_last));
            prev_last = frame.at(line, CLOCKS_PER_LINE);
        }
        self.prev_last_sample = prev_last;
        self.prev_ym = Some(pl.ym);
        self.frame_index += 1;
        frame
    }

    /// `line_data` はライン `line` の 480 標本。
    fn write_c_section(&self, line_data: &mut [f32], line: u16, target: &[f32; C_SAMPLES_PER_LINE]) {
        let out = &mut line_data[11..11 + C_SAMPLES_PER_LINE];
        if !self.cfg.emphasis {
            out.copy_from_slice(target);
            return;
        }
        // 左側はヘッダのクロック 11, 10, 9（受信側はこれを含めてディエンファシスする）。
        // クロック 11 は「クロック 10 と 12 の平均」なので、1 回解いてから決め直してもう一度解く。
        let c10 = hd_value(line, 10);
        let c9 = hd_value(line, 9);
        let mut emph = [0.0f32; C_SAMPLES_PER_LINE];
        let mut c11 = 0.5 * (c10 + target[0]);
        for _ in 0..3 {
            emphasize_section(target, [c11, c10, c9], [level::GRAY; 3], &mut emph);
            c11 = 0.5 * (c10 + nonlinear_emphasis_code(emph[0]));
        }
        for (o, &e) in out.iter_mut().zip(&emph) {
            *o = nonlinear_emphasis_code(e);
        }
    }

    /// `line_data` は 1 ラインの 480 標本。
    fn write_ym_section(&self, line_data: &mut [f32], target: &[f32; YM_SAMPLES_PER_LINE]) {
        let out = &mut line_data[106..];
        if !self.cfg.emphasis {
            out.copy_from_slice(target);
            return;
        }
        let mut emph = [0.0f32; YM_SAMPLES_PER_LINE];
        emphasize_section(target, [level::GRAY; 3], [level::GRAY; 3], &mut emph);
        for (o, &e) in out.iter_mut().zip(&emph) {
            *o = nonlinear_emphasis_code(e);
        }
    }

    /// ライン 1・2（基準レベル、VITS、フレームパルス）。
    fn write_fixed_lines(&self, frame: &mut MuseFrame) {
        for (line, base, impulse) in [(1u16, level::HIGH, level::LOW), (2, level::LOW, level::HIGH)] {
            for clock in 12..*VITS_CLOCKS.start() {
                frame.set(line, clock, base);
            }
            // TODO(spec): VITS は 32.4 MHz で 1 クロック幅のインパルス。ここでは 16.2 MHz の 1 標本で近似する
            frame.set(line, VITS_IMPULSE_CLOCK, impulse);
            // フレームパルス: 幅 4 クロックを 17.5 対（35 区間）、続けて 16 クロックと 8 クロック。
            // ライン 1 を低レベルから始め、ライン 2 はその反転とする（TODO(spec): 開始レベルは要確認）
            let (first, second) = if line == 1 { (level::LOW, level::HIGH) } else { (level::HIGH, level::LOW) };
            for k in 0..35u16 {
                let v = if k % 2 == 0 { first } else { second };
                for c in 0..4 {
                    frame.set(line, FRAME_PULSE_START_CLOCK + 4 * k + c, v);
                }
            }
            let tail = FRAME_PULSE_START_CLOCK + 140;
            for c in 0..16 {
                frame.set(line, tail + c, second);
            }
            for c in 16..24 {
                frame.set(line, tail + c, first);
            }
        }
    }

    /// 伝送制御信号。各フィールドの制御信号は **次のフィールド** に対して有効。
    /// 伝送制御信号を書く。`motion` は [第 1 フィールドで送る値（このフレームの第 2 フィールド用）,
    /// 第 2 フィールドで送る値（次のフレームの第 1 フィールド用）]。
    fn write_control(&self, frame: &mut MuseFrame, motion: [(Vector, u8); 2]) {
        for (fp, field) in [Field::First, Field::Second].into_iter().enumerate() {
            let target = 2 * self.frame_index + fp as u64 + 1;
            let slots = control::encode_slots(&self.control_word(target, motion[fp]));
            let first_line = *field.control_lines().start();
            for (s, &cw) in slots.iter().enumerate() {
                let (dl, clock) = control::slot_position(s);
                let levels = control::codeword_to_levels(cw);
                for (k, &v) in levels.iter().enumerate() {
                    frame.set(first_line + dl, clock + k as u16, v);
                }
            }
        }
    }
}
