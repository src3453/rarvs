//! プレイヤーの映像回路: 欠陥の置換、くし形、ディエンファシス、色を 3.58/4.43 MHz へ戻す変換。
//!
//! 出典: \[P81\]、R. N. Rhodes "The VideoDisc Player" (RCA Review 39-1 (1978) pp. 198–221)、
//! RCA Engineer 26-9 (1981) のプレイヤー回路の記事、US 3,872,497 (色の変換)、US 4,001,496 (欠陥の置換)。

use crate::daxi::{self, Daxi};
use crate::dsp::{convolve, design, shoulder};
use crate::format::*;
use crate::mastering::{Rc, half_taps, linear_pre_gain};
use crate::params::CedPlayerParams;
use crate::pickup::Demodulated;
use rarvs_composite::field::Field;
use rarvs_composite::pal;
use rarvs_core::filter::fractional_shift;
use rarvs_core::raster::line_info;
use rarvs_core::timing::{COS4, MAX_LINE_SAMPLES, SIN4, Standard};
use rayon::prelude::*;
use std::f32::consts::TAU;

/// 出力を水平同期に合わせて切り出すときの、1 ラインごとの追従。
///
/// テレビは同期の絶対的な位置を知らず、ゆっくりしたずれには水平 AFC で追従する。出力のバッファは
/// ライン単位なので、ゆっくりしたずれはここで切り出す位置に移す (受像機の AFC より遅い帯域だけ)。
const SLICE_GAIN: f64 = 0.1;

/// 色の PLL の 1 ラインごとの利得 (位相, 周波数)。帯域は約 3 kHz。
const PLL_GAIN: (f32, f32) = (0.7, 0.15);

#[derive(Clone, Copy, Debug)]
struct Pll {
    phase: f32,
    step: f32,
    locked: bool,
}

pub struct Player {
    s: &'static Standard,
    de: Rc,
    low: Vec<f32>,
    chroma: (Vec<f32>, Vec<f32>),
    /// 前のフィールドの最後のライン (1H 遅延の中身)
    held: Vec<f32>,
    pll: Pll,
    /// 出力の切り出し位置 [サンプル]
    slice: Option<f64>,
    sum: Vec<f32>,
    diff: Vec<f32>,
    luma: Vec<f32>,
    /// 色差 (V - jU)
    color: Vec<[f32; 2]>,
}

/// 1 フィールドの結果。
#[derive(Clone, Copy, Debug, Default)]
pub struct Played {
    pub daxi: Option<Daxi>,
    /// 1 ライン前で置き換えた割合
    pub substituted: f32,
}

impl Player {
    pub fn new(s: &'static Standard) -> Self {
        let fs = s.fs as f64;
        let fb = buried_cycles_per_line(s) / line_time(s);
        let half = half_taps(s, 4.8);
        let n = s.raster_lines * s.line_samples;
        Self {
            s,
            de: Rc::new(PRE_T2_S, PRE_T1_S, s.fs),
            low: design(half, fs, 5.0, |f| shoulder(f, 0.4e6, 0.7e6)).0,
            chroma: design(half, fs, 5.0, |f| {
                shoulder((f - fb).abs(), 0.4e6, 0.7e6) * linear_pre_gain(f) / CHROMA_BOOST as f64
            }),
            held: vec![0.0; s.line_samples],
            pll: Pll { phase: 0.0, step: 0.0, locked: false },
            slice: None,
            sum: vec![0.0; n],
            diff: vec![0.0; n],
            luma: vec![0.0; n],
            color: vec![[0.0; 2]; n],
        }
    }

    pub fn reset(&mut self) {
        self.held.fill(0.0);
        self.pll = Pll { phase: 0.0, step: 0.0, locked: false };
        self.slice = None;
    }

