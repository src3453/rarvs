//! 画像・TCI 信号の型と、エンコーダ・デコーダが共有する部品 (色変換・再標本化・エンファシス)。

use crate::format::*;

/// R'G'B' (0..1, ガンマ補正済み) の画像。行優先
#[derive(Clone, Debug)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub data: Vec<[f32; 3]>,
}

impl Picture {
    pub fn filled(width: usize, height: usize, rgb: [f32; 3]) -> Self {
        Self { width, height, data: vec![rgb; width * height] }
    }

    pub fn from_fn(width: usize, height: usize, mut f: impl FnMut(usize, usize) -> [f32; 3]) -> Self {
        let mut data = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                data.push(f(x, y));
            }
        }
        Self { width, height, data }
    }
}

/// 1 フィールドぶんの TCI 信号 (2 トラック)。各トラックは [`CHANNEL_LINES`] × [`TCI_LINE_SAMPLES`] の [%]
#[derive(Clone, Debug)]
pub struct TciField {
    /// 0 = 第 1 フィールド (フレームの偶数行 0, 2, 4, …), 1 = 第 2 フィールド
    pub parity: u8,
    /// [`Track::Sub`], [`Track::Main`] の順
    pub tracks: [Vec<f32>; 2],
    /// 再生側のエンベロープ検出: トラックごと・ラインごとに RF が落ちた区間 [開始, 終了) [サンプル]。記録側では空
    pub dropouts: [Vec<Vec<(usize, usize)>>; 2],
}

impl TciField {
    /// [`Self::blank`] と同じ状態に戻す (バッファは使い回す)。信号は 0 で埋める
    pub fn reset(&mut self, parity: u8) {
        self.parity = parity;
        let n = CHANNEL_LINES * TCI_LINE_SAMPLES;
        for t in self.tracks.iter_mut() {
            t.clear();
            t.resize(n, 0.0);
        }
        for d in self.dropouts.iter_mut() {
            d.resize(CHANNEL_LINES, Vec::new());
            d.iter_mut().for_each(Vec::clear);
        }
    }

    pub fn blank(parity: u8) -> Self {
        let n = CHANNEL_LINES * TCI_LINE_SAMPLES;
        Self {
            parity,
            tracks: [vec![0.0; n], vec![0.0; n]],
            dropouts: [vec![Vec::new(); CHANNEL_LINES], vec![Vec::new(); CHANNEL_LINES]],
        }
    }

    pub fn line(&self, track: Track, line: usize) -> &[f32] {
        &self.tracks[track as usize][line * TCI_LINE_SAMPLES..(line + 1) * TCI_LINE_SAMPLES]
    }

    pub fn line_mut(&mut self, track: Track, line: usize) -> &mut [f32] {
        &mut self.tracks[track as usize][line * TCI_LINE_SAMPLES..(line + 1) * TCI_LINE_SAMPLES]
    }
}

// --- 色変換 (1125/60 系: SMPTE 240M の係数) ---

const KR: f32 = 0.212;
const KB: f32 = 0.087;
const KG: f32 = 1.0 - KR - KB;

/// R'G'B' → Y', Pb, Pr
pub fn rgb_to_ypbpr([r, g, b]: [f32; 3]) -> [f32; 3] {
    let y = KR * r + KG * g + KB * b;
    [y, (b - y) / (2.0 * (1.0 - KB)), (r - y) / (2.0 * (1.0 - KR))]
}

/// Y', Pb, Pr → R'G'B'
pub fn ypbpr_to_rgb([y, pb, pr]: [f32; 3]) -> [f32; 3] {
    let b = y + 2.0 * (1.0 - KB) * pb;
    let r = y + 2.0 * (1.0 - KR) * pr;
    let g = (y - KR * r - KB * b) / KG;
    [r, g, b]
}

// --- 再標本化 (規格に記述なし。Lanczos-3、縮小時はカーネルを広げて折り返しを防ぐ) ---

fn lanczos(x: f32) -> f32 {
    const A: f32 = 3.0;
    let x = x.abs();
    if x < 1e-6 {
        1.0
    } else if x >= A {
        0.0
    } else {
        let px = std::f32::consts::PI * x;
        A * px.sin() * (px / A).sin() / (px * px)
    }
}

