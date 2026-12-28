//! 復号画像にかけるフィルタ。次のフレームの参照にも使われる (ループ内フィルタ)。
//!
//! - デブロッキング: 変換ブロックの境界をならす。変換が大きく平らな所ほど広くぼかす
//! - CDEF (AV1): 8×8 ごとに輪郭の向きを求め、その向きに沿ってリンギングを消す

use super::Plane;
use super::predict::Mv;
use rayon::prelude::*;

/// 4×4 画素ごとの符号化情報
#[derive(Clone, Copy, Debug, Default)]
pub struct Cell {
    /// 属するブロックの左上 (輝度の画素)
    pub x: u16,
    pub y: u16,
    /// 変換の大きさ (輝度, 色差)
    pub tx: [u8; 2],
    /// 残差がある
    pub coded: bool,
    pub intra: bool,
    pub golden: bool,
    pub mv: Mv,
}

/// 4×4 ごとの情報の並び
#[derive(Default)]
pub struct Cells {
    pub w: usize,
    pub data: Vec<Cell>,
}

/// デブロッキングの方式
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deblock {
    H264,
    Vp9,
    Av1,
}

impl Deblock {
    /// 平らな所でならす画素数 (境界の片側)
    fn reach(self, tx: usize, chroma: bool) -> usize {
        match (self, tx) {
            (Deblock::H264, _) => 3,
            (_, ..=4) => 1,
            (Deblock::Av1, _) if chroma => 2,
            (_, 8) => 3,
            (Deblock::Vp9, _) => 7,
            (Deblock::Av1, _) => 6,
        }
    }
}

/// 境界 `x` の左右を 1 行ぶんならす
fn filter_edge(row: &mut [f32], x: usize, step: f32, kind: Deblock, reach: usize, intra: bool) {
    let (p0, p1, q0, q1) = (row[x - 1], row[x - 2], row[x], row[x + 1]);
    let (edge, inner) = if kind == Deblock::H264 {
        ((1.25 * step).min(255.0), (0.36 * step).min(18.0))
    } else {
        // 段差が量子化で生じる大きさを超えていれば、本物の輪郭とみなして触らない
        ((1.1 * step + 2.0).min(96.0), (0.6 * step + 2.0).min(63.0))
    };
    if (p0 - q0).abs() > edge || (p1 - p0).abs() > inner || (q1 - q0).abs() > inner {
        return;
    }
    let flat = |limit: f32| (2..=reach).all(|i| (row[x - 1 - i] - p0).abs() <= limit && (row[x + i] - q0).abs() <= limit);
    let wide = match kind {
        Deblock::H264 => intra && (p0 - q0).abs() < 0.25 * edge + 2.0 && flat(inner),
        _ => reach > 1 && flat(1.0) && (p1 - p0).abs() <= 1.0 && (q1 - q0).abs() <= 1.0,
    };
    if wide {
        // 端の画素を延長した 2·reach + 1 点の平均 (中央は 2 倍の重み)
        let n = 2 * reach + 2;
        let mut s = [0f32; 16];
        s[..n].copy_from_slice(&row[x - reach - 1..x + reach + 1]);
        let r = reach as isize;
        for i in 1..=2 * reach {
            let sum: f32 = (-r..=r).map(|d| s[(i as isize + d).clamp(0, n as isize - 1) as usize]).sum();
            row[x - reach - 1 + i] = ((sum + s[i]) / n as f32).round();
        }
    } else {
        let tc = 1.0 + 0.12 * step;
        let d = (((q0 - p0) * 4.0 + (p1 - q1)) / 8.0).clamp(-tc, tc).round();
        row[x - 1] = (p0 + d).clamp(0.0, 255.0);
        row[x] = (q0 - d).clamp(0.0, 255.0);
    }
}

