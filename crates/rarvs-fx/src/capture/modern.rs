//! H.264 / VP9 / AV1 風の圧縮 (ビットストリームは作らず、画質への影響だけを再現する)。
//!
//! 同じ 1 つのエンコーダを、コーデックごとの道具立て ([`Profile`]) で動かす:
//!
//! - 四分木のブロック分割。平らな所は大きく、細かい所は小さく、歪みと符号量の兼ね合いで選ぶ
//! - イントラ予測 (方向予測など)。I フレームでも隣の画素から予測した残差だけを符号化する
//! - 1/4 画素の動き補償と、画質を上げて残しておくゴールデンフレームの参照 (VP9 / AV1)
//! - 4〜64 点の可変サイズ変換。予測の残差には DST も使う
//! - ループ内フィルタ ([`super::loopfilter`])
//!
//! 見た目は MPEG-2 と違い、ビットレートが足りないと四角いブロックではなく、塗りつぶしたような
//! ぼけ・ノイズの消失・動きに貼り付いて残る模様・I フレームでの画質の飛びとして現れる。

use super::Plane;
use super::codec::CodecStats;
use super::loopfilter::{Cell, Cells, Deblock, cdef, deblock};
use super::predict::{self, AV1_MODES, Edge, H264_MODES, H264_MODES_16, Intra, Mv, SCRATCH, TAPS_H264, TAPS_VP9, Taps, VP9_MODES, sad};
use super::transform::{Kernel, MAX_TX, forward, inverse, quantize};
use crate::params::{CaptureCodec, CaptureParams};
use rayon::prelude::*;

/// 符号化の単位 (スーパーブロック)。画面はこの倍数に広げておく
pub const SUPERBLOCK: usize = 64;

const STEP_MIN: f32 = 1.0;
const STEP_MAX: f32 = 224.0;

/// コーデックの道具立て
struct Profile {
    codec: CaptureCodec,
    max_block: usize,
    max_tx: usize,
    modes: &'static [Intra],
    taps: &'static Taps,
    /// イントラの残差に DST を使う
    adst: bool,
    deblock: Deblock,
    /// CDEF をかける (AV1)
    cdef: bool,
    /// ゴールデンフレームを更新する間隔 [フレーム] (0 なら使わない)
    golden: u32,
    /// 算術符号の効率 (小さいほど少ない符号量で済む)
    entropy: f32,
}

const H264: Profile = Profile {
    codec: CaptureCodec::H264,
    max_block: 16,
    max_tx: 8,
    modes: &H264_MODES,
    taps: &TAPS_H264,
    adst: false,
    deblock: Deblock::H264,
    cdef: false,
    golden: 0,
    entropy: 1.0,
};

const VP9: Profile = Profile {
    codec: CaptureCodec::Vp9,
    max_block: 64,
    max_tx: 32,
    modes: &VP9_MODES,
    taps: &TAPS_VP9,
    adst: true,
    deblock: Deblock::Vp9,
    cdef: false,
    golden: 12,
    entropy: 0.95,
};

const AV1: Profile = Profile {
    codec: CaptureCodec::Av1,
    max_block: 64,
    max_tx: 64,
    modes: &AV1_MODES,
    taps: &TAPS_VP9,
    adst: true,
    deblock: Deblock::Av1,
    cdef: true,
    golden: 16,
    entropy: 0.85,
};

/// 16×16 ごとの動き探索の結果
#[derive(Default)]
struct MotionField {
    w: usize,
    mv: Vec<Mv>,
}

/// 参照画像 (直前のフレーム、ゴールデンフレーム)
struct Reference<'a> {
    planes: &'a [Plane; 3],
    motion: &'a MotionField,
}

struct Context<'a> {
    profile: &'static Profile,
    src: &'a [Plane; 3],
    /// 符号化済みの部分 (ループフィルタの前)。イントラ予測の元になる
    recon: &'a [Plane; 3],
    cells: &'a Cells,
    refs: Vec<Reference<'a>>,
    step: f32,
    lambda: f32,
    /// 差の絶対値の和で比べるときの、1 bit の重み
    lambda_sad: f32,
    /// 色差平面の縮小率
    fx: usize,
    fy: usize,
    min_block: usize,
    /// タイルの幅 (輝度の画素)
    tile: usize,
}

