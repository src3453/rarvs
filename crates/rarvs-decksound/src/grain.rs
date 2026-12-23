//! 定常音を、つなぎ目の波形を合わせた長い粒で鳴らし続ける。
//!
//! 粒をつなぐ場所の組と、波形が最もよく合うずれは読み込み時に表にする。
//! 再生中は表を引くだけで、メモリの確保もロックもしない。

use crate::SAMPLE_RATE;
use rarvs_core::rng::Rng;
use std::sync::Arc;

/// 粒の端の候補の数
const CUTS: usize = 64;
/// 1 つの終わりにつなげる候補の数
const JOINS: usize = 12;
/// 直前に使ったので避ける候補の数
const RECENT: usize = 6;
/// 相関を粗く探すときの間引き
const DECIMATE: usize = 8;
/// 粗い探索から 48 kHz で詰めるずれの数
const REFINE: usize = 3;
/// 補間が前後に読むサンプル数
const GUARD: usize = 4;
/// 候補から外す、音量の中央値からの外れ [dB]
const OUTLIER_DB: f32 = 6.0;

#[derive(Clone, Copy, Debug)]
pub struct GrainParams {
    /// 粒の長さの範囲 [秒]
    pub grain_s: (f32, f32),
    /// 重ねる長さ [秒]
    pub fade_s: f32,
    /// 波形を合わせるために動かす範囲 (ドラムの 1 回転) [秒]
    pub period_s: f32,
}

impl Default for GrainParams {
    fn default() -> Self {
        Self { grain_s: (0.4, 1.2), fade_s: 0.05, period_s: 1.0 / 29.97 }
    }
}

#[derive(Clone, Copy, Debug)]
struct Join {
    /// 次の粒の頭 [サンプル]
    start: usize,
    /// 次の粒の頭がある候補
    cut: usize,
    rho: f32,
}

/// 素材と、つなぎ方の表
#[derive(Debug)]
pub struct GrainTable {
    samples: Vec<f32>,
    /// 粒の終わり (重なりの始まり)。昇順
    cuts: Vec<usize>,
    joins: Vec<Vec<Join>>,
    fade: usize,
    grain: (usize, usize),
}

impl GrainTable {
    pub fn new(samples: Vec<f32>, p: GrainParams) -> Result<Self, String> {
        let n = |s: f32| (s * SAMPLE_RATE as f32).round() as usize;
        let (fade, half) = (n(p.fade_s).max(DECIMATE), n(p.period_s) / 2);
        let grain = (n(p.grain_s.0).max(2 * fade), n(p.grain_s.1).max(3 * fade));
        if samples.len() < 4 * fade + 2 * GUARD {
            return Err("素材が短すぎます".into());
        }
        let mut t = Self { samples, cuts: vec![], joins: vec![], fade, grain };
        if t.samples.len() < 3 * grain.1 || !t.build(half) {
            t.build_loop();
        }
        Ok(t)
    }

    /// 粒に分けられず、単純なループで代えているか
    pub fn is_simple_loop(&self) -> bool {
        self.cuts.len() == 1
    }

    /// つなぎ目の相関の平均 (素材の良し悪しの目安)
    pub fn mean_correlation(&self) -> f32 {
        let all = self.joins.iter().flatten();
        all.clone().map(|j| j.rho).sum::<f32>() / all.count().max(1) as f32
    }

    /// 素材の終わりを頭につなぐ
    fn build_loop(&mut self) {
        let end = self.samples.len() - self.fade - GUARD;
        let rho = correlation(&self.samples[end..end + self.fade], &self.samples[GUARD..GUARD + self.fade]);
        self.cuts = vec![end];
        self.joins = vec![vec![Join { start: GUARD, cut: 0, rho: rho.max(0.0) }]];
    }