/// 縦の境界をならす。`cell(x, y)` は画素を含むセル、`origin` はそのブロックの左端
fn pass(p: &mut Plane, step: f32, kind: Deblock, chroma: bool, info: impl Fn(usize, usize) -> (Cell, usize) + Sync) {
    let w = p.w;
    p.data.par_chunks_mut(w).with_min_len(16).enumerate().for_each(|(y, row)| {
        for x in (4..w).step_by(4) {
            let (q, origin) = info(x, y);
            let tq = q.tx[chroma as usize] as usize;
            if (x - origin) % tq != 0 {
                continue;
            }
            let (l, _) = info(x - 1, y);
            let same = !q.coded && !l.coded && !q.intra && !l.intra && q.mv == l.mv && q.golden == l.golden;
            if same {
                continue;
            }
            let tx = tq.min(l.tx[chroma as usize] as usize);
            filter_edge(row, x, step, kind, kind.reach(tx, chroma), q.intra || l.intra);
        }
    });
}

fn transpose(src: &Plane, dst: &mut Plane) {
    let (w, h) = (src.w, src.h);
    dst.resize(h, w);
    dst.data.par_chunks_mut(8 * h).enumerate().for_each(|(b, rows)| {
        for y in 0..h {
            let s = &src.data[y * w..][..w];
            for (i, row) in rows.chunks_exact_mut(h).enumerate() {
                row[y] = s[b * 8 + i];
            }
        }
    });
}

/// 1 平面のデブロッキング。`fx`, `fy` は色差平面の縮小率 (輝度は 1)
#[allow(clippy::too_many_arguments)]
pub fn deblock(p: &mut Plane, tmp: &mut Plane, cells: &Cells, step: f32, kind: Deblock, chroma: bool, fx: usize, fy: usize) {
    pass(p, step, kind, chroma, |x, y| {
        let c = cells.data[(y * fy / 4) * cells.w + x * fx / 4];
        (c, c.x as usize / fx)
    });
    transpose(p, tmp);
    pass(tmp, step, kind, chroma, |y, x| {
        let c = cells.data[(y * fy / 4) * cells.w + x * fx / 4];
        (c, c.y as usize / fy)
    });
    transpose(tmp, p);
}

/// CDEF の 8 方向 (縦, 横) の 1 つ目と 2 つ目の画素
const DIRECTIONS: [[(isize, isize); 2]; 8] = [
    [(-1, 1), (-2, 2)],
    [(0, 1), (-1, 2)],
    [(0, 1), (0, 2)],
    [(0, 1), (1, 2)],
    [(1, 1), (2, 2)],
    [(1, 0), (2, 1)],
    [(1, 0), (2, 0)],
    [(1, 0), (2, -1)],
];

/// 8×8 の中で輪郭が最も揃う方向と、その強さ (揃っていなければ 0 に近い)
fn direction(src: &Plane, x0: usize, y0: usize) -> (usize, f32) {
    let mut sum = [[0f32; 15]; 8];
    let mut cnt = [[0f32; 15]; 8];
    for i in 0..8 {
        let row = &src.data[(y0 + i) * src.w + x0..][..8];
        for (j, &v) in row.iter().enumerate() {
            let v = v - 128.0;
            let lines = [i + j, i + j / 2, i, 3 + i - j / 2, 7 + i - j, 3 + j - i / 2, j, i / 2 + j];
            for (d, &l) in lines.iter().enumerate() {
                sum[d][l] += v;
                cnt[d][l] += 1.0;
            }
        }
    }
    let score: [f32; 8] = std::array::from_fn(|d| {
        sum[d].iter().zip(&cnt[d]).map(|(s, n)| if *n > 0.0 { s * s / n } else { 0.0 }).sum()
    });
    let best = (0..8).max_by(|&a, &b| score[a].total_cmp(&score[b])).unwrap();
    (best, (score[best] - score[(best + 4) % 8]) / 64.0)
}

/// 差が大きい画素ほど効かなくする (輪郭をまたいでぼかさない)
#[inline(always)]
fn constrain(d: f32, strength: f32, damping: f32) -> f32 {
    let a = d.abs();
    a.min((strength - a / damping).max(0.0)).copysign(d)
}