#[derive(Clone, Copy, Debug)]
enum Mode {
    Intra(Intra),
    Inter { mv: Mv, golden: bool },
}

struct Leaf {
    x: usize,
    y: usize,
    n: usize,
    cell: Cell,
}

/// 動きベクトルの差の符号量のおおよその値 [bit]
fn mv_bits(a: Mv, b: Mv) -> f32 {
    let c = |d: i32| 1.0 + 2.0 * (32 - d.unsigned_abs().leading_zeros()) as f32;
    c(a.x - b.x) + c(a.y - b.y)
}

/// 1 つのスーパーブロックを符号化するときの作業領域
struct Coder<'a> {
    c: &'a Context<'a>,
    /// スーパーブロックの左上 (輝度の画素)
    ox: usize,
    oy: usize,
    /// 左のスーパーブロックが同じタイルにある
    has_left: bool,
    /// 復号した画素。上と左に、隣の画素を 1 行・1 列ぶん持つ
    buf: [Vec<f32>; 3],
    stride: [usize; 3],
    /// 8×8 ごとの動き (上と左に隣の分を 1 つずつ持つ)
    motion: [[Option<(Mv, bool)>; 9]; 9],
    leaves: Vec<Leaf>,
    /// 分割を試す前の復号画素の控え (ブロックの大きさごと)
    saved: [Vec<f32>; 4],
    pred: Vec<f32>,
    trial: Vec<f32>,
    residual: Vec<f32>,
    coef: Vec<f32>,
    tmp: Vec<f32>,
    scratch: Vec<f32>,
}

/// スーパーブロックの符号化結果
struct Block {
    x: usize,
    y: usize,
    buf: [Vec<f32>; 3],
    leaves: Vec<Leaf>,
    bits: f32,
}

impl<'a> Coder<'a> {
    fn new(c: &'a Context<'a>, ox: usize, oy: usize) -> Self {
        // タイルの左端では、左隣の画素も動きも参照できない
        let has_left = !ox.is_multiple_of(c.tile);
        let dims = [(SUPERBLOCK, SUPERBLOCK), (SUPERBLOCK / c.fx, SUPERBLOCK / c.fy), (SUPERBLOCK / c.fx, SUPERBLOCK / c.fy)];
        let buf = std::array::from_fn(|i| {
            let (w, h) = dims[i];
            let p = &c.recon[i];
            let (x0, y0) = if i == 0 { (ox, oy) } else { (ox / c.fx, oy / c.fy) };
            let s = w + 1;
            let mut b = vec![0f32; s * (h + 1)];
            // 画面の外は VP9 と同じ固定値にする
            b[..s].fill(127.0);
            if y0 > 0 {
                b[1..s].copy_from_slice(&p.data[(y0 - 1) * p.w + x0..][..w]);
                if has_left {
                    b[0] = p.data[(y0 - 1) * p.w + x0 - 1];
                }
            }
            for r in 0..h {
                b[(r + 1) * s] = if has_left { p.data[(y0 + r) * p.w + x0 - 1] } else { 129.0 };
            }
            b
        });
        let mut motion = [[None; 9]; 9];
        let look = |x: usize, y: usize| {
            let k = c.cells.data[(y / 4) * c.cells.w + x / 4];
            (!k.intra).then_some((k.mv, k.golden))
        };
        for i in 0..8 {
            if oy > 0 {
                motion[0][i + 1] = look(ox + i * 8, oy - 1);
            }
            if has_left {
                motion[i + 1][0] = look(ox - 1, oy + i * 8);
            }
        }
        let block = || vec![0f32; MAX_TX * MAX_TX];
        Self {
            c,
            ox,
            oy,
            has_left,
            buf,
            stride: [dims[0].0 + 1, dims[1].0 + 1, dims[2].0 + 1],
            motion,
            leaves: Vec::new(),
            saved: Default::default(),
            pred: block(),
            trial: block(),
            residual: block(),
            coef: block(),
            tmp: block(),
            scratch: vec![0f32; SCRATCH],
        }
    }