    fn build(&mut self, half: usize) -> bool {
        self.cuts = quiet_cuts(&self.samples, self.fade, 2 * half, half + GUARD);
        // ずらした後でも、粒の長さの範囲に終わりの候補があるものだけを頭にする
        let heads: Vec<usize> = (0..self.cuts.len())
            .filter(|&j| {
                let (lo, hi) = (self.cuts[j] + half + self.grain.0, self.cuts[j] + self.grain.1 - half);
                self.cuts.iter().any(|c| (lo..=hi).contains(c))
            })
            .collect();
        let low = decimate(&self.samples);
        let (w, reach) = (self.fade / DECIMATE, half / DECIMATE);
        self.joins = self
            .cuts
            .iter()
            .map(|&end| {
                let tail = &low[end / DECIMATE..][..w];
                let mut found: Vec<(usize, Vec<(f32, usize)>)> = heads
                    .iter()
                    // 近すぎる候補は、ただ続きを読むのと変わらない
                    .filter(|&&j| self.cuts[j].abs_diff(end) > self.grain.0 / 2)
                    .map(|&j| {
                        let base = self.cuts[j] / DECIMATE;
                        let mut lags: Vec<(f32, usize)> = (base.saturating_sub(reach)..=base + reach)
                            .filter(|&s| s + w <= low.len())
                            .map(|s| (correlation(tail, &low[s..s + w]), s))
                            .collect();
                        lags.sort_by(|a, b| b.0.total_cmp(&a.0));
                        lags.truncate(REFINE);
                        (j, lags)
                    })
                    .filter(|(_, lags)| !lags.is_empty())
                    .collect();
                found.sort_by(|a, b| b.1[0].0.total_cmp(&a.1[0].0));
                found.truncate(JOINS);
                found.into_iter().map(|(cut, lags)| self.refine(end, cut, &lags)).collect()
            })
            .collect();
        !heads.is_empty() && self.joins.iter().all(|j| j.len() > RECENT)
    }

    fn refine(&self, end: usize, cut: usize, lags: &[(f32, usize)]) -> Join {
        let tail = &self.samples[end..end + self.fade];
        let mut best = Join { start: lags[0].1 * DECIMATE, cut, rho: -1.0 };
        for &(_, s) in lags {
            let s = s * DECIMATE;
            for start in s.saturating_sub(DECIMATE).max(GUARD)..=s + DECIMATE {
                if start + self.fade + GUARD > self.samples.len() {
                    break;
                }
                let rho = correlation(tail, &self.samples[start..start + self.fade]);
                if rho > best.rho {
                    best = Join { start, cut, rho };
                }
            }
        }
        best.rho = best.rho.max(0.0);
        best
    }

    /// 3 次 (Catmull-Rom) 補間で読む
    #[inline]
    fn read(&self, pos: f64) -> f32 {
        let i = (pos as usize).clamp(1, self.samples.len() - 3);
        let t = (pos - i as f64) as f32;
        let [a, b, c, d] = [self.samples[i - 1], self.samples[i], self.samples[i + 1], self.samples[i + 2]];
        b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
    }
}

/// 正規化相互相関
fn correlation(a: &[f32], b: &[f32]) -> f32 {
    let (mut ab, mut aa, mut bb) = ([0f32; 8], [0f32; 8], [0f32; 8]);
    for (x, y) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for k in 0..8 {
            ab[k] += x[k] * y[k];
            aa[k] += x[k] * x[k];
            bb[k] += y[k] * y[k];
        }
    }
    let s = |v: [f32; 8]| v.iter().sum::<f32>();
    s(ab) / (s(aa) * s(bb)).sqrt().max(1e-12)
}

/// 帯域を落としてから間引く (窓付き sinc)
fn decimate(x: &[f32]) -> Vec<f32> {
    const R: isize = 4 * DECIMATE as isize;
    let taps: Vec<f32> = (-R..=R)
        .map(|i| {
            let t = i as f32 / DECIMATE as f32 * 0.8;
            let sinc = if i == 0 { 1.0 } else { (std::f32::consts::PI * t).sin() / (std::f32::consts::PI * t) };
            sinc * (0.5 + 0.5 * (std::f32::consts::PI * i as f32 / (R + 1) as f32).cos())
        })
        .collect();
    let gain = 1.0 / taps.iter().sum::<f32>();
    (0..x.len() / DECIMATE)
        .map(|k| {
            let at = (k * DECIMATE) as isize - R;
            let sum: f32 = taps.iter().enumerate().map(|(i, h)| h * x.get((at + i as isize) as usize).unwrap_or(&0.0)).sum();
            sum * gain
        })
        .collect()
}

