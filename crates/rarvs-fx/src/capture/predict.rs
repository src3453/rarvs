//! ブロックの予測: 隣の画素から作るイントラ予測と、分数画素の動き補償。

use super::Plane;
use super::transform::{Kernel, hot};

/// 予測に使う上と左の画素。`above[0]` と `left[0]` はどちらも左上の角
pub struct Edge {
    pub above: [f32; 65],
    pub left: [f32; 65],
    /// 上・左が画面の中にあるか (DC 予測は画面の中の画素だけを平均する)
    pub has: (bool, bool),
}

/// イントラ予測のモード
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Intra {
    Dc,
    V,
    H,
    /// 左 + 上 − 角 (VP9 の TM、H.264 の Plane に近い面の予測)
    Tm,
    /// 左・上・角のうち、左 + 上 − 角 に最も近いもの (AV1)
    Paeth,
    /// 上下・左右の端を 2 次曲線の重みで混ぜる (AV1)
    Smooth,
    /// 上の行から斜めに引く。値は 1 行下がるごとの横のずれ
    FromAbove(f32),
    /// 左の列から斜めに引く。値は 1 列進むごとの縦のずれ
    FromLeft(f32),
}

/// 斜め予測 (H.264 / VP9 の 6 方向)
const DIAGONALS: [Intra; 6] = [
    Intra::FromAbove(1.0),
    Intra::FromAbove(0.5),
    Intra::FromAbove(-0.5),
    Intra::FromAbove(-1.0),
    Intra::FromLeft(-0.5),
    Intra::FromLeft(0.5),
];

pub const H264_MODES: [Intra; 9] = [
    Intra::Dc, Intra::V, Intra::H,
    DIAGONALS[0], DIAGONALS[1], DIAGONALS[2], DIAGONALS[3], DIAGONALS[4], DIAGONALS[5],
];

/// H.264 の 16×16 予測に使えるモード
pub const H264_MODES_16: [Intra; 4] = [Intra::Dc, Intra::V, Intra::H, Intra::Tm];

pub const VP9_MODES: [Intra; 10] = [
    Intra::Dc, Intra::V, Intra::H, Intra::Tm,
    DIAGONALS[0], DIAGONALS[1], DIAGONALS[2], DIAGONALS[3], DIAGONALS[4], DIAGONALS[5],
];

/// AV1 は 6 方向のまわりにさらに細かい角度を持つ
pub const AV1_MODES: [Intra; 17] = [
    Intra::Dc, Intra::V, Intra::H, Intra::Paeth, Intra::Smooth,
    DIAGONALS[0], DIAGONALS[1], DIAGONALS[2], DIAGONALS[3], DIAGONALS[4], DIAGONALS[5],
    Intra::FromAbove(0.23), Intra::FromAbove(-0.23), Intra::FromAbove(-0.73),
    Intra::FromLeft(0.23), Intra::FromLeft(-0.23), Intra::FromLeft(-0.73),
];

impl Intra {
    /// 残差に合う変換の種類 (縦, 横)
    pub fn kernels(self) -> (Kernel, Kernel) {
        use Kernel::{Adst, Dct};
        match self {
            Intra::Dc | Intra::Smooth => (Dct, Dct),
            Intra::V => (Adst, Dct),
            Intra::H => (Dct, Adst),
            Intra::Tm | Intra::Paeth => (Adst, Adst),
            Intra::FromAbove(s) => (Adst, if s < 0.0 { Adst } else { Dct }),
            Intra::FromLeft(s) => (if s < 0.0 { Adst } else { Dct }, Adst),
        }
    }
}

/// `v[0]` を位置 -1 として、小数位置 `p` (-1 以上) の値を線形補間で読む
#[inline(always)]
fn lerp(v: &[f32; 65], p: f32, len: usize) -> f32 {
    let p = (p + 1.0).clamp(0.0, len as f32);
    let i = p as usize;
    let j = (i + 1).min(len);
    v[i] + (v[j] - v[i]) * (p - i as f32)
}