    fn edge(&self, i: usize, x: usize, y: usize, w: usize, h: usize) -> Edge {
        let (s, b) = (self.stride[i], &self.buf[i]);
        let mut e = Edge { above: [0.0; 65], left: [0.0; 65], has: (self.oy > 0 || y > 0, self.has_left || x > 0) };
        e.above[..=w].copy_from_slice(&b[y * s + x..][..=w]);
        for r in 0..=h {
            e.left[r] = b[(y + r) * s + x];
        }
        e
    }

    /// 平面 `i` の、スーパーブロック内の位置 (x, y) から始まる原画像
    fn source(&self, i: usize, x: usize, y: usize) -> (&'a [f32], usize) {
        let p = &self.c.src[i];
        let (fx, fy) = if i == 0 { (1, 1) } else { (self.c.fx, self.c.fy) };
        (&p.data[(self.oy / fy + y) * p.w + self.ox / fx + x..], p.w)
    }

    /// 予測の方法を、輝度の予測誤差と符号量から選ぶ。戻り値は (モード, その符号量) と、
    /// 予測誤差が「十分合っている」とみなす大きさの何倍か
    fn choose(&mut self, x: usize, y: usize, n: usize) -> ((Mode, f32), f32) {
        let c = self.c;
        let (src, sw) = self.source(0, x, y);
        let mut best = (Mode::Intra(Intra::Dc), 0.0);
        let mut cost = f32::INFINITY;

        let near = [self.motion[y / 8 + 1][x / 8], self.motion[y / 8][x / 8 + 1]];
        // 予測誤差がこれより小さければ、ほかの方法は調べない
        let enough = (n * n) as f32 * (1.0 + 0.2 * c.step);
        for (r, rf) in c.refs.iter().enumerate() {
            let golden = r == 1;
            if cost < enough {
                break;
            }
            // 候補: 動きなし、隣のブロックと同じ動き、範囲内の 16×16 で見つけた動き
            let mut cand = [Mv::default(); 7];
            let mut len = 1;
            let mut push = |v: Mv| {
                if len < cand.len() && !cand[..len].contains(&v) {
                    cand[len] = v;
                    len += 1;
                }
            };
            near.iter().flatten().filter(|m| m.1 == golden).for_each(|m| push(m.0));
            let m = rf.motion;
            for (u, v) in [(0, 0), (1, 1), (1, 0), (0, 1)] {
                let half = n / 2;
                push(m.mv[((self.oy + y + v * half) / 16) * m.w + (self.ox + x + u * half) / 16]);
            }
            for &mv in &cand[..len] {
                let known = near.iter().flatten().any(|m| *m == (mv, golden));
                let bits = if known {
                    0.5
                } else {
                    let base = near.iter().flatten().next().map_or(Mv::default(), |m| m.0);
                    2.0 + mv_bits(mv, base)
                };
                predict::motion_luma(&rf.planes[0], self.ox + x, self.oy + y, mv, c.profile.taps, n, n, &mut self.scratch, &mut self.trial);
                let s = sad(src, sw, &self.trial, n, n, n) + c.lambda_sad * bits;
                if s < cost {
                    cost = s;
                    best = (Mode::Inter { mv, golden }, bits);
                    std::mem::swap(&mut self.pred, &mut self.trial);
                }
            }
        }

        if cost >= enough {
            let modes = if c.profile.codec == CaptureCodec::H264 && n == 16 { &H264_MODES_16[..] } else { c.profile.modes };
            let e = self.edge(0, x, y, n, n);
            // 大きいブロックは間引いて比べる
            let skip = n / 8;
            for (k, &m) in modes.iter().enumerate() {
                // AV1 の細かい角度は、方向のある予測が合っているときだけ試す
                if k >= 11 && matches!(best.0, Mode::Intra(Intra::Dc | Intra::Paeth | Intra::Smooth) | Mode::Inter { .. }) {
                    break;
                }
                predict::intra(m, &e, n, n, skip, &mut self.trial);
                let mut s = 0f32;
                for r in (0..n).step_by(skip) {
                    for k in (0..n).step_by(skip) {
                        s += (src[r * sw + k] - self.trial[r * n + k]).abs();
                    }
                }
                let bits = if m == Intra::Dc { 1.5 } else { 4.0 } + if c.refs.is_empty() { 0.0 } else { 3.0 };
                let s = s * (skip * skip) as f32 + c.lambda_sad * bits;
                if s < cost {
                    cost = s;
                    best = (Mode::Intra(m), bits);
                }
            }
        }
        (best, cost / enough)
    }

