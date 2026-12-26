//! ディスク面: うねり、ゴミ、傷。位置はディスクの座標 (溝の番号 + 角度) に固定する。
//!
//! 溝は 1 回転で 1 ピッチ進む渦巻きなので、番組の先頭からの回転数 `rev` がそのまま座標になる
//! (整数部が溝の番号、小数部が角度)。1 つのゴミは隣り合う数本の溝にかかり、4 フレームごとに
//! 画面の同じところへ出る。レコードのシミュレーターの「ディスクに固定した雑音」と同じ考え方。

use crate::format::{GROOVE_PITCH_M, START_RADIUS_M, field_at_minutes};
use crate::params::{CedDefectParams, CedParams};
use rarvs_core::rng::Rng;
use rarvs_core::timing::Standard;
use std::f64::consts::TAU;

const STREAM_DUST: u64 = 0x4345_4401;
const STREAM_SCRATCH: u64 = 0x4345_4402;
const STREAM_SURFACE: u64 = 0x4345_4403;

/// うねりを作る正弦波の数。
pub const WAVES: usize = 24;

/// 針が通るところにあるゴミ・傷。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// 番組の先頭からの回転数
    pub rev: f64,
    /// 高さ・幅の目安 [µm]
    pub size_um: f32,
    /// 押しつぶされて針の下に挟まり得る
    pub loose: bool,
    pub id: u64,
}

struct Scratch {
    /// 始点と終点の (溝, 角度)
    from: (f64, f64),
    delta: (f64, f64),
    width_um: f32,
    id: u64,
}

pub struct Disc {
    dust: Vec<Hit>,
    scratches: Vec<Scratch>,
    /// (1 回転あたりの波の数, 振幅 [rms = 1], 位相 [周], 溝ごとの位相の進み [周])
    pub waves: [(f64, f64, f64, f64); WAVES],
    /// 芯ずれと反りの位相 [周]
    pub eccentric_phase: f64,
    pub warp_phase: f64,
}

/// 番組 1 面ぶんの回転数 (60 分)。
fn side_revs(s: &Standard) -> f64 {
    field_at_minutes(s, 60.0) as f64 / 8.0
}

impl Disc {
    pub fn new(s: &Standard, p: &CedParams, seed: u64) -> Self {
        let mut rng = Rng::derive(seed, 0, 0, STREAM_SURFACE);
        let mut waves = [(0.0, 0.0, 0.0, 0.0); WAVES];
        for (i, w) in waves.iter_mut().enumerate() {
            // 1 回転 20〜600 周期 (150 Hz〜4.5 kHz)。振幅は波長に比例
            let n = (20.0 * 30f64.powf((i as f64 + rng.uniform() as f64) / WAVES as f64)).round();
            *w = (n, 1.0 / n, rng.uniform() as f64, (rng.uniform() as f64 - 0.5) * 0.02);
        }
        let rms = (waves.iter().map(|w| w.1 * w.1 * 0.5).sum::<f64>()).sqrt();
        waves.iter_mut().for_each(|w| w.1 /= rms);
        Self {
            dust: dust(s, &p.defects, seed),
            scratches: scratches(s, &p.defects, seed),
            waves,
            eccentric_phase: rng.uniform() as f64,
            warp_phase: rng.uniform() as f64,
        }
    }

    #[cfg(test)]
    pub fn with_dust(mut self, dust: Vec<Hit>) -> Self {
        self.dust = dust;
        self
    }

    /// `[from, to)` の回転に針が踏むもの。順に並ぶ。
    pub fn hits(&self, from: f64, to: f64, out: &mut Vec<Hit>) {
        out.clear();
        let a = self.dust.partition_point(|h| h.rev < from);
        let b = self.dust.partition_point(|h| h.rev < to);
        out.extend_from_slice(&self.dust[a..b]);
        for s in &self.scratches {
            // 針の通る点 rev = k + 角度 と、傷の上の点 (溝, 角度) が一致するところ
            for k in from.floor() as i64 - 1..=to.floor() as i64 + 1 {
                let t = (k as f64 + s.from.1 - s.from.0) / (s.delta.0 - s.delta.1);
                let rev = k as f64 + s.from.1 + t * s.delta.1;
                if (0.0..=1.0).contains(&t) && (from..to).contains(&rev) {
                    out.push(Hit { rev, size_um: s.width_um, loose: false, id: s.id });
                }
            }
        }
        out.sort_by(|a, b| a.rev.total_cmp(&b.rev));
    }
}