/// 1 次元の再標本化の重み (出力ごとに開始位置と重み列)
pub struct Resampler {
    taps: Vec<(usize, Vec<f32>)>,
}

impl Resampler {
    /// 画素の中心どうしを合わせて `src` 個 → `dst` 個
    pub fn new(src: usize, dst: usize) -> Self {
        let scale = dst as f32 / src as f32;
        let stretch = (1.0 / scale).max(1.0);
        let support = 3.0 * stretch;
        let taps = (0..dst)
            .map(|j| {
                let c = (j as f32 + 0.5) / scale - 0.5;
                let lo = (c - support).ceil().max(0.0) as usize;
                let hi = ((c + support).floor() as usize).min(src - 1);
                let mut w: Vec<f32> = (lo..=hi).map(|i| lanczos((i as f32 - c) / stretch)).collect();
                let s: f32 = w.iter().sum();
                w.iter_mut().for_each(|v| *v /= s);
                (lo, w)
            })
            .collect();
        Self { taps }
    }

    pub fn len(&self) -> usize {
        self.taps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.taps.is_empty()
    }

    /// `src` を `stride` おきに読む
    pub fn apply(&self, src: &[f32], stride: usize, dst: &mut [f32]) {
        for (o, (lo, w)) in dst.iter_mut().zip(&self.taps) {
            *o = w.iter().enumerate().map(|(k, w)| w * src[(lo + k) * stride]).sum();
        }
    }
}

/// 平面 (w × h) を (dw × dh) に縦横分離で再標本化する。大きさが同じ向きは素通しにする
pub fn resample_plane(src: &[f32], w: usize, h: usize, dw: usize, dh: usize) -> Vec<f32> {
    let (mut tmp, mut out) = (Vec::new(), Vec::new());
    resample_plane_into(src, w, h, dw, dh, &mut tmp, &mut out);
    out
}

/// [`resample_plane`] と同じ。中間 `tmp` と出力 `out` のバッファを使い回す
pub fn resample_plane_into(src: &[f32], w: usize, h: usize, dw: usize, dh: usize, tmp: &mut Vec<f32>, out: &mut Vec<f32>) {
    use rayon::prelude::*;
    // 縦を素通しにするときは横の結果を直接 out に書く
    let horiz = if h == dh { &mut *out } else { &mut *tmp };
    horiz.resize(dw * h, 0.0);
    if w == dw {
        horiz.copy_from_slice(&src[..w * h]);
    } else {
        let rx = Resampler::new(w, dw);
        horiz.par_chunks_mut(dw).zip(src.par_chunks(w)).for_each(|(d, s)| rx.apply(s, 1, d));
    }
    if h == dh {
        return;
    }
    // 縦は出力の行ごとに、入力の行を重み付きで足し込む (列を跨いで読まないのでキャッシュに優しい)
    let ry = Resampler::new(h, dh);
    out.resize(dw * dh, 0.0);
    let tmp = &*tmp;
    out.par_chunks_mut(dw).zip(ry.taps.par_iter()).for_each(|(o, (lo, ws))| {
        o.fill(0.0);
        for (k, wk) in ws.iter().enumerate() {
            let s = &tmp[(lo + k) * dw..(lo + k + 1) * dw];
            for (o, v) in o.iter_mut().zip(s) {
                *o += wk * v;
            }
        }
    });
}

// --- 水平エンファシス: H(s) = (1 + sT) / (1 + sT/X)。高域を X 倍に持ち上げる (形は仮定、T と X は論文) ---

/// 1 次の IIR (双一次変換)
#[derive(Clone, Copy)]
pub struct FirstOrder {
    b0: f32,
    b1: f32,
    a1: f32,
}

impl FirstOrder {
    /// (1 + s τ_zero) / (1 + s τ_pole)
    pub fn new(tau_zero: f32, tau_pole: f32, fs: f32) -> Self {
        let k = 2.0 * fs;
        let a0 = 1.0 + k * tau_pole;
        Self { b0: (1.0 + k * tau_zero) / a0, b1: (1.0 - k * tau_zero) / a0, a1: (1.0 - k * tau_pole) / a0 }
    }

    pub fn pre_emphasis(fs: f32) -> Self {
        Self::new(H_EMPH_T, H_EMPH_T / H_EMPH_X, fs)
    }