/// 素材を等分し、それぞれで突発音から最も遠い所を選ぶ
fn quiet_cuts(x: &[f32], fade: usize, period: usize, margin: usize) -> Vec<usize> {
    const BLOCK: usize = SAMPLE_RATE as usize / 200;
    let power: Vec<f32> = x.chunks_exact(BLOCK).map(|b| b.iter().map(|v| v * v).sum::<f32>() / BLOCK as f32).collect();
    // ドラムの 1 回転ぶんで均す。短く区切ると、回転に合わせた強弱を突発音と取り違える
    let span = (period / BLOCK).max(1);
    let level: Vec<f32> =
        power.windows(span).map(|w| 10.0 * (w.iter().sum::<f32>() / span as f32 + 1e-12).log10()).collect();
    let mut sorted = level.clone();
    sorted.sort_by(f32::total_cmp);
    let median = sorted[sorted.len() / 2];
    let worst = |at: usize| {
        let to = ((at + fade) / BLOCK + 1).min(level.len());
        level[(at / BLOCK + 1).saturating_sub(span).min(to)..to].iter().map(|l| (l - median).abs()).fold(0.0, f32::max)
    };
    let (from, to) = (margin, x.len().saturating_sub(fade + margin));
    let cell = (to.saturating_sub(from) / CUTS).max(1);
    (0..CUTS)
        .filter_map(|c| {
            let at = from + c * cell;
            let best = (at..at + cell).step_by((cell / 8).max(1)).map(|a| (worst(a), a)).min_by(|a, b| a.0.total_cmp(&b.0))?;
            (best.0 < OUTLIER_DB).then_some(best.1)
        })
        .collect()
}

/// 1 つの素材を鳴らし続ける
#[derive(Clone, Debug)]
pub struct GrainPlayer {
    table: Arc<GrainTable>,
    rng: Rng,
    pos: f64,
    /// 今の粒の終わりの候補
    end: usize,
    /// 重ねている次の粒の位置と相関
    next: Option<(f64, f32)>,
    recent: [usize; RECENT],
    turn: usize,
}

impl GrainPlayer {
    pub fn new(table: Arc<GrainTable>, seed: u64) -> Self {
        let mut p = Self { table, rng: Rng::new(seed), pos: 0.0, end: 0, next: None, recent: [usize::MAX; RECENT], turn: 0 };
        let k = p.pick(p.table.joins[0].len());
        p.pos = p.table.joins[0][k].start as f64;
        p.end = p.choose_end();
        p
    }

    fn pick(&mut self, n: usize) -> usize {
        ((self.rng.uniform() * n as f32) as usize).min(n - 1)
    }

    fn choose_end(&mut self) -> usize {
        let t = self.table.clone();
        let (lo, hi) = (self.pos as usize + t.grain.0 - t.fade, self.pos as usize + t.grain.1 - t.fade);
        let a = t.cuts.partition_point(|&c| c < lo);
        let b = t.cuts.partition_point(|&c| c <= hi);
        if a < b { a + self.pick(b - a) } else { a.min(t.cuts.len() - 1) }
    }

    fn choose_join(&mut self) -> Join {
        let t = self.table.clone();
        let joins = &t.joins[self.end];
        let fresh = |j: &&Join| !self.recent.contains(&j.cut);
        let n = joins.iter().filter(fresh).count();
        let j = if n == 0 {
            joins[self.pick(joins.len())]
        } else {
            let k = ((self.rng.uniform() * n as f32) as usize).min(n - 1);
            *joins.iter().filter(|j| !self.recent.contains(&j.cut)).nth(k).unwrap()
        };
        self.recent[self.turn % RECENT] = j.cut;
        self.turn = self.turn.wrapping_add(1);
        j
    }