fn dust(s: &Standard, p: &CedDefectParams, seed: u64) -> Vec<Hit> {
    let mut rng = Rng::derive(seed, 0, 0, STREAM_DUST);
    let revs = side_revs(s);
    let mut out = Vec::new();
    for id in 0..p.dust as u64 {
        // 面積あたり一様 = 半径に比例した密度
        let r_end = START_RADIUS_M - revs * GROOVE_PITCH_M;
        let u = rng.uniform() as f64;
        let r = (r_end * r_end + u * (START_RADIUS_M * START_RADIUS_M - r_end * r_end)).sqrt();
        let groove = ((START_RADIUS_M - r) / GROOVE_PITCH_M).floor();
        let angle = rng.uniform() as f64;
        let size_um = 1.0 + rng.exponential((p.dust_size_um - 1.0).max(0.1)).min(60.0);
        let span = (size_um as f64 * 1e-6 / GROOVE_PITCH_M).ceil() as u32;
        for k in 0..span {
            // 円い粒なので端の溝ほど低い
            let x = if span > 1 { 2.0 * k as f32 / (span - 1) as f32 - 1.0 } else { 0.0 };
            let size_um = size_um * (1.0 - 0.75 * x * x).sqrt();
            out.push(Hit { rev: groove + k as f64 + angle, size_um, loose: true, id });
        }
    }
    out.sort_by(|a, b| a.rev.total_cmp(&b.rev));
    out
}

fn scratches(s: &Standard, p: &CedDefectParams, seed: u64) -> Vec<Scratch> {
    let mut rng = Rng::derive(seed, 0, 0, STREAM_SCRATCH);
    let revs = side_revs(s);
    (0..p.scratches as u64)
        .map(|id| {
            let groove = rng.uniform() as f64 * revs;
            let r = START_RADIUS_M - groove * GROOVE_PITCH_M;
            let dir = rng.uniform() as f64 * TAU;
            let len = p.scratch_length_mm.max(0.01) as f64 * 1e-3 * (0.3 + 1.4 * rng.uniform() as f64);
            let mut across = len * dir.cos() / GROOVE_PITCH_M;
            if across.abs() < 2.0 {
                across = 2.0;
            }
            Scratch {
                from: (groove, rng.uniform() as f64),
                delta: (across, len * dir.sin() / (TAU * r)),
                width_um: p.scratch_width_um.max(0.1) * (0.5 + rng.uniform()),
                id: 1 << 32 | id,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rarvs_core::timing::NTSC;

    #[test]
    fn a_large_particle_returns_every_revolution() {
        let p = CedParams {
            defects: CedDefectParams { dust: 1, dust_size_um: 20.0, ..Default::default() },
            ..Default::default()
        };
        let d = (0..50).map(|seed| Disc::new(&NTSC, &p, seed)).find(|d| d.dust.len() > 3).unwrap();
        for w in d.dust.windows(2) {
            assert!((w[1].rev - w[0].rev - 1.0).abs() < 1e-9);
        }
    }

    #[test]
    fn a_radial_scratch_crosses_each_groove_once() {
        let mut d = Disc::new(&NTSC, &CedParams::default(), 1);
        d.dust.clear();
        d.scratches = vec![Scratch { from: (1000.3, 0.25), delta: (100.0, 0.01), width_um: 5.0, id: 0 }];
        let mut out = Vec::new();
        d.hits(900.0, 1300.0, &mut out);
        assert!((99..=101).contains(&out.len()), "{}", out.len());
        // 1/8 回転ずつに分けても同じ
        let mut n = 0;
        for k in 0..3200 {
            d.hits(900.0 + k as f64 / 8.0, 900.0 + (k + 1) as f64 / 8.0, &mut out);
            n += out.len();
        }
        assert!((99..=101).contains(&n));
    }
}