    /// 1 つの変換ブロックの残差を符号化し、復号した画素を書く。予測は `self.pred` (幅 `pw`) の (px, py) から。
    /// 戻り値は (二乗誤差, 符号量, 残差があるか)
    #[allow(clippy::too_many_arguments)]
    fn transform(&mut self, i: usize, x: usize, y: usize, px: usize, py: usize, pw: usize, t: usize, k: (Kernel, Kernel)) -> (f32, f32, bool) {
        let c = self.c;
        let (src, sw) = self.source(i, x, y);
        for r in 0..t {
            let (s, p) = (&src[r * sw..][..t], &self.pred[(py + r) * pw + px..][..t]);
            for ((d, s), p) in self.residual[r * t..][..t].iter_mut().zip(s).zip(p) {
                *d = s - p;
            }
        }
        // 絶対値が小さい係数は 0 に寄せる。動き補償の残差はほとんどがノイズなので、より強く寄せる
        let round = if c.refs.is_empty() { 0.33 } else { 0.2 };
        forward(&self.residual, t, k.0, k.1, &mut self.tmp, &mut self.coef);
        let q = quantize(&mut self.coef[..t * t], t, c.step, round, c.lambda, c.profile.entropy);
        if q.any {
            inverse(&self.coef, t, k.0, k.1, &mut self.tmp, &mut self.residual);
        }
        let stride = self.stride[i];
        let mut sse = 0f32;
        for r in 0..t {
            let o = &mut self.buf[i][(y + r + 1) * stride + x + 1..][..t];
            let p = &self.pred[(py + r) * pw + px..][..t];
            let (e, s) = (&self.residual[r * t..][..t], &src[r * sw..][..t]);
            for j in 0..t {
                let v = if q.any { (p[j] + e[j] + 0.5).floor().clamp(0.0, 255.0) } else { p[j] };
                o[j] = v;
                sse += (s[j] - v) * (s[j] - v);
            }
        }
        (sse, q.bits, q.any)
    }

    /// 平面 `i` のブロックを、大きさ `t` の変換に分けて符号化する
    #[allow(clippy::too_many_arguments)]
    fn plane(&mut self, i: usize, x: usize, y: usize, w: usize, h: usize, t: usize, mode: Mode) -> (f32, f32, bool) {
        let c = self.c;
        let h264 = c.profile.codec == CaptureCodec::H264;
        let (mut sse, mut bits, mut any) = (0.0, 0.0, false);
        let mut add = |r: (f32, f32, bool)| {
            sse += r.0;
            bits += r.1;
            any |= r.2;
        };
        match mode {
            Mode::Inter { mv, golden } => {
                if i > 0 {
                    let p = &c.refs[golden as usize].planes[i];
                    let (gx, gy) = (self.ox / c.fx + x, self.oy / c.fy + y);
                    predict::motion_chroma(p, gx, gy, mv, c.fx, c.fy, w, h, &mut self.scratch, &mut self.pred);
                }
                for ty in (0..h).step_by(t) {
                    for tx in (0..w).step_by(t) {
                        add(self.transform(i, x + tx, y + ty, tx, ty, w, t, (Kernel::Dct, Kernel::Dct)));
                    }
                }
            }
            Mode::Intra(mut m) => {
                // H.264 の色差は DC・縦・横・面の 4 つだけ
                if h264 && i > 0 && !H264_MODES_16.contains(&m) {
                    m = Intra::Dc;
                }
                let k = if c.profile.adst && t <= 16 { m.kernels() } else { (Kernel::Dct, Kernel::Dct) };
                // H.264 の 16×16 と色差はブロック全体を一度に予測し、ほかは変換ブロックごとに予測し直す
                let whole = h264 && (w == 16 || i > 0);
                let (uw, uh) = if whole { (w, h) } else { (t, t) };
                for uy in (0..h).step_by(uh) {
                    for ux in (0..w).step_by(uw) {
                        let e = self.edge(i, x + ux, y + uy, uw, uh);
                        predict::intra(m, &e, uw, uh, 1, &mut self.pred);
                        for ty in (0..uh).step_by(t) {
                            for tx in (0..uw).step_by(t) {
                                add(self.transform(i, x + ux + tx, y + uy + ty, tx, ty, uw, t, k));
                            }
                        }
                    }
                }
            }
        }
        (sse, bits, any)
    }