    /// 1 サンプル進める。`rate` は読み出しの速さ (1 = 録音どおり)
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self, rate: f32) -> f32 {
        let past = self.pos - self.table.cuts[self.end] as f64;
        if self.next.is_none() && past >= 0.0 {
            let j = self.choose_join();
            self.next = Some((j.start as f64 + past, j.rho));
        }
        let mut out = self.table.read(self.pos);
        self.pos += rate as f64;
        if let Some((pos, rho)) = self.next {
            let x = (past / self.table.fade as f64).clamp(0.0, 1.0) as f32;
            let b = x * x * (3.0 - 2.0 * x);
            let a = 1.0 - b;
            out = (a * out + b * self.table.read(pos)) / (a * a + b * b + 2.0 * rho * a * b).sqrt();
            let pos = pos + rate as f64;
            if x >= 1.0 {
                (self.pos, self.next) = (pos, None);
                self.end = self.choose_end();
            } else {
                self.next = Some((pos, rho));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    const SR: usize = SAMPLE_RATE as usize;

    fn noise(seconds: usize) -> Vec<f32> {
        let (mut rng, mut y) = (Rng::new(7), 0.0);
        (0..seconds * SR)
            .map(|_| {
                y += 0.1 * (rng.normal() - y);
                y * 0.3
            })
            .collect()
    }

    fn drum(seconds: usize) -> Vec<f32> {
        let n = noise(seconds);
        (0..seconds * SR)
            .map(|i| {
                let t = (i as f64 / SR as f64 * 29.97).fract() as f32;
                (1..6).map(|h| 0.1 / h as f32 * (TAU * t * h as f32 + h as f32).sin()).sum::<f32>() + 0.1 * n[i]
            })
            .collect()
    }

    fn play(source: Vec<f32>, seconds: usize, rate: f32) -> Vec<f32> {
        let table = Arc::new(GrainTable::new(source, GrainParams::default()).unwrap());
        assert!(!table.is_simple_loop());
        let mut p = GrainPlayer::new(table, 3);
        (0..seconds * SR).map(|_| p.next(rate)).collect()
    }

    fn levels(x: &[f32], block: usize) -> Vec<f32> {
        x.chunks_exact(block).map(|b| 10.0 * (b.iter().map(|v| v * v).sum::<f32>() / block as f32).log10()).collect()
    }

    /// 59.94 Hz の ±12 Hz にある成分のうち、±1 Hz に収まる割合 [dB]
    fn smear(x: &[f32]) -> f32 {
        const BLOCK: usize = 1000;
        // 59.94 Hz を 0 Hz に移して間引く
        let low: Vec<(f64, f64)> = x
            .chunks_exact(BLOCK)
            .enumerate()
            .map(|(k, b)| {
                b.iter().enumerate().fold((0.0, 0.0), |s, (i, v)| {
                    let a = std::f64::consts::TAU * 59.94 * (k * BLOCK + i) as f64 / SR as f64;
                    (s.0 + *v as f64 * a.cos(), s.1 - *v as f64 * a.sin())
                })
            })
            .collect();
        let n = low.len() as f64;
        let bins = (12.0 * n * BLOCK as f64 / SR as f64) as i32;
        let (mut near, mut all) = (0.0, 0.0);
        for f in -bins..=bins {
            let (mut re, mut im) = (0.0, 0.0);
            for (k, (a, b)) in low.iter().enumerate() {
                let w = 0.5 - 0.5 * (std::f64::consts::TAU * k as f64 / n).cos();
                let (s, c) = (-std::f64::consts::TAU * f as f64 * k as f64 / n).sin_cos();
                re += w * (a * c - b * s);
                im += w * (a * s + b * c);
            }
            let p = re * re + im * im;
            all += p;
            near += if f.abs() * 12 <= bins { p } else { 0.0 };
        }
        (10.0 * (near / all).log10()) as f32
    }

    #[test]
    fn keeps_the_drum_pitch_and_level() {
        let y = play(drum(10), 60, 1.0);
        assert!(smear(&y) > -0.5, "濁り {}", smear(&y));
        let l = levels(&y, SR / 10);
        let mean = l.iter().sum::<f32>() / l.len() as f32;
        assert!(l.iter().all(|v| (v - mean).abs() < 1.0), "音量の段差");
    }

    #[test]
    fn noise_does_not_repeat_or_dip() {
        let y = play(noise(10), 30, 1.0);
        let l = levels(&y, SR / 10);
        let mean = l.iter().sum::<f32>() / l.len() as f32;
        assert!(l.iter().all(|v| (v - mean).abs() < 2.0), "音量の段差");
        let low = decimate(&y).into_iter().step_by(2).collect::<Vec<_>>();
        let per_s = SR / DECIMATE / 2;
        let worst = (per_s..10 * per_s).map(|k| correlation(&low[k..], &low[..low.len() - k])).fold(0.0, f32::max);
        assert!(worst < 0.3, "繰り返し {worst}");
    }

    #[test]
    fn same_seed_gives_the_same_sound() {
        assert_eq!(play(noise(5), 5, 1.3), play(noise(5), 5, 1.3));
    }

    #[test]
    fn short_material_falls_back_to_a_loop() {
        let t = Arc::new(GrainTable::new(noise(2), GrainParams::default()).unwrap());
        assert!(t.is_simple_loop());
        let mut p = GrainPlayer::new(t, 1);
        assert!((0..10 * SR).map(|_| p.next(1.5)).all(|v| v.is_finite() && v.abs() < 1.0));
        assert!(GrainTable::new(vec![0.0; 100], GrainParams::default()).is_err());
    }

    /// 突発音のある所では、つながない
    #[test]
    fn avoids_joining_at_clicks() {
        let mut x = noise(10);
        x[5 * SR..5 * SR + 200].iter_mut().for_each(|v| *v += 0.9);
        let t = GrainTable::new(x, GrainParams::default()).unwrap();
        assert!(t.cuts.iter().all(|&c| c + t.fade < 5 * SR || c > 5 * SR + 200));
    }
}
