//! 同期パルスの検出と、垂直同期・ラインの始まりの決定。位置の単位はどれも入力の標本。

use crate::dsp::Track;
use rarvs_core::timing::Standard;

/// しきい値より低い区間
#[derive(Clone, Copy, Debug)]
pub struct Pulse {
    pub fall: f64,
    pub width: f64,
}

/// 移動平均で雑音と副搬送波を抑えながら、同期パルスを順に拾う
#[derive(Default)]
pub struct Slicer {
    /// 次に調べる標本の通算番号
    next: i64,
    window: usize,
    prev: f32,
    fall: Option<f64>,
    pub pulses: Vec<Pulse>,
}

impl Slicer {
    pub fn new(start: i64, rate: f64) -> Self {
        let window = window(rate);
        Self { next: start + window as i64, window, prev: f32::MAX, fall: None, pulses: Vec::new() }
    }

    pub fn run(&mut self, base: &Track, thr: f32) {
        let w = self.window;
        let from = (self.next - w as i64 - base.start).max(0) as usize;
        if base.data.len() < from + w + 1 {
            return;
        }
        let mut acc: f64 = base.data[from..from + w].iter().map(|v| *v as f64).sum();
        let norm = 1.0 / w as f64;
        // 平均の窓の中央の位置
        let mid = base.start as f64 - 0.5 * (w as f64 - 1.0);
        for i in from + w..base.data.len() {
            acc += (base.data[i] - base.data[i - w]) as f64;
            let cur = (acc * norm) as f32;
            let cross = || mid + i as f64 - 1.0 + ((thr - self.prev) / (cur - self.prev)) as f64;
            if self.prev >= thr && cur < thr {
                self.fall = Some(if self.prev == f32::MAX { mid + i as f64 } else { cross() });
            } else if self.prev < thr && cur >= thr {
                if let Some(fall) = self.fall.take() {
                    self.pulses.push(Pulse { fall, width: cross() - fall });
                }
            }
            self.prev = cur;
        }
        self.next = base.end();
    }

    pub fn discard(&mut self, at: f64) {
        let n = self.pulses.partition_point(|p| p.fall < at);
        self.pulses.drain(..n);
    }
}

/// 移動平均の長さ (約 0.45 µs)
fn window(rate: f64) -> usize {
    ((0.45e-6 * rate).round() as usize).max(3)
}

/// 信号のレベル (同期の先端とブランキング)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tip {
    pub sync: f32,
    pub blank: f32,
}

impl Tip {
    pub fn threshold(&self) -> f32 {
        0.5 * (self.sync + self.blank)
    }
}

/// 水平同期らしい幅か
pub fn is_hsync(p: &Pulse, h: f64) -> bool {
    (0.05..0.105).contains(&(p.width / h))
}

fn is_broad(p: &Pulse, h: f64) -> bool {
    (0.32..0.49).contains(&(p.width / h))
}

/// 続いた水平同期の間隔から求めたライン周期と、そろっていたパルスの数
pub fn line_period(pulses: &[Pulse], nominal: f64) -> Option<(f64, usize)> {
    let falls: Vec<f64> = pulses.iter().filter(|p| is_hsync(p, nominal)).map(|p| p.fall).collect();
    let mut d: Vec<f64> = falls.windows(2).map(|w| w[1] - w[0]).filter(|d| (d / nominal - 1.0).abs() < 0.06).collect();
    if d.len() < 16 {
        return None;
    }
    d.sort_by(f64::total_cmp);
    let mid = d[d.len() / 2];
    // 中央値のまわりだけを平均して、標本の間隔より細かく決める
    let near: Vec<f64> = d.into_iter().filter(|d| (d / mid - 1.0).abs() < 0.01).collect();
    Some((near.iter().sum::<f64>() / near.len() as f64, near.len()))
}

/// レベルを推定する。同期は 1 ラインの約 8 % を占め、その次に低いのがブランキング
pub fn estimate_levels(base: &Track, rate: f64, nominal_h: f64) -> Option<(Tip, f64, usize)> {
    let w = window(rate);
    let mut avg: Vec<f32> = base.data.chunks_exact(w).map(|c| c.iter().sum::<f32>() / w as f32).collect();
    if avg.len() < 1000 {
        return None;
    }
    avg.sort_by(f32::total_cmp);
    let at = |q: f64| avg[(q * (avg.len() - 1) as f64) as usize];
    let sync = at(0.03);
    [0.11, 0.13, 0.16, 0.2, 0.3]
        .into_iter()
        .filter_map(|q| {
            let tip = Tip { sync, blank: at(q) };
            if tip.blank - tip.sync < 1e-4 {
                return None;
            }
            let mut s = Slicer::new(base.start, rate);
            s.run(base, tip.threshold());
            let (h, n) = line_period(&s.pulses, nominal_h)?;
            Some((tip, h, n))
        })
        // 同じ数なら低いほう (先に見たもの) を使う
        .reduce(|a, b| if b.2 as f64 > a.2 as f64 * 1.05 { b } else { a })
}