    /// ブロックを分割せずに符号化する。戻り値は (歪み + λ·符号量, 符号量, 残差があるか)
    fn leaf(&mut self, x: usize, y: usize, n: usize, t: usize, (mode, mode_bits): (Mode, f32)) -> (f32, f32, bool) {
        let c = self.c;
        let (mut sse, mut bits, mut any) = self.plane(0, x, y, n, n, t, mode);
        let (cw, ch) = (n / c.fx, n / c.fy);
        let tc = cw.min(ch).min(t.max(4));
        for i in 1..3 {
            let r = self.plane(i, x / c.fx, y / c.fy, cw, ch, tc, mode);
            sse += r.0;
            bits += r.1;
            any |= r.2;
        }
        // 残差がなければフラグ 1 つで済む (スキップ)
        bits = mode_bits + if any { bits } else { 0.2 };
        let (mv, golden, intra) = match mode {
            Mode::Inter { mv, golden } => (mv, golden, false),
            Mode::Intra(_) => (Mv::default(), false, true),
        };
        let cell = Cell { x: (self.ox + x) as u16, y: (self.oy + y) as u16, tx: [t as u8, tc as u8], coded: any, intra, golden, mv };
        self.leaves.push(Leaf { x: self.ox + x, y: self.oy + y, n, cell });
        self.remember(x, y, n, (!intra).then_some((mv, golden)));
        (sse + c.lambda * bits, bits, any)
    }

    fn remember(&mut self, x: usize, y: usize, n: usize, m: Option<(Mv, bool)>) {
        for row in &mut self.motion[y / 8 + 1..][..n / 8] {
            row[x / 8 + 1..][..n / 8].fill(m);
        }
    }

    /// 復号画素を控える (`store`) か、控えから戻す
    fn swap_saved(&mut self, x: usize, y: usize, n: usize, store: bool) {
        let c = self.c;
        let mut saved = std::mem::take(&mut self.saved[n.trailing_zeros() as usize - 3]);
        saved.resize(3 * n * n, 0.0);
        let mut at = 0;
        for i in 0..3 {
            let (fx, fy) = if i == 0 { (1, 1) } else { (c.fx, c.fy) };
            let (w, s) = (n / fx, self.stride[i]);
            for r in 0..n / fy {
                let b = &mut self.buf[i][(y / fy + r + 1) * s + x / fx + 1..][..w];
                let k = &mut saved[at..at + w];
                if store { k.copy_from_slice(b) } else { b.copy_from_slice(k) }
                at += w;
            }
        }
        self.saved[n.trailing_zeros() as usize - 3] = saved;
    }