#[inline(always)]
fn fill((w, h, skip): (usize, usize, usize), out: &mut [f32], f: impl Fn(usize, usize) -> f32) {
    for r in (0..h).step_by(skip) {
        let row = &mut out[r * w..][..w];
        for c in (0..w).step_by(skip) {
            row[c] = (f(r, c).clamp(0.0, 255.0) + 0.5).floor();
        }
    }
}

/// w×h のブロックを予測する。縦横とも `skip` 画素おきに計算し、`out` に `w` 画素の幅で書く
/// (モードを選ぶときは大きいブロックを間引いて比べる)
pub fn intra(mode: Intra, e: &Edge, w: usize, h: usize, skip: usize, out: &mut [f32]) {
    let (above, left) = (&e.above, &e.left);
    let area = (w, h, skip);
    match mode {
        Intra::Dc => {
            let (a, l) = (above[1..=w].iter().sum::<f32>(), left[1..=h].iter().sum::<f32>());
            let v = match e.has {
                (true, true) => (a + l) / (w + h) as f32,
                (true, false) => a / w as f32,
                (false, true) => l / h as f32,
                _ => 128.0,
            };
            fill(area, out, |_, _| v)
        }
        Intra::V => fill(area, out, |_, c| above[c + 1]),
        Intra::H => fill(area, out, |r, _| left[r + 1]),
        Intra::Tm => fill(area, out, |r, c| left[r + 1] + above[c + 1] - above[0]),
        Intra::Paeth => fill(area, out, |r, c| {
            let (l, a, k) = (left[r + 1], above[c + 1], above[0]);
            let p = l + a - k;
            let (dl, da, dk) = ((p - l).abs(), (p - a).abs(), (p - k).abs());
            if dl <= da && dl <= dk {
                l
            } else if da <= dk {
                a
            } else {
                k
            }
        }),
        Intra::Smooth => {
            // 端から離れるほど反対側の角の画素へ寄せる
            let weight = |i: usize, n: usize| {
                let t = 1.0 - (i as f32 + 0.5) / n as f32;
                t * t
            };
            let (bl, tr) = (left[h], above[w]);
            fill(area, out, |r, c| {
                let (wv, wh) = (weight(r, h), weight(c, w));
                0.5 * (above[c + 1] * wv + bl * (1.0 - wv) + left[r + 1] * wh + tr * (1.0 - wh))
            })
        }
        Intra::FromAbove(s) => fill(area, out, |r, c| {
            let p = c as f32 + s * (r as f32 + 1.0);
            if p >= -1.0 {
                lerp(above, p, w)
            } else {
                lerp(left, r as f32 - (c as f32 + 1.0) / s.abs(), h)
            }
        }),
        Intra::FromLeft(s) => fill(area, out, |r, c| {
            let p = r as f32 + s * (c as f32 + 1.0);
            if p >= -1.0 {
                lerp(left, p, h)
            } else {
                lerp(above, c as f32 - (r as f32 + 1.0) / s.abs(), w)
            }
        }),
    }
}

/// 動きベクトル (1/4 画素単位)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mv {
    pub x: i32,
    pub y: i32,
}

/// 分数画素の補間フィルタ (1/4, 1/2, 3/4 画素)
pub type Taps = [[f32; 8]; 4];

pub const TAPS_H264: Taps = scaled(
    [[0, 0, 0, 64, 0, 0, 0, 0], [0, 1, -5, 52, 20, -5, 1, 0], [0, 2, -10, 40, 40, -10, 2, 0], [0, 1, -5, 20, 52, -5, 1, 0]],
    64.0,
);
pub const TAPS_VP9: Taps = scaled(
    [
        [0, 0, 0, 128, 0, 0, 0, 0],
        [-1, 4, -16, 112, 37, -11, 4, -1],
        [-1, 6, -19, 78, 78, -19, 6, -1],
        [-1, 4, -11, 37, 112, -16, 4, -1],
    ],
    128.0,
);

const fn scaled(t: [[i32; 8]; 4], div: f32) -> Taps {
    let mut o = [[0.0; 8]; 4];
    let mut i = 0;
    while i < 32 {
        o[i / 8][i % 8] = t[i / 8][i % 8] as f32 / div;
        i += 1;
    }
    o
}