/// 垂直同期の始まり
#[derive(Clone, Copy, Debug)]
pub struct Vertical {
    pub at: f64,
    /// 0 = 第 1 フィールド (ラインの頭から始まる)、1 = 第 2 (半ライン)。None = 分からない
    pub parity: Option<u8>,
}

/// `from`〜`to` にある垂直同期 (幅広パルスの並び) を順に返す
pub fn find_verticals(pulses: &[Pulse], h: f64, from: f64, to: f64) -> Vec<Vertical> {
    let mut out: Vec<Vertical> = Vec::new();
    let broad: Vec<f64> = pulses.iter().filter(|p| is_broad(p, h)).map(|p| p.fall).collect();
    let mut i = 0;
    while i < broad.len() {
        let mut j = i;
        while j + 1 < broad.len() && ((broad[j + 1] - broad[j]) / h - 0.5).abs() < 0.08 {
            j += 1;
        }
        if j - i >= 2 && broad[i] >= from && broad[i] < to {
            out.push(Vertical { at: broad[i], parity: parity(pulses, h, broad[i]) });
        }
        i = j + 1;
    }
    out
}

/// 垂直同期の後の水平同期が、垂直同期の始まりからラインの整数倍か半端か。
/// テープでは直前にヘッドの切替があるので、後のほうを先に見る
fn parity(pulses: &[Pulse], h: f64, at: f64) -> Option<u8> {
    let vote = |a: f64, b: f64| {
        let lo = pulses.partition_point(|p| p.fall < at + a * h);
        let mut votes = [0usize; 2];
        for p in pulses[lo..].iter().take_while(|p| p.fall < at + b * h).filter(|p| is_hsync(p, h)) {
            let f = ((p.fall - at) / h).rem_euclid(1.0);
            votes[(0.25..0.75).contains(&f) as usize] += 1;
        }
        (votes[0] + votes[1] >= 4).then_some((votes[1] > votes[0]) as u8)
    };
    vote(6.2, 24.0).or_else(|| vote(-20.0, -3.2))
}

/// 1 フィールドのラインの始まり
pub struct Lines {
    /// 各ラインの同期の立ち下がり (最後の要素は次のラインの頭)
    pub at: Vec<f64>,
    /// 同期を見つけたラインか
    pub found: Vec<bool>,
}

/// 最初のラインの頭 `x0` から、同期を追いかける。`gain` は見つけた位置に寄せる割合
pub fn trace_lines(pulses: &[Pulse], x0: f64, h: f64, count: usize, gain: f64) -> Lines {
    let (mut at, mut found) = (Vec::with_capacity(count + 1), Vec::with_capacity(count));
    let mut k = pulses.partition_point(|p| p.fall < x0 - h);
    let (mut pred, mut period) = (x0, h);
    // 予測から外れた位置に、続けて現れる同期 (位置のずれ, 回数)
    let mut other = (0.0f64, 0u32);
    for _ in 0..=count {
        while k + 1 < pulses.len() && (pulses[k + 1].fall - pred).abs() <= (pulses[k].fall - pred).abs() {
            k += 1;
        }
        // 予測のまわりで、幅の足りるパルスのうち一番近いもの
        let near = (k.saturating_sub(2)..(k + 3).min(pulses.len()))
            .map(|i| &pulses[i])
            .filter(|p| p.width > 0.02 * h)
            .map(|p| (p.fall - pred, is_hsync(p, h)))
            .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()));
        let mut x = pred;
        let mut hit = false;
        match near {
            Some((d, _)) if d.abs() < 0.06 * h => {
                x = pred + gain * d;
                period = (period + 0.02 * d).clamp(h * 0.985, h * 1.015);
                other = (0.0, 0);
                hit = true;
            }
            Some((d, true)) if d.abs() < 0.45 * h => {
                other = if other.1 > 0 && (d - other.0).abs() < 0.03 * h { (d, other.1 + 1) } else { (d, 1) };
                if other.1 >= 3 {
                    x = pred + d;
                    other = (0.0, 0);
                    hit = true;
                }
            }
            _ => {}
        }
        at.push(x);
        found.push(hit);
        pred = x + period;
    }
    found.pop();
    Lines { at, found }
}

/// 垂直同期の始まりから、フィールドのバッファの最初のラインまでのライン数
pub fn first_line_offset(s: &Standard, parity: u8) -> f64 {
    let p = parity as usize & 1;
    s.raster_first_line[p] as f64 - s.vsync_line[p] as f64
}