    /// 四分木の 1 節。分割しない場合とする場合を比べ、良いほうを残す。戻り値は (歪み + λ·符号量, 符号量)
    fn tree(&mut self, x: usize, y: usize, n: usize) -> (f32, f32) {
        let c = self.c;
        if n > c.profile.max_block {
            return self.split(x, y, n, f32::INFINITY);
        }
        let first = self.leaves.len();
        let (choice, misfit) = self.choose(x, y, n);
        // 大きいまま符号化しても合わないことが明らかなら、試さずに分ける
        if (n == 64 && misfit > 1.0) || (n == 32 && misfit > 2.0) {
            return self.split(x, y, n, f32::INFINITY);
        }
        let (mut cost, mut bits, any) = self.leaf(x, y, n, n.min(c.profile.max_tx), choice);
        cost += c.lambda;
        bits += 1.0;
        // 残差なしで、量子化の誤差と同じくらい合っていれば、分けても得はない
        let good = (n * n) as f32 * c.step * c.step * 0.083;
        if !any && (cost < good || n == 8) {
            return (cost, bits);
        }
        let mut kept = self.leaves.split_off(first);
        self.swap_saved(x, y, n, true);
        let other = if n > c.min_block {
            self.split(x, y, n, cost)
        } else if n == 8 {
            // 最小のブロックは、変換だけを 4×4 に分ける
            if let Mode::Inter { mv, golden } = choice.0 {
                // 色差の予測で上書きされた輝度の予測を作り直す
                let rf = &c.refs[golden as usize].planes[0];
                predict::motion_luma(rf, self.ox + x, self.oy + y, mv, c.profile.taps, n, n, &mut self.scratch, &mut self.pred);
            }
            let r = self.leaf(x, y, n, 4, choice);
            (r.0 + 2.0 * c.lambda, r.1 + 2.0)
        } else {
            (f32::INFINITY, 0.0)
        };
        if other.0 < cost {
            return other;
        }
        self.leaves.truncate(first);
        let k = &kept[0].cell;
        self.remember(x, y, n, (!k.intra).then_some((k.mv, k.golden)));
        self.leaves.append(&mut kept);
        self.swap_saved(x, y, n, false);
        (cost, bits)
    }

    /// 4 つに分けて符号化する。途中で `limit` を超えたら打ち切る
    fn split(&mut self, x: usize, y: usize, n: usize, limit: f32) -> (f32, f32) {
        let h = n / 2;
        let (mut cost, mut bits) = (self.c.lambda, 1.0);
        for (u, v) in [(0, 0), (h, 0), (0, h), (h, h)] {
            let r = self.tree(x + u, y + v, h);
            cost += r.0;
            bits += r.1;
            if cost >= limit {
                return (f32::INFINITY, 0.0);
            }
        }
        (cost, bits)
    }
}

/// 16×16 ごとの動き探索 (整数画素の対数探索 → 1/2 → 1/4 画素)。`prev` は前のフレームの結果
fn search(cur: &Plane, rf: &Plane, taps: &Taps, range: i32, lambda: f32, prev: &MotionField, still: f32) -> MotionField {
    let (bw, bh) = (cur.w / 16, cur.h / 16);
    let mut mv = vec![Mv::default(); bw * bh];
    if range > 0 {
        mv.par_chunks_mut(bw).enumerate().for_each(|(by, row)| {
            let mut scratch = vec![0f32; SCRATCH];
            let mut pred = [0f32; 256];
            let mut left = Mv::default();
            for (bx, out) in row.iter_mut().enumerate() {
                let (x, y) = (bx * 16, by * 16);
                let src = &cur.data[y * cur.w + x..];
                let mut cost = |v: Mv| {
                    let (rx, ry) = (x as i32 + (v.x >> 2), y as i32 + (v.y >> 2));
                    let whole = v.x & 3 == 0 && v.y & 3 == 0;
                    let inside = rx >= 0 && ry >= 0 && rx as usize + 16 <= rf.w && ry as usize + 16 <= rf.h;
                    let s = if whole && inside {
                        sad(src, cur.w, &rf.data[ry as usize * rf.w + rx as usize..], rf.w, 16, 16)
                    } else {
                        predict::motion_luma(rf, x, y, v, taps, 16, 16, &mut scratch, &mut pred);
                        sad(src, cur.w, &pred, 16, 16, 16)
                    };
                    s + lambda * if v == left || v == Mv::default() { 0.5 } else { 2.0 + mv_bits(v, left) }
                };
                let mut best = Mv::default();
                let mut s = cost(best);
                // ほとんど動いていないブロックは探さない
                if s > still {
                    let old = prev.mv.get(by * bw + bx).copied().unwrap_or_default();
                    let mut attempt = |v: Mv, best: &mut Mv, s: &mut f32| {
                        if v.x.abs().max(v.y.abs()) <= range * 4 {
                            let t = cost(v);
                            if t < *s {
                                (*s, *best) = (t, v);
                            }
                        }
                    };
                    for v in [left, old] {
                        // 整数画素に丸めて出発点にする
                        attempt(Mv { x: (v.x + 2) & !3, y: (v.y + 2) & !3 }, &mut best, &mut s);
                    }
                    let mut d = (((range + 1) / 2).max(1) as u32).next_power_of_two() as i32 * 4;
                    while d >= 1 {
                        let o = best;
                        // 1 画素より細かい所は上下左右だけを調べる
                        let around = [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1)];
                        for (dx, dy) in &around[..if d < 4 { 4 } else { 8 }] {
                            attempt(Mv { x: o.x + dx * d, y: o.y + dy * d }, &mut best, &mut s);
                        }
                        d /= 2;
                    }
                }
                *out = best;
                left = best;
            }
        });
    }
    MotionField { w: bw, mv }
}