/// 補間に要る前後の画素も含めた作業領域の幅
const PAD: usize = 64 + 8;
/// 動き補償の作業領域の大きさ
pub const SCRATCH: usize = 2 * PAD * PAD;

/// (x, y) を左上とする w×h を、画面の外は端の画素で埋めて `dst` (幅 `PAD`) に写す
fn fetch(p: &Plane, x: isize, y: isize, w: usize, h: usize, dst: &mut [f32]) {
    let inside = x >= 0 && x as usize + w <= p.w;
    for r in 0..h {
        let ry = (y + r as isize).clamp(0, p.h as isize - 1) as usize;
        let row = &p.data[ry * p.w..][..p.w];
        let d = &mut dst[r * PAD..][..w];
        if inside {
            d.copy_from_slice(&row[x as usize..][..w]);
        } else {
            for (c, v) in d.iter_mut().enumerate() {
                *v = row[(x + c as isize).clamp(0, p.w as isize - 1) as usize];
            }
        }
    }
}

hot! {
    fn filter_h(src: &[f32], t: &[f32; 8], w: usize, h: usize, out: &mut [f32]) {
        for r in 0..h {
            let s = &src[r * PAD..][..w + 7];
            let o = &mut out[r * PAD..][..w];
            o.fill(0.0);
            for (k, &f) in t.iter().enumerate() {
                for (d, &v) in o.iter_mut().zip(&s[k..k + w]) {
                    *d += f * v;
                }
            }
        }
    }
}

hot! {
    fn filter_v(src: &[f32], t: &[f32; 8], w: usize, h: usize, out: &mut [f32]) {
        for r in 0..h {
            let o = &mut out[r * w..][..w];
            o.fill(0.0);
            for (k, &f) in t.iter().enumerate().filter(|(_, f)| **f != 0.0) {
                for (d, &v) in o.iter_mut().zip(&src[(r + k) * PAD..][..w]) {
                    *d += f * v;
                }
            }
            for d in o.iter_mut() {
                *d = (d.clamp(0.0, 255.0) + 0.5).floor();
            }
        }
    }
}

/// 参照画像から w×h の動き補償予測を作る (`out` は幅 `w`)。
/// `tx`, `ty` は横と縦の補間フィルタ、`whole` は整数画素の移動、`tmp` は [`SCRATCH`] 個の作業領域
#[allow(clippy::too_many_arguments)]
fn compensate(p: &Plane, x: isize, y: isize, tx: &[f32; 8], ty: &[f32; 8], whole: bool, w: usize, h: usize, tmp: &mut [f32], out: &mut [f32]) {
    let (a, b) = tmp.split_at_mut(PAD * PAD);
    if whole {
        fetch(p, x, y, w, h, a);
        for r in 0..h {
            out[r * w..][..w].copy_from_slice(&a[r * PAD..][..w]);
        }
        return;
    }
    fetch(p, x - 3, y - 3, w + 7, h + 7, a);
    // 整数位置の方向 (中央の係数だけが 1) のフィルタは省く
    let src = if tx[3] == 1.0 {
        for r in 0..h + 7 {
            b[r * PAD..][..w].copy_from_slice(&a[r * PAD + 3..][..w]);
        }
        b
    } else if ty[3] == 1.0 {
        filter_h(&a[3 * PAD..], tx, w, h, &mut b[3 * PAD..]);
        b
    } else {
        filter_h(a, tx, w, h + 7, b);
        b
    };
    filter_v(src, ty, w, h, out);
}

/// 輝度の動き補償 (1/4 画素)
#[allow(clippy::too_many_arguments)]
pub fn motion_luma(p: &Plane, x: usize, y: usize, mv: Mv, taps: &Taps, w: usize, h: usize, tmp: &mut [f32], out: &mut [f32]) {
    let (ix, iy) = (x as isize + (mv.x >> 2) as isize, y as isize + (mv.y >> 2) as isize);
    let (fx, fy) = ((mv.x & 3) as usize, (mv.y & 3) as usize);
    compensate(p, ix, iy, &taps[fx], &taps[fy], fx == 0 && fy == 0, w, h, tmp, out);
}

