//! 連続した標本の列 (コンポジット・RF) からフィールドを作る。
//!
//! 1. 前段: RF なら帯域通過 → FM の復調 → ディエンファシス。テープなら低域変換された色も取り出す
//! 2. 同期の検出 ([`crate::sync`]) で、垂直同期とラインの始まりを決める
//! 3. ラインごとに 4fsc へ標本化し直す。コンポジットは、残った時間軸の揺れをバーストの位相で直す。
//!    低域変換の色は、トラックごとの位相の回転をバーストから求めて戻し、副搬送波に載せる

use crate::dsp::{Analytic, Resampler, Track, dot, lowpass};
use crate::pcm::{Pcm, PcmReader};
use crate::sync::{self, Slicer, Tip};
use crate::{Decoded, Field, Levels, Quality, RfParams, SignalKind, SignalSpec};
use rarvs_core::raster::{Pulse, line_info};
use rarvs_core::timing::{Standard, TvStandard};
use rayon::prelude::*;
use std::f64::consts::{FRAC_PI_2, TAU};

type C = (f32, f32);

fn mul(a: C, b: C) -> C {
    (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
}
fn conj(a: C) -> C {
    (a.0, -a.1)
}
fn cis(t: f64) -> C {
    (t.cos() as f32, t.sin() as f32)
}
fn abs(a: C) -> f32 {
    a.0.hypot(a.1)
}
fn arg(a: C) -> f64 {
    (a.1 as f64).atan2(a.0 as f64)
}
fn unit(a: C) -> C {
    let m = abs(a);
    if m > 1e-9 { (a.0 / m, a.1 / m) } else { (0.0, 0.0) }
}
fn sum(it: impl Iterator<Item = C>) -> C {
    it.fold((0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1))
}
fn wrap(t: f64) -> f64 {
    t - TAU * (t / TAU).round()
}

/// 並列に処理するかたまり [出力の標本]
const CHUNK: usize = 1 << 14;
/// 復調器が前後に余分に読む時間 [s] (ディエンファシスが落ち着くまで)
const SETTLE: f64 = 15e-6;

/// FM の復調器
struct Demod {
    band: Analytic,
    /// 間引き
    d: usize,
    /// 中心の搬送波の、出力 1 標本ぶんの回転 (打ち消す向き)
    spin: C,
    f0: f64,
    /// 復調器の出力の周波数 [Hz]
    rate: f64,
    f_sync: f64,
    ire_per_hz: f64,
    sync_ire: f64,
    /// ディエンファシスの係数 (b0, b1, a1)
    de: (f32, f32, f32),
    /// ディエンファシスの T2 [s]
    t2: f64,
    warm: usize,
    chroma: Option<LowBand>,
}

/// 低域変換の色を取り出す 2 段のフィルタ
struct LowBand {
    /// 搬送波 [Hz]
    carrier: f64,
    first: Vec<f32>,
    d: usize,
    band: Analytic,
    /// 狭い帯域を通した短いバーストが、続いた色より大きく測れる割合
    burst_gain: f32,
}

impl Demod {
    fn new(p: &RfParams, s: &Standard, fs: f64) -> Result<Self, String> {
        let (f_sync, f_white) = (p.sync_mhz as f64 * 1e6, p.white_mhz as f64 * 1e6);
        let (bw, under) = (p.video_bw_mhz as f64 * 1e6, p.color_under_khz as f64 * 1e3);
        if !(f_white > f_sync && f_sync > 0.5e6 && bw > 0.5e6) {
            return Err("RF の搬送波の設定が正しくありません".into());
        }
        if fs < 2.1 * f_white {
            return Err(format!("標本化周波数が低すぎて、{:.1} MHz の搬送波を復調できません", p.white_mhz));
        }
        let lo = (f_sync - bw).max(if under > 0.0 { under + 0.6e6 } else { 0.5e6 });
        let hi = (f_white + bw).min(0.49 * fs);
        let d = ((fs / (1.25 * (hi - lo)).max(14e6)) as usize).max(1);
        let rate = fs / d as f64;
        let f0 = 0.5 * (f_sync + f_white);
        let taps = ((3.6 * fs / 0.9e6) as usize).clamp(33, 160) | 1;
        let (t1, t2) = (p.t1_us as f64 * 1e-6, p.t2_us as f64 * 1e-6);
        let k = 2.0 * rate;
        let a0 = 1.0 + k * t1;
        let de = (((1.0 + k * t2) / a0) as f32, ((1.0 - k * t2) / a0) as f32, ((1.0 - k * t1) / a0) as f32);
        let chroma = (under > 0.0).then(|| {
            let d = ((fs / 5e6) as usize).max(1);
            let low = fs / d as f64;
            let taps = ((3.6 * fs / 2.4e6) as usize).max(9) | 1;
            // バーストの幅の矩形を同じ帯域に通し、測る区間で平均する
            let kernel = lowpass(61, 0.55e6 / low);
            let (from, to, fs4) = (s.burst_start as f64, s.burst_end as f64, nominal_fs(s));
            let gate = burst_gate(s);
            let at = |n: f64| -> f32 {
                kernel.iter().enumerate().filter(|(i, _)| (from..to).contains(&(n + (*i as f64 - 30.0) / low * fs4))).map(|(_, h)| h).sum()
            };
            let burst_gain = gate.clone().map(|n| at(n as f64)).sum::<f32>() / gate.len() as f32;
            LowBand {
                burst_gain,
                carrier: under,
                first: lowpass(taps, 2.0e6 / fs),
                d,
                band: Analytic::new(61, (under - 0.55e6).max(0.05e6) / low, (under + 0.55e6) / low),
            }
        });
        Ok(Self {
            band: Analytic::new(taps, lo / fs, hi / fs),
            d,
            spin: cis(-TAU * f0 / rate),
            f0,
            rate,
            f_sync,
            ire_per_hz: (s.ire.white - s.ire.sync) as f64 / (f_white - f_sync),
            sync_ire: s.ire.sync as f64,
            de,
            t2,
            warm: (SETTLE * rate) as usize,
            chroma,
        })
    }

    /// 出力 `m0..m0 + n` を復調する
    fn run(&self, raw: &Track, m0: i64, n: usize) -> Vec<f32> {
        let half = self.band.half() as i64;
        let first = m0 - self.warm as i64;
        let z = |m: i64| self.band.at(&raw.data[(m * self.d as i64 - half - raw.start) as usize..]);
        let mut prev = z(first - 1);
        let scale = self.rate / TAU;
        let mut out = Vec::with_capacity(n);
        let (b0, b1, a1) = self.de;
        let (mut px, mut py) = (0.0f32, 0.0f32);
        for i in 0..n + self.warm {
            let cur = z(first + i as i64);
            let p = mul(mul(cur, conj(prev)), self.spin);
            prev = cur;
            let f = self.f0 + p.1.atan2(p.0) as f64 * scale;
            // 搬送波が途切れたところの飛びは、映像としてありえる範囲で切る
            let x = (self.sync_ire + (f - self.f_sync) * self.ire_per_hz).clamp(-120.0, 220.0) as f32;
            if i == 0 {
                (px, py) = (x, x);
            }
            let y = b0 * x + b1 * px - a1 * py;
            (px, py) = (x, y);
            if i >= self.warm {
                out.push(y);
            }
        }
        out
    }
}

/// `ready..end` をかたまりに分けて並列に計算し、`track` の後ろに足す
fn extend(track: &mut Track, end: i64, f: impl Fn(i64, usize) -> Vec<f32> + Sync) {
    let from = track.end();
    if end <= from {
        return;
    }
    let n = (end - from) as usize;
    let parts: Vec<Vec<f32>> =
        (0..n.div_ceil(CHUNK)).into_par_iter().map(|c| f(from + (c * CHUNK) as i64, CHUNK.min(n - c * CHUNK))).collect();
    parts.iter().for_each(|p| track.data.extend_from_slice(p));
}

pub struct StreamDecoder {
    std: &'static Standard,
    reader: PcmReader,
    total: Option<u64>,
    fs: f64,
    sign: f32,
    levels: Levels,
    eof: bool,
    demod: Option<Demod>,
    raw: Track,
    /// 映像 (コンポジットなら標本そのまま、RF なら復調した IRE)
    base: Track,
    /// 低域変換の色: 間引いた信号と、その解析信号
    low: Track,
    low_re: Track,
    low_im: Track,
    luma: Resampler,
    chroma: Resampler,
    /// `base` の標本化周波数
    rate: f64,
    slicer: Slicer,
    tip: Tip,
    /// ライン周期 [`base` の標本]
    h: f64,
    /// 今のフィールドの前の垂直同期 (None = まだ探していない)
    at: Option<f64>,
    parity: u8,
    last_true: Option<u8>,
    /// 垂直同期を続けて見失った回数
    missed: u32,
    vsync: bool,
    /// 色のバーストの振幅 (フィールドをまたいで平均する)
    burst: f32,
    /// テープの輪郭の補正: ディエンファシスの T2 をこの時定数 [s] に縮める (0 = まだ測っていない)
    shelf: f64,
}

impl StreamDecoder {
    pub fn open(spec: &SignalSpec, pcm: Pcm, seconds: f64) -> Result<Self, String> {
        let std = spec.standard.spec();
        let fs = spec.sample_rate;
        if !(8e6..=200e6).contains(&fs) {
            return Err("標本化周波数は 8〜200 MHz で指定してください".into());
        }
        if let Levels::Fixed { lo, hi } = spec.levels
            && (hi - lo).partial_cmp(&1.0).is_none_or(|o| o.is_lt())
        {
            return Err("信号レベルの範囲が正しくありません".into());
        }
        let demod = (spec.kind == SignalKind::Rf).then(|| Demod::new(&spec.rf, std, fs)).transpose()?;
        let step = demod.as_ref().map_or(1, |d| d.d * d.chroma.as_ref().map_or(1, |c| c.d)) as i64;
        let at = ((seconds.max(0.0) * fs) as i64).min(pcm.total.unwrap_or(u64::MAX / 4) as i64) / step * step;
        let reader = pcm.reader(at as u64)?;
        let rate = demod.as_ref().map_or(fs, |d| d.rate);
        let track = |start| Track { start, data: Vec::new() };
        let (mut base, mut low, mut analytic) = (at, 0, 0);
        if let Some(d) = &demod {
            base = (at + d.band.half() as i64) / d.d as i64 + d.warm as i64 + 2;
            if let Some(c) = &d.chroma {
                low = (at + c.first.len() as i64 / 2) / c.d as i64 + 1;
                analytic = low + c.band.half() as i64;
            }
        }
        // 出力の帯域は 4fsc のナイキストまで。テープの輝度は記録した帯域で切る
        let mut cut = 0.46 * std.fs as f64;
        if demod.as_ref().is_some_and(|d| d.chroma.is_some()) {
            cut = cut.min(spec.rf.video_bw_mhz as f64 * 1e6 * 1.1);
        }
        let low_rate = demod.as_ref().and_then(|d| d.chroma.as_ref()).map_or(1.0, |c| fs / c.d as f64);
        Ok(Self {
            std,
            reader,
            total: pcm.total,
            fs,
            sign: if spec.invert { -1.0 } else { 1.0 },
            // RF の周波数はデッキの調整で少しずれるので、いつも測って合わせる
            levels: if demod.is_some() { Levels::Auto } else { spec.levels },
            eof: false,
            raw: track(at),
            base: track(base),
            low: track(low),
            low_re: track(analytic),
            low_im: track(analytic),
            luma: Resampler::new(cut / rate),
            chroma: Resampler::new((1.5e6 / low_rate).min(0.45)),
            rate,
            slicer: Slicer::new(base, rate),
            tip: Tip { sync: 0.0, blank: 0.0 },
            h: rate * std.line_samples as f64 / nominal_fs(std),
            at: None,
            parity: 0,
            last_true: None,
            missed: 0,
            vsync: false,
            burst: 0.0,
            shelf: 0.0,
            demod,
        })
    }

    pub fn duration(&self) -> Option<f64> {
        self.total.map(|t| t as f64 / self.fs)
    }

    /// 測った同期の先端とブランキングの搬送波 [MHz] (RF のとき)
    pub(crate) fn carriers_mhz(&self) -> (f32, f32) {
        self.demod.as_ref().map_or((0.0, 0.0), |d| {
            let f = |ire: f32| ((d.f_sync + (ire as f64 - d.sync_ire) / d.ire_per_hz) * 1e-6) as f32;
            (f(self.tip.sync), f(self.tip.blank))
        })
    }

    fn nominal_h(&self) -> f64 {
        self.rate * self.std.line_samples as f64 / nominal_fs(self.std)
    }

    /// `base` の位置 → ファイルの標本の位置 (復調器の出力は隣り合う標本の差なので、半標本前になる)
    fn raw_pos(&self, pos: f64) -> f64 {
        self.demod.as_ref().map_or(pos, |d| (pos - 0.5) * d.d as f64)
    }

    /// `base` を `end` まで用意する。ファイルが足りなければ false
    fn ensure(&mut self, end: f64) -> Result<bool, String> {
        while (self.base.end() as f64) < end && !self.eof {
            let want = (self.fs / 15.0) as usize;
            let target = if self.demod.is_some() { &mut self.raw } else { &mut self.base };
            let from = target.data.len();
            self.eof = self.reader.read(want, &mut target.data)? < want;
            if self.sign < 0.0 {
                target.data[from..].iter_mut().for_each(|v| *v = -*v);
            }
            if let Some(d) = &self.demod {
                let raw = &self.raw;
                let last = |half: usize, step: usize, end: i64| (end - half as i64 - 1).div_euclid(step as i64);
                extend(&mut self.base, last(d.band.half(), d.d, raw.end()), |m, n| d.run(raw, m, n));
                let mut keep = self.base.end() * d.d as i64 - (d.band.half() + (d.warm + 2) * d.d) as i64;
                if let Some(c) = &d.chroma {
                    let half = c.first.len() / 2;
                    extend(&mut self.low, last(half, c.d, raw.end()), |m, n| {
                        let at = |i: usize| ((m + i as i64) * c.d as i64 - half as i64 - raw.start) as usize;
                        (0..n).map(|i| dot(&c.first, &raw.data[at(i)..at(i) + c.first.len()])).collect()
                    });
                    let low = &self.low;
                    let end = last(c.band.half(), 1, low.end());
                    let at = |i: i64| (i - c.band.half() as i64 - low.start) as usize;
                    extend(&mut self.low_re, end, |m, n| (0..n as i64).map(|i| c.band.at(&low.data[at(m + i)..]).0).collect());
                    extend(&mut self.low_im, end, |m, n| (0..n as i64).map(|i| c.band.at(&low.data[at(m + i)..]).1).collect());
                    keep = keep.min(self.low.end() * c.d as i64 - half as i64);
                    self.low.discard(self.low_re.end() - c.band.half() as i64);
                }
                self.raw.discard(keep);
            }
        }
        Ok(self.base.end() as f64 >= end)
    }

    /// 最初の垂直同期を探し、レベルとライン周期を決める
    fn acquire(&mut self) -> Result<f64, String> {
        let nominal = self.nominal_h();
        let start = self.base.start as f64;
        let field = self.std.total_lines_per_field * nominal;
        self.ensure(start + 3.3 * field)?;
        if let Some((tip, h, _)) = sync::estimate_levels(&self.base, self.rate, nominal) {
            (self.tip, self.h) = (tip, h);
            self.slicer = Slicer::new(self.base.start, self.rate);
            self.slicer.run(&self.base, tip.threshold());
            if let Some(v) = sync::find_verticals(&self.slicer.pulses, h, start, start + 1.5 * field).first() {
                self.vsync = true;
                self.last_true = v.parity;
                self.parity = v.parity.unwrap_or(0);
                return Ok(v.at);
            }
        }
        // 同期がない: 公称の周期で、そのまま流す
        self.vsync = false;
        Ok(start + 4.0 * nominal)
    }

    pub fn next_field(&mut self) -> Result<Option<Decoded>, String> {
        let at = match self.at {
            Some(at) => at,
            None => self.acquire()?,
        };
        let s = self.std;
        let field_len = s.total_lines_per_field * self.h;
        // 次の垂直同期と、その後の同期 (偶奇の判定) まで
        self.ensure(at + field_len * 1.02 + 26.0 * self.h)?;
        if (self.base.end() as f64) < at + field_len + 4.0 * self.h {
            return Ok(None);
        }
        self.slicer.run(&self.base, self.tip.threshold());

        let reach = if self.missed > 3 { 0.45 } else { 0.06 };
        let expected = at + field_len;
        let found = sync::find_verticals(&self.slicer.pulses, self.h, expected - reach * field_len, expected + reach * field_len);
        let next = found.into_iter().min_by(|a, b| (a.at - expected).abs().total_cmp(&(b.at - expected).abs()));

        let decoded = self.build(at, next.is_some());

        let flipped = self.parity ^ 1;
        self.parity = match next.and_then(|v| v.parity) {
            // 偶奇が続けて同じなら、インターレースしていない信号 (ゲーム機など)。バッファの偶奇は交互のままにする。
            // 交互だが合っていないなら、フィールドが抜けているので信号に合わせる
            Some(p) if p != flipped && self.last_true != Some(p) => p,
            _ => flipped,
        };
        self.last_true = next.map_or(self.last_true.map(|p| p ^ 1), |v| v.parity);
        self.missed = if next.is_some() { 0 } else { self.missed + 1 };
        self.vsync = next.is_some();
        let next_at = next.map_or(expected, |v| v.at);
        self.at = Some(next_at);
        let keep = next_at - 30.0 * self.h;
        self.slicer.discard(keep);
        let raw = self.raw_pos(keep);
        self.base.discard(keep as i64);
        if let Some(c) = self.demod.as_ref().and_then(|d| d.chroma.as_ref()) {
            let k = (raw / c.d as f64) as i64 - 64;
            self.low_re.discard(k);
            self.low_im.discard(k);
        }
        Ok(Some(decoded))
    }

    fn build(&mut self, vertical: f64, vsync: bool) -> Decoded {
        let s = self.std;
        let ls = s.line_samples;
        let mut field = Field::new(s);
        field.set_index(self.parity as u64);
        let rows = field.lines();
        let mut offset = sync::first_line_offset(s, self.parity);
        if self.last_true.is_some_and(|p| p != self.parity) {
            // 偶奇を読み替えたフィールドでも、ラインの頭を同期に合わせる
            offset += 0.5;
        }
        let tape = self.demod.as_ref().is_some_and(|d| d.chroma.is_some());
        let gain = if tape { 1.0 } else { 0.6 };
        let mut lines = sync::trace_lines(&self.slicer.pulses, vertical + offset * self.h, self.h, rows, gain);
        let info: Vec<_> = (0..rows).map(|l| line_info(s, field.stream_line(l))).collect();
        let has_burst: Vec<bool> = (0..rows).map(|l| lines.found[l] && info[l].halves[0] == Pulse::HSync).collect();
        let picture = info.iter().filter(|i| i.image_row.is_some()).count().max(1);
        let locked = (0..rows).filter(|&l| lines.found[l] && info[l].image_row.is_some()).count();
        let mut quality = Quality { lines: locked as f32 / picture as f32, vsync, ..Quality::default() };

        // ラインの標本 n の位置。RARVS の符号化した信号と同じところに、同期の立ち下がり (50 %) を置く
        let edge = if s.is_pal() { 1.17 } else { 0.67 };
        let position = |at: &[f64], l: usize, n: f64| at[l] + (at[l + 1] - at[l]) * (n - edge) / ls as f64;

        let gate = burst_gate(s);
        let reference = |l: usize, swing: f64| burst_reference(s, field.stream_line(l), swing);
        if !tape {
            // バーストの位相が安定している信号は、同期より細かくそれで合わせる
            let bursts: Vec<C> = (0..rows)
                .into_par_iter()
                .map(|l| {
                    if !has_burst[l] {
                        return (0.0, 0.0);
                    }
                    sum(gate.clone().map(|n| {
                        let v = self.base.sample(&self.luma, position(&lines.at, l, n as f64));
                        let c = cis(-FRAC_PI_2 * (n & 3) as f64);
                        (v * c.0, v * c.1)
                    }))
                })
                .collect();
            let lock = BurstLock::new(s, &bursts, None, &reference);
            quality.burst = lock.coherence;
            if let Some(residual) = lock.timing() {
                for (l, r) in residual.iter().enumerate() {
                    lines.at[l] -= r / FRAC_PI_2 * self.h / ls as f64;
                }
            }
        }

        field.data.par_chunks_mut(ls).enumerate().for_each(|(l, out)| {
            for (n, o) in out.iter_mut().enumerate() {
                *o = self.base.sample(&self.luma, position(&lines.at, l, n as f64));
            }
        });
        if tape {
            self.soften(&mut field, &has_burst);
        }
        self.level(&mut field, &has_burst);

        if tape {
            quality.burst = self.color(&mut field, &lines.at, &has_burst, &position);
        }
        // ラインの間隔は映像の区間で測る (ヘッドの切替を避ける)
        if let Some((h, _)) = sync::line_period(&self.slicer.pulses, self.nominal_h()) {
            self.h += 0.2 * (h - self.h);
            quality.measured_rate = self.h * self.fs / self.rate * nominal_fs(s) / ls as f64;
        }
        Decoded { field, time: self.raw_pos(vertical) / self.fs, quality }
    }

    /// 実機のテープは、ヘッドアンプの特性や録画側の輪郭強調のために、規格のディエンファシスだけでは輪郭が行き過ぎる。
    /// 形の分かっている同期の終わりで行き過ぎを測り、収まるまで T2 を縮める
    fn soften(&mut self, field: &mut Field, valid: &[bool]) {
        const LIMIT: f32 = 0.08;
        let s = self.std;
        let t2 = self.demod.as_ref().unwrap().t2;
        let (from, to) = (s.sync_end / 2, s.burst_start - 1);
        let rows: Vec<usize> = (0..field.lines()).filter(|&l| valid[l]).collect();
        if t2 <= 0.0 || rows.len() < 50 {
            return;
        }
        let mean = |n: std::ops::Range<usize>| {
            let count = (rows.len() * n.len()) as f32;
            rows.iter().map(|&l| field.line(l)[n.clone()].iter().sum::<f32>()).sum::<f32>() / count
        };
        let edge: Vec<f32> = (from..to).map(|n| mean(n..n + 1)).collect();
        let (tip, blank) = (mean(from..s.sync_end * 3 / 4), mean(s.burst_start..s.burst_end));
        let fs = nominal_fs(s);
        let fits = |t: f64| {
            let mut y = edge.clone();
            shelf(&mut y, fs, t, t2);
            y.iter().fold(tip, |a, v| a.max(*v)) - blank <= LIMIT * (blank - tip)
        };
        if blank > tip {
            let want = (6..=20).rev().map(|k| t2 * k as f64 / 20.0).find(|t| fits(*t)).unwrap_or(t2 * 0.3);
            self.shelf = if self.shelf > 0.0 { self.shelf + 0.2 * (want - self.shelf) } else { want };
        }
        if self.shelf > 0.0 && self.shelf < 0.99 * t2 {
            shelf(&mut field.data, fs, self.shelf, t2);
        }
    }

    /// 測ったレベルで IRE に直す
    fn level(&mut self, field: &mut Field, valid: &[bool]) {
        let s = self.std;
        let mean = |x: &[f32]| x.iter().sum::<f32>() / x.len() as f32;
        // バーストは整数周期なので平均すると消える
        let porch: Vec<Option<f32>> = (0..field.lines()).map(|l| valid[l].then(|| mean(&field.line(l)[s.burst_start..s.burst_end]))).collect();
        let tips: Vec<f32> = (0..field.lines()).filter(|&l| valid[l]).map(|l| mean(&field.line(l)[s.sync_end / 4..s.sync_end * 3 / 4])).collect();
        let median = |mut v: Vec<f32>| {
            v.sort_by(f32::total_cmp);
            v.get(v.len() / 2).copied()
        };
        let measured = median(tips).zip(median(porch.iter().flatten().copied().collect()));
        if let Some((sync, blank)) = measured.filter(|(a, b)| b - a > 0.3 * (self.tip.blank - self.tip.sync)) {
            self.tip.sync += 0.3 * (sync - self.tip.sync);
            self.tip.blank += 0.3 * (blank - self.tip.blank);
        }
        let (sync, blank) = (self.tip.sync, self.tip.blank);
        let ls = s.line_samples;
        match self.levels {
            Levels::Fixed { lo, hi } => {
                let (k, c) = (0.5 * (hi - lo), 0.5 * (hi + lo));
                field.data.iter_mut().for_each(|v| *v = *v * k + c);
            }
            Levels::Auto => {
                let k = (s.ire.blank - s.ire.sync) / (blank - sync).max(1e-6);
                let near = 0.25 * (blank - sync);
                field.data.par_chunks_mut(ls).enumerate().for_each(|(l, line)| {
                    // 前後 2 ラインと平均したブランキングで直流を合わせる
                    let around = &porch[l.saturating_sub(2)..(l + 3).min(porch.len())];
                    let (n, sum) = around.iter().flatten().filter(|v| (**v - blank).abs() < near).fold((0, 0.0), |a, v| (a.0 + 1, a.1 + v));
                    let zero = if n > 0 { sum / n as f32 } else { blank };
                    line.iter_mut().for_each(|v| *v = (*v - zero) * k + s.ire.blank);
                });
            }
        }
    }

    /// 低域変換の色を副搬送波に戻して、S 映像の C に入れる。戻り値はバーストのそろい具合
    fn color(&mut self, field: &mut Field, at: &[f64], valid: &[bool], position: &(impl Fn(&[f64], usize, f64) -> f64 + Sync)) -> f32 {
        let s = self.std;
        let ls = s.line_samples;
        let rows = field.lines();
        field.set_separate(true);
        let demod = self.demod.as_ref().unwrap();
        let low = demod.chroma.as_ref().unwrap();
        let under = low.carrier;
        let to_low = |pos: f64| (pos - 0.5) * demod.d as f64 / low.d as f64;
        // 記録では局部発振との差をとって低域に移すので、位相の向きが逆になる。共役で元に戻す
        let turn: Vec<C> = (0..ls).map(|n| cis(-TAU * under * n as f64 / nominal_fs(s))).collect();
        let mut z = vec![(0f32, 0f32); rows * ls];
        z.par_chunks_mut(ls).enumerate().for_each(|(l, out)| {
            for (n, o) in out.iter_mut().enumerate() {
                let p = to_low(position(at, l, n as f64));
                let a = (self.low_re.sample(&self.chroma, p), self.low_im.sample(&self.chroma, p));
                *o = conj(mul(a, turn[n]));
            }
        });
        let gate = burst_gate(s);
        let bursts: Vec<C> = (0..rows)
            .map(|l| if valid[l] { sum(z[l * ls + gate.start..l * ls + gate.end].iter().copied()) } else { (0.0, 0.0) })
            .collect();
        let stream = field.stream_line(0);
        // 副搬送波のラインごとの位相の進みは、記録のときの局部発振が打ち消しているので、
        // 残るのは低域の搬送波とトラックごとの回転 (NTSC は ±90°、PAL は片方だけ −90°)。
        // PAL のベータだけは、もう片方のトラックの搬送波が fH/4 高い
        let line = under * ls as f64 / nominal_fs(s);
        let turned = if (680e3..695e3).contains(&under) { -FRAC_PI_2 } else { FRAC_PI_2 };
        let steps = [-TAU * line, -TAU * line + turned];
        let lock = BurstLock::new(s, &bursts, Some(steps), &|l, swing| burst_swing(s, stream + l as u64, swing));
        let mut amps: Vec<f32> = bursts.iter().filter(|b| b.0 != 0.0).map(|b| abs(*b) / gate.len() as f32).collect();
        amps.sort_by(f32::total_cmp);
        let amp = amps.get(amps.len() / 2).copied().unwrap_or(0.0);
        self.burst = if self.burst > 0.0 { self.burst + 0.2 * (amp - self.burst) } else { amp };
        if lock.coherence < 0.5 || self.burst <= 0.0 {
            // バーストがそろわない: 白黒の記録か、方式が違う
            field.chroma.fill(0.0);
            return lock.coherence;
        }
        // NTSC の VHS は、雑音に強くするためバーストだけを 2 倍 (+6 dB) で記録している
        let emphasis = if !s.is_pal() && (620e3..640e3).contains(&under) { 2.0 } else { 1.0 };
        let gain = s.ire.burst * emphasis * low.burst_gain / self.burst;
        let burst_to = (s.burst_end + s.active_start) / 2;
        // 隣のトラックから漏れた色は、位相を戻すと 1 ライン (PAL は 2 ライン) ごとに逆になるので、平均して消す
        let lag = if s.is_pal() { 2 } else { 1 };
        let fix: Vec<C> = (0..rows).map(|l| cis(-lock.phase[l])).collect();
        field.chroma.par_chunks_mut(ls).enumerate().for_each(|(l, out)| {
            let prev = l.checked_sub(lag);
            let base = cis(FRAC_PI_2 * s.line_phase_base_at(stream + l as u64) as f64);
            for (n, o) in out.iter_mut().enumerate() {
                let mut c = mul(z[l * ls + n], fix[l]);
                if let Some(p) = prev {
                    let q = mul(z[p * ls + n], fix[p]);
                    c = (0.5 * (c.0 + q.0), 0.5 * (c.1 + q.1));
                }
                let c = mul(c, base);
                // 受像機は色の大きさをバーストで測るので、バーストは強めた分と測った割合を除いて規格の振幅にする
                let g = if (s.sync_end..burst_to).contains(&n) { gain / (emphasis * low.burst_gain) } else { gain };
                *o = g * [c.0, -c.1, -c.0, c.1][n & 3];
            }
        });
        lock.coherence
    }

}

/// (1 + s·`zero`) / (1 + s·`pole`) を掛ける (時定数は [s])
fn shelf(x: &mut [f32], fs: f64, zero: f64, pole: f64) {
    let k = 2.0 * fs;
    let a0 = 1.0 + k * pole;
    let (b0, b1, a1) = (((1.0 + k * zero) / a0) as f32, ((1.0 - k * zero) / a0) as f32, ((1.0 - k * pole) / a0) as f32);
    let (mut px, mut py) = x.first().map_or((0.0, 0.0), |v| (*v, *v));
    for v in x {
        let y = b0 * *v + b1 * px - a1 * py;
        (px, py) = (*v, y);
        *v = y;
    }
}

/// バーストを測る区間。立ち上がりを避けた中央で、直流が漏れないように副搬送波の整数周期にする
fn burst_gate(s: &Standard) -> std::ops::Range<usize> {
    let n = (s.burst_end - s.burst_start - 8) / 4 * 4;
    let start = (s.burst_start + s.burst_end - n) / 2;
    start..start + n
}

/// 4fsc [Hz] (`Standard::fs` は f32 に丸まっている)
pub fn nominal_fs(s: &Standard) -> f64 {
    match s.kind {
        TvStandard::Ntsc => 4.0 * 315.0e6 / 88.0,
        TvStandard::Pal => 4.0 * 4_433_618.75,
    }
}

/// そのラインのバーストの位相 [rad] (一定のずれは除く)。`swing` は PAL の V の符号の向き
fn burst_reference(s: &Standard, stream: u64, swing: f64) -> f64 {
    FRAC_PI_2 * s.line_phase_base_at(stream) as f64 + burst_swing(s, stream, swing)
}

/// PAL のバーストの ±45° の振れ [rad]
fn burst_swing(s: &Standard, stream: u64, swing: f64) -> f64 {
    if s.is_pal() { swing * if stream & 1 == 0 { 1.0 } else { -1.0 } * FRAC_PI_2 / 2.0 } else { 0.0 }
}

/// バーストの位相を、規格どおりに進む位相と比べたもの
struct BurstLock {
    /// ラインごとの位相のずれ [rad] (前後のラインで平滑したもの)。PAL の振れは含まない
    phase: Vec<f64>,
    /// ラインごとの位相のずれ (平滑する前)。バーストのないラインは None
    raw: Vec<Option<f64>>,
    coherence: f32,
}

impl BurstLock {
    /// `expected` は 1 ラインごとの位相の進みとしてありえる値
    fn new(s: &Standard, bursts: &[C], expected: Option<[f64; 2]>, reference: &impl Fn(usize, f64) -> f64) -> Self {
        // 1 ラインごとの位相の進みがそろうほど 1 に近い。PAL は V の符号の向きを両方試す
        let steps = |bursts: &[C], swing: f64| {
            let u: Vec<C> = bursts.iter().enumerate().map(|(l, b)| mul(unit(*b), cis(-reference(l, swing)))).collect();
            let pairs = u.windows(2).filter(|w| w.iter().all(|c| *c != (0.0, 0.0)));
            let (n, total) = pairs.fold((0, (0.0, 0.0)), |(n, t), w| {
                let d = mul(w[1], conj(w[0]));
                (n + 1, (t.0 + d.0, t.1 + d.1))
            });
            (u, total, abs(total) / n.max(1) as f32)
        };
        // バーストのないライン (PAL の垂直帰線など) は雑音の位相になるので、使わない
        let mut amps: Vec<f32> = bursts.iter().map(|b| abs(*b)).filter(|a| *a > 0.0).collect();
        amps.sort_by(f32::total_cmp);
        let floor = 0.3 * amps.get(amps.len() / 2).copied().unwrap_or(0.0);
        let bursts: Vec<C> = bursts.iter().map(|b| if abs(*b) > floor { *b } else { (0.0, 0.0) }).collect();
        let mut best = steps(&bursts, 1.0);
        if s.is_pal() {
            let other = steps(&bursts, -1.0);
            // V の符号の向きを逆にとると、位相の進みが 180° ずれるだけでどちらもそろうので、進みの近いほうにする
            let expected = expected.unwrap_or([0.0; 2]);
            let miss = |t: C| expected.iter().map(|e| wrap(arg(t) - e).abs()).fold(f64::MAX, f64::min);
            if miss(other.1) < miss(best.1) {
                best = other;
            }
        }
        let (u, total, coherence) = best;
        let step = arg(total);
        let flat: Vec<C> = u.iter().enumerate().map(|(l, c)| mul(*c, cis(-step * l as f64))).collect();
        let mut last = 0.0;
        let phase = (0..flat.len())
            .map(|l| {
                let near = sum(flat[l.saturating_sub(4)..(l + 5).min(flat.len())].iter().copied());
                if abs(near) > 0.5 {
                    last = arg(near);
                }
                last + step * l as f64
            })
            .collect();
        let raw = u.iter().map(|c| (*c != (0.0, 0.0)).then(|| arg(*c))).collect();
        Self { phase, raw, coherence }
    }

    /// 時間軸の細かいずれ [rad]。バーストがライン同期していて、ずれが十分小さいときだけ返す
    fn timing(&self) -> Option<Vec<f64>> {
        let r: Vec<Option<f64>> = self.raw.iter().zip(&self.phase).map(|(r, p)| r.map(|r| wrap(r - p))).collect();
        let n = r.iter().flatten().count();
        let rms = (r.iter().flatten().map(|v| v * v).sum::<f64>() / n.max(1) as f64).sqrt();
        (self.coherence > 0.8 && n > r.len() / 2 && rms < 0.6).then(|| r.into_iter().map(|v| v.unwrap_or(0.0)).collect())
    }
}