    /// `delay` は各ラインの水平同期の遅れ [s]。同期分離は理想とする。
    pub fn run(&mut self, p: &CedPlayerParams, demod: &mut Demodulated, delay: &[f64], out: &mut Field) -> Played {
        let (s, ls) = (self.s, self.s.line_samples);
        let first = out.stream_line(0) % (4 * s.frame_total_lines as u64);
        let handover = s.stream_lines(out.parity);
        let mut played = Played::default();
        if p.defect_correction {
            let half_cycle = (SUBSTITUTE_DELAY_CYCLES * ls as f64 / buried_cycles_per_line(s)) as f32;
            let n = substitute(&mut demod.video, &demod.gate, &self.held, ls, half_cycle);
            played.substituted = n as f32 / demod.video.len() as f32;
        }
        let x = &demod.video;
        let k = daxi::raster_line(s, out.parity);
        played.daxi = daxi::read_line(s, &x[k * ls..(k + 1) * ls], &x[(k - 1) * ls..k * ls], delay[k] * s.fs as f64);

        // 1H くし形。垂直同期のあたりは、前後のラインの形が違うので通さない
        let held = &self.held;
        self.sum.par_chunks_mut(ls).zip(self.diff.par_chunks_mut(ls)).enumerate().for_each(|(l, (sum, diff))| {
            let here = &x[l * ls..(l + 1) * ls];
            let prev = if l == 0 { &held[..] } else { &x[(l - 1) * ls..l * ls] };
            let stream = first + l as u64;
            let period = 4 * s.frame_total_lines as u64;
            if line_info(s, stream % period).has_hsync() && line_info(s, (stream + period - 1) % period).has_hsync() {
                for n in 0..ls {
                    sum[n] = 0.5 * (here[n] + prev[n]);
                    diff[n] = 0.5 * (here[n] - prev[n]);
                }
            } else {
                sum.copy_from_slice(here);
                diff.fill(0.0);
            }
        });
        // 垂直の細部 (差の 0.5 MHz 以下) を輝度へ戻す
        let (sum, diff) = (&self.sum, &self.diff);
        self.luma.par_chunks_mut(ls).enumerate().for_each(|(l, out)| {
            convolve(diff, l * ls, &self.low, out);
            for (o, v) in out.iter_mut().zip(&sum[l * ls..]) {
                *o += v;
            }
        });

        let cycles = buried_cycles_per_line(s);
        self.color.par_chunks_mut(ls).enumerate().for_each(|(l, out)| {
            let (mut re, mut im) = ([0f32; MAX_LINE_SAMPLES], [0f32; MAX_LINE_SAMPLES]);
            convolve(diff, l * ls, &self.chroma.0, &mut re[..ls]);
            convolve(diff, l * ls, &self.chroma.1, &mut im[..ls]);
            let start = (cycles * (first + l as u64) as f64).fract();
            // e^{-jθ} を回転子で進める
            let (sin, cos) = (start as f32 * TAU).sin_cos();
            let (ds, dc) = ((cycles / ls as f64) as f32 * TAU).sin_cos();
            let (mut c, mut z) = (cos, sin);
            for n in 0..ls {
                out[n] = [re[n] * c + im[n] * z, im[n] * c - re[n] * z];
                (c, z) = (c * dc - z * ds, z * dc + c * ds);
            }
        });
        let phases = self.track_burst(p, first, delay, handover);

        let luma = &self.luma;
        self.sum.par_chunks_mut(ls).enumerate().for_each(|(l, y)| {
            self.de.run(luma, l * ls, 160, y);
            if p.coring_ire > 0.0 {
                let mut low = [0f32; MAX_LINE_SAMPLES];
                convolve(y, 0, &self.low, &mut low[..ls]);
                // 端はローパスが欠けるので、そのまま通す
                let edge = self.low.len() / 2;
                for n in edge..ls - edge {
                    y[n] -= (y[n] - low[n]).clamp(-p.coring_ire, p.coring_ire);
                }
            }
        });
        self.color.par_chunks_mut(ls).zip(&phases).for_each(|(line, &(phase, step))| {
            // (V - jU) e^{-jφ}
            let (mut z, mut c) = phase.sin_cos();
            let (ds, dc) = (step / ls as f32).sin_cos();
            for px in line {
                let [a, b] = *px;
                *px = [a * c + b * z, b * c - a * z];
                (c, z) = (c * dc - z * ds, z * dc + c * ds);
            }
        });

        let mut slice = self.slice.unwrap_or(delay[0] * s.fs as f64);
        let slices: Vec<f64> = (0..s.raster_lines)
            .map(|l| {
                slice += SLICE_GAIN * (delay[l] * s.fs as f64 - slice);
                // 次のフィールドの直前のライン (バッファの最後のことも、その 1 つ前のこともある)
                if l + 1 == handover {
                    self.slice = Some(slice);
                }
                slice
            })
            .collect();
        let (y, color) = (&self.sum, &self.color);
        out.set_separate(false);
        out.data.par_chunks_mut(ls).enumerate().for_each(|(l, out)| {
            // 前後 8 サンプルの余裕を付けて読み、小数の位置へずらす
            const PAD: usize = 8;
            let at = slices[l].floor();
            let frac = (slices[l] - at) as f32;
            let from = (l * ls) as isize + at as isize - PAD as isize;
            let index = |i: usize| (from + i as isize).clamp(0, y.len() as isize - 1) as usize;
            let mut raw = [0f32; MAX_LINE_SAMPLES + 2 * PAD];
            for (i, v) in raw[..ls + 2 * PAD].iter_mut().enumerate() {
                *v = y[index(i)];
            }
            let mut shifted = [0f32; MAX_LINE_SAMPLES + 2 * PAD];
            fractional_shift(&raw[..ls + 2 * PAD], &mut shifted[..ls + 2 * PAD], -frac, 0.0);
            let stream = first + l as u64;
            let base = s.line_phase_base_at(stream);
            let sv = if s.is_pal() { pal::switch(stream) } else { 1.0 };
            for n in 0..ls {
                let (a, b) = (color[index(n + PAD)], color[index(n + PAD + 1)]);
                let v = a[0] + frac * (b[0] - a[0]);
                let u = -(a[1] + frac * (b[1] - a[1]));
                let k = (n + base) & 3;
                out[n] = shifted[n + PAD] + u * SIN4[k] + v * sv * COS4[k];
            }
        });
        self.held.copy_from_slice(&demod.video[(handover - 1) * ls..handover * ls]);
        played
    }