/// 輝度の CDEF。残差のないブロックはそのまま残す
pub fn cdef(p: &mut Plane, tmp: &mut Plane, cells: &Cells, step: f32) {
    let primary = (0.14 * step).min(15.0);
    let secondary = (0.05 * step).min(4.0);
    if primary < 0.5 {
        return;
    }
    tmp.resize(p.w, p.h);
    tmp.data.copy_from_slice(&p.data);
    let src = &*tmp;
    let w = p.w;
    p.data.par_chunks_mut(8 * w).enumerate().for_each(|(by, rows)| {
        for bx in 0..w / 8 {
            let c = by * 2 * cells.w + bx * 2;
            if ![c, c + 1, c + cells.w, c + cells.w + 1].iter().any(|&i| cells.data[i].coded) {
                continue;
            }
            let (x0, y0) = (bx * 8, by * 8);
            let (dir, strength) = direction(src, x0, y0);
            // 向きがはっきりしない所では主方向のフィルタを弱める
            let pri = primary * (strength / 40.0).clamp(0.0, 1.0);
            let taps = [(dir, pri, 8.0, [4.0, 2.0]), ((dir + 2) % 8, secondary, 8.0, [2.0, 1.0]), ((dir + 6) % 8, secondary, 8.0, [2.0, 1.0])];
            for y in 0..8 {
                for x in 0..8 {
                    let v = src.data[(y0 + y) * w + x0 + x];
                    let (mut s, mut lo, mut hi) = (0f32, v, v);
                    for &(d, st, damp, weights) in &taps {
                        for (k, &f) in weights.iter().enumerate() {
                            let (dy, dx) = DIRECTIONS[d][k];
                            for g in [1, -1] {
                                let o = src.at_clamped((x0 + x) as isize + g * dx, (y0 + y) as isize + g * dy);
                                s += f * constrain(o - v, st, damp);
                                (lo, hi) = (lo.min(o), hi.max(o));
                            }
                        }
                    }
                    rows[y * w + x0 + x] = (v + s / 16.0).round().clamp(lo, hi);
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(w: usize, h: usize, tx: u8) -> Cells {
        let data = (0..w * h / 16)
            .map(|i| {
                let (x, y) = ((i % (w / 4)) * 4, i / (w / 4) * 4);
                let t = tx as usize;
                Cell { x: (x / t * t) as u16, y: (y / t * t) as u16, tx: [tx, tx], coded: true, ..Default::default() }
            })
            .collect();
        Cells { w: w / 4, data }
    }

    /// 小さい段差はなだらかになり、大きい段差 (輪郭) は残る。縦横どちらの境界でも同じ
    #[test]
    fn deblocking_smooths_steps_but_keeps_edges() {
        for (height, smoothed) in [(6.0, true), (120.0, false)] {
            for vertical in [false, true] {
                let img = |x: usize, y: usize| if (if vertical { y } else { x }) < 16 { 60.0 } else { 60.0 + height };
                let mut p = Plane { w: 32, h: 32, data: (0..1024).map(|i| img(i % 32, i / 32)).collect() };
                let before = p.data.clone();
                deblock(&mut p, &mut Plane::default(), &cells(32, 32, 16), 20.0, Deblock::Vp9, false, 1, 1);
                let at = |i: usize| if vertical { p.data[i * 32 + 5] } else { p.data[5 * 32 + i] };
                if smoothed {
                    let max = (1..32).map(|i| (at(i) - at(i - 1)).abs()).fold(0.0, f32::max);
                    assert!(max <= 1.0, "{max}");
                } else {
                    assert_eq!(p.data, before);
                }
            }
        }
    }

    #[test]
    fn cdef_finds_the_direction() {
        for (dir, f) in [(2usize, (|_, y| y) as fn(usize, usize) -> usize), (6, |x, _| x), (4, |x, y| x + 32 - y), (0, |x, y| x + y)] {
            let p = Plane { w: 8, h: 8, data: (0..64).map(|i| if f(i % 8, i / 8) % 8 < 4 { 40.0 } else { 200.0 }).collect() };
            assert_eq!(direction(&p, 0, 0).0, dir);
        }
    }
}