/// 色差の動き補償 (線形補間)。`fx`, `fy` は色差平面の縮小率
#[allow(clippy::too_many_arguments)]
pub fn motion_chroma(p: &Plane, x: usize, y: usize, mv: Mv, fx: usize, fy: usize, w: usize, h: usize, tmp: &mut [f32], out: &mut [f32]) {
    let split = |v: i32, f: usize| {
        let d = 4 * f as i32;
        (v.div_euclid(d) as isize, v.rem_euclid(d) as f32 / d as f32)
    };
    let ((ix, rx), (iy, ry)) = (split(mv.x, fx), split(mv.y, fy));
    let taps = |r: f32| [0.0, 0.0, 0.0, 1.0 - r, r, 0.0, 0.0, 0.0];
    compensate(p, x as isize + ix, y as isize + iy, &taps(rx), &taps(ry), rx == 0.0 && ry == 0.0, w, h, tmp, out);
}

hot! {
    /// 差の絶対値の和。`a` は幅 `sa` の画像の一部、`b` は幅 `sb`
    pub fn sad(a: &[f32], sa: usize, b: &[f32], sb: usize, w: usize, h: usize) -> f32 {
        let mut acc = [0f32; 8];
        let mut tail = 0f32;
        for r in 0..h {
            let (x, y) = (&a[r * sa..][..w], &b[r * sb..][..w]);
            let (cx, cy) = (x.chunks_exact(8), y.chunks_exact(8));
            for (p, q) in cx.remainder().iter().zip(cy.remainder()) {
                tail += (p - q).abs();
            }
            for (p, q) in cx.zip(cy) {
                for l in 0..8 {
                    acc[l] += (p[l] - q[l]).abs();
                }
            }
        }
        acc.iter().sum::<f32>() + tail
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp() -> Plane {
        let (w, h) = (64, 64);
        Plane { w, h, data: (0..w * h).map(|i| ((i % w) * 2 + i / w) as f32).collect() }
    }

    /// 傾きが一定の画像なら、どの分数位置でも正しい値になる
    #[test]
    fn motion_compensation_follows_the_vector() {
        let p = ramp();
        let mut tmp = vec![0.0; SCRATCH];
        for taps in [&TAPS_H264, &TAPS_VP9] {
            for t in taps {
                assert!((t.iter().sum::<f32>() - 1.0).abs() < 1e-6);
            }
            let mut o = [0f32; 64];
            motion_luma(&p, 24, 24, Mv { x: 6, y: -8 }, taps, 8, 8, &mut tmp, &mut o);
            // 右へ 1.5、上へ 2 画素
            assert!((o[0] - (25.5 * 2.0 + 22.0)).abs() <= 1.0, "{}", o[0]);
        }
        let mut o = [0f32; 16];
        motion_chroma(&p, 24, 24, Mv { x: 8, y: 16 }, 2, 2, 4, 4, &mut tmp, &mut o);
        assert_eq!(o[0], 25.0 * 2.0 + 26.0);
        // 画面の外は端の画素が続く
        motion_chroma(&p, 0, 0, Mv { x: -400, y: -400 }, 1, 1, 4, 4, &mut tmp, &mut o);
        assert!(o.iter().all(|&v| v == 0.0));
    }

    /// 斜めの縞は、同じ向きの予測で完全に再現できる
    #[test]
    fn diagonal_modes_extend_edges() {
        let img = |r: i32, c: i32| ((r - c).rem_euclid(5) * 40) as f32;
        let mut e = Edge { above: [0.0; 65], left: [0.0; 65], has: (true, true) };
        for i in 0..=8 {
            e.above[i as usize] = img(-1, i - 1);
            e.left[i as usize] = img(i - 1, -1);
        }
        let mut o = [0f32; 64];
        intra(Intra::FromAbove(-1.0), &e, 8, 8, 1, &mut o);
        for r in 0..8 {
            for c in 0..8 {
                assert_eq!(o[r * 8 + c], img(r as i32, c as i32));
            }
        }
        for m in AV1_MODES {
            intra(m, &Edge { above: [77.0; 65], left: [77.0; 65], has: (true, true) }, 8, 8, 1, &mut o);
            assert!(o.iter().all(|&v| v == 77.0), "{m:?}");
        }
    }
}