    /// 各ラインの (位相, 1 ラインでの進み) [rad]。
    fn track_burst(&mut self, p: &CedPlayerParams, first: u64, delay: &[f64], handover: usize) -> Vec<(f32, f32)> {
        let (s, ls) = (self.s, self.s.line_samples);
        let half = 0.5 * s.ire.burst;
        let (reference, level) = if s.is_pal() {
            let (v, u) = pal::burst_components(half * std::f32::consts::SQRT_2, 1.0);
            ([v, -u], 2.0 * half)
        } else {
            ([0.0, 1.0], 2.0 * half)
        };
        let mut pll = self.pll;
        let mut out = Vec::with_capacity(s.raster_lines);
        for (l, late) in delay.iter().enumerate().take(s.raster_lines) {
            if !p.color_pll {
                out.push((0.0, 0.0));
                continue;
            }
            pll.phase += pll.step;
            if line_info(s, (first + l as u64) % (4 * s.frame_total_lines as u64)).burst {
                let e = (l * ls) as f64 + late * s.fs as f64;
                let at = |n: usize| (n as f64 + e).clamp(0.0, self.color.len() as f64) as usize;
                let (mut re, mut im, mut n) = (0.0, 0.0, 0);
                for &[a, b] in &self.color[at(s.burst_start + 4)..at(s.burst_end - 4)] {
                    re += a * reference[0] + b * reference[1];
                    im += b * reference[0] - a * reference[1];
                    n += 1;
                }
                let mag = re.hypot(im) / (n.max(1) as f32 * reference[0].hypot(reference[1]));
                if mag > 0.3 * level {
                    let error = pal::wrap_phase(im.atan2(re) - pll.phase);
                    if pll.locked {
                        pll.phase += PLL_GAIN.0 * error;
                        pll.step += PLL_GAIN.1 * error;
                    } else {
                        pll = Pll { phase: pll.phase + error, step: 0.0, locked: true };
                    }
                    pll.phase = pal::wrap_phase(pll.phase);
                }
            }
            out.push((pll.phase, pll.step));
            if l + 1 == handover {
                self.pll = pll;
            }
        }
        out
    }
}

/// 欠陥のサンプルを、1H 前 (置き換え済み) の信号を半周期遅らせたもので置き換える。
/// 埋め込み副搬送波は 1H で反転するので、半周期の遅れで色の位相が合う。
fn substitute(video: &mut [f32], gate: &[u8], held: &[f32], ls: usize, delay: f32) -> usize {
    let mut count = 0;
    let (whole, t) = (delay as usize, delay.fract());
    for l in 0..video.len() / ls {
        let g = &gate[l * ls..(l + 1) * ls];
        if !g.contains(&1) {
            continue;
        }
        let (before, here) = video.split_at_mut(l * ls);
        let prev = if l == 0 { held } else { &before[(l - 1) * ls..] };
        let get = |i: isize| prev[i.clamp(0, ls as isize - 1) as usize];
        for (n, v) in here[..ls].iter_mut().enumerate().filter(|(n, _)| g[*n] != 0) {
            // src(n - whole - t) の 4 点補間
            let i = n as isize - whole as isize - 1;
            let u = 1.0 - t;
            let (a, b, c, d) = (get(i - 1), get(i), get(i + 1), get(i + 2));
            *v = -u * (u - 1.0) * (u - 2.0) / 6.0 * a
                + (u + 1.0) * (u - 1.0) * (u - 2.0) / 2.0 * b
                - (u + 1.0) * u * (u - 2.0) / 2.0 * c
                + (u + 1.0) * u * (u - 1.0) / 6.0 * d;
            count += 1;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use rarvs_core::timing::NTSC;

    #[test]
    fn substitution_keeps_the_buried_subcarrier_phase() {
        let ls = NTSC.line_samples;
        let w = std::f64::consts::TAU * 97.5 / ls as f64;
        let mut v: Vec<f32> = (0..3 * ls).map(|n| (w * n as f64).sin() as f32).collect();
        let want = v.clone();
        let mut gate = vec![0; 3 * ls];
        gate[ls + 300..ls + 400].fill(1);
        gate[2 * ls + 300..2 * ls + 400].fill(1);
        v[ls + 300..ls + 400].fill(50.0);
        v[2 * ls + 300..2 * ls + 400].fill(50.0);
        let n = substitute(&mut v, &gate, &vec![0.0; ls], ls, (0.5 * ls as f64 / 97.5) as f32);
        assert_eq!(n, 200);
        for (a, b) in v.iter().zip(&want) {
            assert!((a - b).abs() < 0.05, "{a} {b}");
        }
    }
}
