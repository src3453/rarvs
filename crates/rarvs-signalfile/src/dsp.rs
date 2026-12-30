//! 標本化し直しと FM の復調。フィルタはどれも直線位相の FIR で、遅れは位置の計算で打ち消す。

use std::f64::consts::{PI, TAU};

/// 窓付き sinc の低域通過。`fc` は遮断周波数 / 標本化周波数。直流の利得は 1
pub fn lowpass(taps: usize, fc: f64) -> Vec<f32> {
    let mid = (taps - 1) as f64 / 2.0;
    let h: Vec<f64> = (0..taps).map(|i| sinc(2.0 * fc * (i as f64 - mid)) * blackman((i as f64 - mid) / (mid + 1.0))).collect();
    let sum: f64 = h.iter().sum();
    h.iter().map(|v| (v / sum) as f32).collect()
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-9 { 1.0 } else { (PI * x).sin() / (PI * x) }
}

/// t は −1..1
fn blackman(t: f64) -> f64 {
    if t.abs() >= 1.0 { 0.0 } else { 0.42 + 0.5 * (PI * t).cos() + 0.08 * (TAU * t).cos() }
}

#[inline]
pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0f32; 8];
    let (ca, cb) = (a.chunks_exact(8), b.chunks_exact(8));
    let tail: f32 = ca.remainder().iter().zip(cb.remainder()).map(|(x, y)| x * y).sum();
    for (x, y) in ca.zip(cb) {
        for k in 0..8 {
            acc[k] += x[k] * y[k];
        }
    }
    acc.iter().sum::<f32>() + tail
}

/// 正の周波数だけを通す帯域通過 (出力は解析信号)
pub struct Analytic {
    re: Vec<f32>,
    im: Vec<f32>,
}

impl Analytic {
    /// `lo`〜`hi` は標本化周波数に対する比
    pub fn new(taps: usize, lo: f64, hi: f64) -> Self {
        let base = lowpass(taps, 0.5 * (hi - lo));
        let mid = (taps - 1) as f64 / 2.0;
        let w = TAU * 0.5 * (lo + hi);
        let part = |f: fn(f64) -> f64| base.iter().enumerate().map(|(i, h)| (2.0 * *h as f64 * f(w * (mid - i as f64))) as f32).collect();
        Self { re: part(f64::cos), im: part(f64::sin) }
    }

    /// 前後に伸ばす標本数
    pub fn half(&self) -> usize {
        self.re.len() / 2
    }

    /// `x` の先頭から数えた窓の中央の値
    #[inline]
    pub fn at(&self, x: &[f32]) -> (f32, f32) {
        (dot(&self.re, &x[..self.re.len()]), dot(&self.im, &x[..self.im.len()]))
    }
}

/// 小数の位置で標本化し直すフィルタ (多相の窓付き sinc)
pub struct Resampler {
    taps: usize,
    table: Vec<f32>,
}

const PHASES: usize = 1024;

impl Resampler {
    /// `fc` は入力の標本化周波数に対する遮断周波数の比
    pub fn new(fc: f64) -> Self {
        let fc = fc.min(0.48);
        let half = (4.0 / fc).ceil().max(8.0) as usize;
        let taps = 2 * half;
        let mut table = Vec::with_capacity((PHASES + 1) * taps);
        for p in 0..=PHASES {
            let t = p as f64 / PHASES as f64;
            let h: Vec<f64> = (0..taps)
                .map(|i| {
                    let d = i as f64 - (half - 1) as f64 - t;
                    sinc(2.0 * fc * d) * blackman(d / half as f64)
                })
                .collect();
            let sum: f64 = h.iter().sum();
            table.extend(h.iter().map(|v| (v / sum) as f32));
        }
        Self { taps, table }
    }

    pub fn half(&self) -> usize {
        self.taps / 2
    }

    /// `x[pos]` を補間する。端では一番近い値を使う
    #[inline]
    pub fn at(&self, x: &[f32], pos: f64) -> f32 {
        let i = pos.floor();
        let p = ((pos - i) * PHASES as f64).round() as usize;
        let h = &self.table[p * self.taps..(p + 1) * self.taps];
        let start = i as isize - (self.half() as isize - 1);
        if start >= 0 && start as usize + self.taps <= x.len() {
            return dot(h, &x[start as usize..start as usize + self.taps]);
        }
        if x.is_empty() {
            return 0.0;
        }
        h.iter().enumerate().map(|(k, h)| h * x[(start + k as isize).clamp(0, x.len() as isize - 1) as usize]).sum()
    }
}

/// 通算の位置を持つ標本の列。使い終えた先頭は捨てる
#[derive(Default)]
pub struct Track {
    /// 先頭の標本の通算番号
    pub start: i64,
    pub data: Vec<f32>,
}

impl Track {
    pub fn end(&self) -> i64 {
        self.start + self.data.len() as i64
    }

    /// `at` より前を捨てる (まとめて捨てて、詰め直しを減らす)
    pub fn discard(&mut self, at: i64) {
        let n = (at - self.start).clamp(0, self.data.len() as i64) as usize;
        if n > self.data.len() / 2 {
            self.data.drain(..n);
            self.start += n as i64;
        }
    }

    #[inline]
    pub fn sample(&self, r: &Resampler, pos: f64) -> f32 {
        r.at(&self.data, pos - self.start as f64)
    }
}
