//! カッティング用の映像信号: 輝度のくし形、埋め込み副搬送波、プリエンファシス、DAXI。
//!
//! 出典: \[P81\] D. H. Pritchard et al., RCA Review 42-3 (1981) pp. 367–393、
//! US 3,872,498 (Pritchard)。

use crate::daxi::{self, Daxi};
use crate::dsp::{convolve, design, shoulder};
use crate::format::*;
use rarvs_composite::field::Field;
use rarvs_composite::pal;
use rarvs_core::raster::{Pulse, line_info, sync_pulses};
use rarvs_core::timing::{COS4, SIN4, Standard};
use rayon::prelude::*;

/// 時間軸の揺れで前後のフィールドにはみ出すぶんの余白 [ライン]。
pub const MARGIN_LINES: usize = 2;
/// 75 % カラーバーの色の振幅 [IRE]。記録する色はここで抑える。
const CHROMA_LIMIT: f32 = 44.0;
/// 保存する値の細かさ [1/IRE]
const SCALE: f32 = 128.0;

pub fn linear_pre_gain(f: f64) -> f64 {
    10f64.powf((f * 1e-6).powi(2).min(LINEAR_PRE_MAX_DB) / 20.0)
}

pub fn half_taps(s: &Standard, us: f64) -> usize {
    (us * 1e-6 * s.fs as f64 / 2.0).ceil() as usize
}

/// RC 回路 `(1 + s·num) / (1 + s·den)` を双一次変換した 1 次 IIR。
#[derive(Clone, Copy)]
pub struct Rc {
    b0: f32,
    b1: f32,
    a1: f32,
}

impl Rc {
    pub fn new(num: f32, den: f32, fs: f32) -> Self {
        let (n, d) = (2.0 * fs * num, 2.0 * fs * den);
        Self { b0: (1.0 + n) / (1.0 + d), b1: (1.0 - n) / (1.0 + d), a1: (1.0 - d) / (1.0 + d) }
    }

    /// `src[at..]` を `out` に書く。その前の `warm` サンプルで状態を作る。
    pub fn run(self, src: &[f32], at: usize, warm: usize, out: &mut [f32]) {
        let from = at.saturating_sub(warm);
        let mut x1 = src[from];
        let mut y1 = x1;
        let mut step = |x: f32| {
            y1 = self.b0 * x + self.b1 * x1 - self.a1 * y1;
            x1 = x;
            y1
        };
        for &x in &src[from..at] {
            step(x);
        }
        for (o, &x) in out.iter_mut().zip(&src[at..]) {
            *o = step(x);
        }
    }
}

/// 1 フィールドぶんの記録信号 (プリエンファシス後、[1/128 IRE])。前後に [`MARGIN_LINES`] の余白を持つ。
#[derive(Clone, Default)]
pub struct Master {
    pub index: u64,
    pub data: Vec<i16>,
}

pub fn unpack(v: i16) -> f32 {
    v as f32 / SCALE
}

pub struct Mastering {
    s: &'static Standard,
    luma: Vec<f32>,
    luma_high: Vec<f32>,
    chroma: Vec<f32>,
    pre: Rc,
    y: Vec<f32>,
    c: Vec<f32>,
    luma_out: Vec<f32>,
    uv: Vec<[f32; 2]>,
}

/// 有効映像どうし・帰線区間どうしの隣のラインだけを混ぜる。
fn comb_pair(s: &Standard, stream: u64) -> bool {
    let (a, b) = (line_info(s, stream), line_info(s, stream + 1));
    a.has_hsync() && b.has_hsync() && a.image_row.is_some() == b.image_row.is_some()
}

impl Mastering {
    pub fn new(s: &'static Standard) -> Self {
        let fs = s.fs as f64;
        let low = |f: f64| shoulder(f, 2.8e6, 3.4e6) * linear_pre_gain(f);
        let half = half_taps(s, 4.4);
        let n = (s.raster_lines + 2 * MARGIN_LINES) * s.line_samples;
        Self {
            s,
            luma: design(half, fs, 5.0, low).0,
            luma_high: design(half, fs, 5.0, |f| low(f) * (1.0 - shoulder(f, 0.7e6, 1.2e6))).0,
            chroma: design(half, fs, 5.0, |f| shoulder(f, 0.4e6, 0.7e6)).0,
            pre: Rc::new(PRE_T1_S, PRE_T2_S, s.fs),
            y: vec![0.0; n],
            c: vec![0.0; n],
            luma_out: vec![0.0; n],
            uv: vec![[0.0; 2]; n],
        }
    }