#[derive(Default)]
pub struct Modern {
    codec: Option<CaptureCodec>,
    last: Option<[Plane; 3]>,
    golden: Option<[Plane; 3]>,
    motion: [MotionField; 2],
    cells: Cells,
    tmp: Plane,
    gop_pos: u32,
    /// P フレームの量子化ステップ (0 なら未設定)
    step: f32,
    /// 目標より多く使った符号量 [bit]。以後の P フレームで少しずつ返す
    debt: f32,
    pub stats: CodecStats,
}

impl Modern {
    pub fn reset(&mut self) {
        if self.codec.is_some() {
            *self = Self::default();
        }
    }

    /// `fx`, `fy` は色差平面の縮小率。画面の大きさは [`SUPERBLOCK`] の倍数であること
    pub fn encode(&mut self, planes: &mut [Plane; 3], p: &CaptureParams, frame_rate: f32, fx: usize, fy: usize) {
        let profile: &'static Profile = match p.codec_type {
            CaptureCodec::Vp9 => &VP9,
            CaptureCodec::Av1 => &AV1,
            _ => &H264,
        };
        let same = self.last.as_ref().is_some_and(|r| (0..3).all(|i| (r[i].w, r[i].h) == (planes[i].w, planes[i].h)));
        if !same || self.codec != Some(profile.codec) {
            *self = Self { codec: Some(profile.codec), ..Self::default() };
        }
        let target = p.bitrate_kbps.max(50.0) * 1000.0 / frame_rate;
        if self.step == 0.0 {
            // 画素あたりの符号量から決めた出発点
            let bpp = target / (planes[0].w * planes[0].h) as f32;
            self.step = (2.2 / bpp.powf(0.75)).clamp(STEP_MIN, STEP_MAX);
        }
        if self.gop_pos >= p.gop.max(1) {
            self.gop_pos = 0;
        }
        let key = self.gop_pos == 0;
        // 後のフレームが参照し続けるフレームほど、細かく量子化する
        let refresh = profile.golden > 0 && self.gop_pos.is_multiple_of(profile.golden);
        let boost = if p.gop <= 1 {
            1.0
        } else if key {
            0.7
        } else if refresh {
            0.8
        } else {
            1.0
        };
        let step = (self.step * boost).clamp(STEP_MIN, STEP_MAX);
        let lambda = 0.136 * step * step;
        let lambda_sad = lambda.sqrt();

        let (w, h) = (planes[0].w, planes[0].h);
        let refs: Vec<&[Plane; 3]> = if key { vec![] } else { self.last.iter().chain(&self.golden).collect() };
        let range = p.motion_search.min(32) as i32;
        for (r, m) in refs.iter().zip(&mut self.motion) {
            *m = search(&planes[0], &r[0], profile.taps, range, lambda_sad, m, 256.0 * (1.0 + 0.1 * step));
        }

        let mut recon: [Plane; 3] = std::array::from_fn(|i| Plane { w: planes[i].w, h: planes[i].h, data: vec![0.0; planes[i].data.len()] });
        self.cells.w = w / 4;
        self.cells.data.clear();
        self.cells.data.resize(w / 4 * (h / 4), Cell::default());