    pub fn de_emphasis(fs: f32) -> Self {
        Self::new(H_EMPH_T / H_EMPH_X, H_EMPH_T, fs)
    }

    /// その場で掛ける。直流利得は 1 なので、先頭の値で定常状態から始める
    pub fn run(&self, buf: &mut [f32]) {
        let Some(&x0) = buf.first() else { return };
        let (mut x1, mut y1) = (x0, x0);
        for v in buf.iter_mut() {
            let x = *v;
            let y = self.b0 * x + self.b1 * x1 - self.a1 * y1;
            x1 = x;
            y1 = y;
            *v = y;
        }
    }
}

// --- テンポラル・エンファシス (論文 §3-3(1)) ---
//
// 記録時に逆残像を足し、再生時のフレーム巡回型 NR (y = e − k (e − y_prev)) で打ち消す。
// 論文は方式と効果 (5 dB) だけを示す。ここでは差分を ±limit に制限する (動きの大きい部分は素通し) 形にする。
// 制限つきでも、雑音がなければ記録と再生でちょうど打ち消し合う:
//   記録 e = x + a·clip(x − x_prev, L)            (a = k / (1 − k))
//   再生 y = e − k·clip(e − y_prev, (1 + a) L)
// 静止部の雑音の電力は (1 − k) / (1 + k) 倍。k = 0.52 で約 −5 dB

#[derive(Clone, Copy, Debug)]
pub struct TemporalEmphasis {
    pub enabled: bool,
    /// 再生側の巡回係数
    pub k: f32,
    /// 補正する差分の上限 [%]
    pub limit: f32,
}

impl Default for TemporalEmphasis {
    fn default() -> Self {
        Self { enabled: true, k: 0.52, limit: 8.0 }
    }
}

impl TemporalEmphasis {
    fn a(&self) -> f32 {
        self.k / (1.0 - self.k)
    }

    pub fn pre(&self, x: f32, x_prev: f32) -> f32 {
        x + self.a() * (x - x_prev).clamp(-self.limit, self.limit)
    }

    pub fn de(&self, e: f32, y_prev: f32) -> f32 {
        let l = (1.0 + self.a()) * self.limit;
        e - self.k * (e - y_prev).clamp(-l, l)
    }
}

/// テンポラル・エンファシスを掛ける区間 (色差と輝度)
pub fn active_ranges() -> [std::ops::Range<usize>; 2] {
    [C_START..C_START + C_SAMPLES, Y_START..Y_START + Y_SAMPLES]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_roundtrip() {
        for rgb in [[1.0, 0.0, 0.0], [0.2, 0.7, 0.4], [1.0, 1.0, 1.0]] {
            let back = ypbpr_to_rgb(rgb_to_ypbpr(rgb));
            for i in 0..3 {
                assert!((back[i] - rgb[i]).abs() < 1e-5);
            }
        }
        let [y, pb, pr] = rgb_to_ypbpr([1.0, 1.0, 1.0]);
        assert!((y - 1.0).abs() < 1e-6 && pb.abs() < 1e-6 && pr.abs() < 1e-6);
    }

    #[test]
    fn emphasis_inverts() {
        let fs = TCI_CLOCK_HZ;
        let src: Vec<f32> = (0..1092).map(|i| if (300..700).contains(&i) { 100.0 } else { 0.0 }).collect();
        let mut buf = src.clone();
        FirstOrder::pre_emphasis(fs).run(&mut buf);
        let peak = buf.iter().cloned().fold(0.0, f32::max);
        assert!(peak > 200.0, "edge overshoot {peak}");
        FirstOrder::de_emphasis(fs).run(&mut buf);
        for (a, b) in src.iter().zip(&buf) {
            assert!((a - b).abs() < 1e-3);
        }
    }

    #[test]
    fn temporal_emphasis_inverts() {
        let t = TemporalEmphasis::default();
        let seq = [10.0, 12.0, 50.0, 49.0, 49.0, 5.0];
        let (mut xp, mut yp) = (seq[0], seq[0]);
        for &x in &seq {
            let e = t.pre(x, xp);
            let y = t.de(e, yp);
            assert!((y - x).abs() < 1e-4, "{x} -> {y}");
            xp = x;
            yp = y;
        }
    }
}