    /// `field` は Y/C 分離の信号 (同期・バースト込み)。
    pub fn run(&mut self, field: &Field, code: Daxi, out: &mut Master) {
        let (s, ls) = (self.s, self.s.line_samples);
        let first = field.stream_line(0) as i64 - MARGIN_LINES as i64;
        let body = MARGIN_LINES * ls..(MARGIN_LINES + s.raster_lines) * ls;
        self.y[body.clone()].copy_from_slice(&field.data);
        self.c[body].copy_from_slice(&field.chroma);
        let frame_lines = s.frame_total_lines as i64;
        let stream_of = |l: usize| (first + l as i64).rem_euclid(4 * frame_lines) as u64;
        // 余白のラインは映像のない同期だけの波形
        for l in (0..MARGIN_LINES).chain(MARGIN_LINES + s.raster_lines..2 * MARGIN_LINES + s.raster_lines) {
            let info = line_info(s, stream_of(l));
            let pulses = sync_pulses(s, info.halves, s.sync_end as f32);
            let any = info.halves != [Pulse::None; 2];
            for n in 0..ls {
                let x = n as f32;
                let low = any && pulses.iter().any(|&(a, b, _)| x >= a && x < b);
                self.y[l * ls + n] = if low { s.ire.sync } else { 0.0 };
                self.c[l * ls + n] = 0.0;
            }
        }

        let (y, c) = (&self.y, &self.c);
        self.luma_out.par_chunks_mut(ls).enumerate().for_each(|(l, out)| {
            convolve(y, l * ls, &self.luma, out);
            if l + 1 < s.raster_lines + 2 * MARGIN_LINES && comb_pair(s, stream_of(l)) {
                let mut here = [0f32; rarvs_core::timing::MAX_LINE_SAMPLES];
                let mut next = here;
                convolve(y, l * ls, &self.luma_high, &mut here[..ls]);
                convolve(y, (l + 1) * ls, &self.luma_high, &mut next[..ls]);
                for n in 0..ls {
                    out[n] += 0.5 * (next[n] - here[n]);
                }
            }
        });
        // 色を副搬送波から色差へ。625/50 は V の反転もここで戻す
        self.uv.par_chunks_mut(ls).enumerate().for_each(|(l, out)| {
            let stream = stream_of(l);
            let base = s.line_phase_base_at(stream);
            let sv = if s.is_pal() { pal::switch(stream) } else { 1.0 };
            let line = &c[l * ls..(l + 1) * ls];
            for (n, (o, &v)) in out.iter_mut().zip(line).enumerate() {
                let k = (n + base) & 3;
                *o = [2.0 * v * SIN4[k], 2.0 * v * COS4[k] * sv];
            }
        });

        let (luma, uv) = (&self.luma_out, &self.uv);
        let cycles = buried_cycles_per_line(s);
        out.index = field.index;
        out.data.resize(y.len(), 0);
        out.data.par_chunks_mut(ls).enumerate().for_each(|(l, out)| {
            let mut buf = [0f32; rarvs_core::timing::MAX_LINE_SAMPLES];
            self.pre.run(luma, l * ls, 64, &mut buf[..ls]);
            let stream = stream_of(l);
            let comb = l + 1 < s.raster_lines + 2 * MARGIN_LINES && comb_pair(s, stream);
            let mut parts = [[0f32; rarvs_core::timing::MAX_LINE_SAMPLES]; 2];
            for (axis, part) in parts.iter_mut().enumerate() {
                let mut line = [0f32; rarvs_core::timing::MAX_LINE_SAMPLES];
                for n in 0..ls {
                    let here = uv[l * ls + n][axis];
                    line[n] = if comb { 0.5 * (here + uv[(l + 1) * ls + n][axis]) } else { here };
                }
                convolve(&line[..ls], 0, &self.chroma, &mut part[..ls]);
            }
            let start = cycles * stream as f64;
            for n in 0..ls {
                let (u, v) = (parts[0][n], parts[1][n]);
                let mag = (u * u + v * v).sqrt();
                let gain = CHROMA_BOOST * if mag > CHROMA_LIMIT { CHROMA_LIMIT / mag } else { 1.0 };
                let th = ((start + cycles * n as f64 / ls as f64).fract() * std::f64::consts::TAU) as f32;
                let (sin, cos) = th.sin_cos();
                let x = buf[n].clamp(LUMA_CLIP.0, LUMA_CLIP.1) + gain * (u * sin + v * cos);
                buf[n] = x.clamp(TOTAL_CLIP.0, TOTAL_CLIP.1);
            }
            if l == MARGIN_LINES + daxi::raster_line(s, field.parity) {
                daxi::write_line(s, code, &mut buf[..ls]);
            }
            for (o, v) in out.iter_mut().zip(&buf) {
                *o = (v * SCALE).round() as i16;
            }
        });
    }
}