        // 横に独立したタイルに分ける (タイルの幅は VP9 / AV1 と同じく 256 画素以上)。
        // タイルの中では、上・左・左上が済んだスーパーブロックから、斜めに並んだ組ごとに並列に進める
        let tiles = 1 << (w / 256).max(1).ilog2();
        let sw = (w / SUPERBLOCK).div_ceil(tiles);
        let sh = h / SUPERBLOCK;
        let mut bits = 400f32;
        for d in 0..sw + sh - 1 {
            let done: Vec<Block> = {
                let ctx = Context {
                    profile,
                    src: planes,
                    recon: &recon,
                    cells: &self.cells,
                    refs: refs.iter().zip(&self.motion).map(|(planes, motion)| Reference { planes, motion }).collect(),
                    step,
                    lambda,
                    lambda_sad,
                    fx,
                    fy,
                    // 4:1:1 の色差は 8×8 だと幅が 2 画素になってしまう
                    min_block: if fx == 4 { 16 } else { 8 },
                    tile: sw * SUPERBLOCK,
                };
                let ready: Vec<(usize, usize)> = (d.saturating_sub(sw - 1)..sh.min(d + 1))
                    .flat_map(|sy| (0..tiles).map(move |t| ((t * sw + d - sy) * SUPERBLOCK, sy * SUPERBLOCK)))
                    .filter(|b| b.0 < w)
                    .collect();
                ready
                    .into_par_iter()
                    .map(|(x, y)| {
                        let mut coder = Coder::new(&ctx, x, y);
                        let (_, bits) = coder.tree(0, 0, SUPERBLOCK);
                        Block { x, y, buf: coder.buf, leaves: coder.leaves, bits }
                    })
                    .collect()
            };
            for b in &done {
                bits += b.bits;
                for i in 0..3 {
                    let (gx, gy) = if i == 0 { (1, 1) } else { (fx, fy) };
                    let (bw, bh) = (SUPERBLOCK / gx, SUPERBLOCK / gy);
                    for r in 0..bh {
                        let o = (b.y / gy + r) * recon[i].w + b.x / gx;
                        recon[i].data[o..o + bw].copy_from_slice(&b.buf[i][(r + 1) * (bw + 1) + 1..][..bw]);
                    }
                }
                for l in &b.leaves {
                    for r in 0..l.n / 4 {
                        self.cells.data[(l.y / 4 + r) * (w / 4) + l.x / 4..][..l.n / 4].fill(l.cell);
                    }
                }
            }
        }

        for (i, r) in recon.iter_mut().enumerate() {
            let (gx, gy) = if i == 0 { (1, 1) } else { (fx, fy) };
            deblock(r, &mut self.tmp, &self.cells, step, profile.deblock, i > 0, gx, gy);
        }
        if profile.cdef {
            cdef(&mut recon[0], &mut self.tmp, &self.cells, step);
        }

        for (o, r) in planes.iter_mut().zip(&recon) {
            o.data.copy_from_slice(&r.data);
        }
        if refresh {
            self.golden = Some(recon.clone());
        }
        self.last = Some(recon);
        self.rate_control(bits, target, boost == 1.0, p);
        self.gop_pos += 1;
        self.stats = CodecStats { bits: bits as u64, q: step, intra_frame: key };
    }

    fn rate_control(&mut self, bits: f32, target: f32, plain: bool, p: &CaptureParams) {
        self.debt = (self.debt + bits - target).clamp(-15.0 * target, 60.0 * target);
        if plain {
            // I フレームなどで使いすぎた分を、30 フレームほどかけて返す
            let goal = (target - self.debt / 30.0).clamp(0.25 * target, 1.5 * target);
            let k = 0.05 + 0.35 * p.rate_control.clamp(0.0, 1.0);
            let f = (bits / goal).max(1e-3).powf(k).clamp(0.7, 1.4);
            self.step = (self.step * f).clamp(STEP_MIN, STEP_MAX);
        }
    }
}
