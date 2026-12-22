//! ドット絵・ドット文字の角の補間。
//!
//! 入力は 1 ドット = 1 バイトの「色番号」の格子 (0 = 透明)。縦横を整数倍に分けた格子の上で、
//! 色番号ごとの被覆率 (0..1) を返す。画面への拡大はそのあと面積平均で行う。
//!
//! - SAA5050: テレテキストの文字発生器の方式。斜めだけでつながる 2 ドットの角を半ドットで埋める (2 倍固定)
//! - EPX: Scale2x / Scale3x。色を混ぜずに段差だけを細かくする
//! - xBR: 周囲の色の差から輪郭の向きを決め、斜め・緩い・急な直線で角を切る。境目は中間の濃さになる
//!   (xBR / xBRZ と同じ考え方を、直線の面積から計算するように書いたもの)
//! - MMPX: EPX の改良。直角や 1 ドットの出っ張りを保ち、2:1 の斜めもつなぐ。色は混ぜない ([`super::mmpx`])
//! - OmniScale: HQnx の改良。周囲の並びから曲線・斜めを描く ([`super::omniscale`])

use super::mmpx::mmpx;
use super::omniscale::omniscale;
pub use crate::params::OsdSmoothing;

/// 補間の方式と倍率
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Smoothing {
    kind: OsdSmoothing,
    scale: u32,
}

impl Default for Smoothing {
    fn default() -> Self {
        Self::new(OsdSmoothing::Saa5050, 2)
    }
}

impl Smoothing {
    pub const NONE: Self = Self { kind: OsdSmoothing::None, scale: 1 };

    /// 倍率は方式が対応する値に丸める
    pub fn new(kind: OsdSmoothing, scale: u32) -> Self {
        let scale = match kind {
            OsdSmoothing::None => 1,
            OsdSmoothing::Saa5050 => 2,
            OsdSmoothing::Epx => [2, 2, 2, 3, 4, 4, 6][scale.min(6) as usize],
            OsdSmoothing::Mmpx => if scale < 4 { 2 } else { 4 },
            OsdSmoothing::Xbr | OsdSmoothing::OmniScale => scale.clamp(2, 6),
        };
        Self { kind, scale }
    }

    /// 縦横の分割数
    pub fn factor(&self) -> usize {
        self.scale as usize
    }

    /// `labels` の色番号それぞれの被覆率 (大きさは w·factor × h·factor)。`dist` は 2 色の差 (同じなら 0、最大 1)
    pub fn cover(&self, src: &[u8], w: usize, h: usize, labels: &[u8], dist: &dyn Fn(u8, u8) -> f32) -> Vec<Vec<f32>> {
        let split = |grid: &[u8]| labels.iter().map(|&l| grid.iter().map(|&v| (v == l) as u8 as f32).collect()).collect();
        match self.kind {
            OsdSmoothing::None => split(src),
            OsdSmoothing::Saa5050 => split(&saa5050(src, w, h)),
            OsdSmoothing::Epx => split(&match self.scale {
                2 => epx2(src, w, h),
                3 => epx3(src, w, h),
                4 => epx2(&epx2(src, w, h), 2 * w, 2 * h),
                _ => epx3(&epx2(src, w, h), 2 * w, 2 * h),
            }),
            OsdSmoothing::Mmpx => {
                let twice = mmpx(src, w, h);
                split(&if self.scale == 2 { twice } else { mmpx(&twice, 2 * w, 2 * h) })
            }
            OsdSmoothing::Xbr => xbr(src, w, h, self.factor(), labels, dist),
            OsdSmoothing::OmniScale => omniscale(src, w, h, self.factor(), labels, &|a, b| a != b && dist(a, b) > 0.0),
        }
    }
}

/// 範囲外を透明とみなして読む
pub(super) fn at(src: &[u8], w: usize, h: usize, x: isize, y: isize) -> u8 {
    if x < 0 || y < 0 || x as usize >= w || y as usize >= h { 0 } else { src[y as usize * w + x as usize] }
}

/// 斜めにだけつながる 2 ドット (間の 2 ドットが空) の内側の角を半ドットずつ埋める
fn saa5050(src: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0; 4 * w * h];
    for y in 0..h {
        for x in 0..w {
            let g = |dx: isize, dy: isize| at(src, w, h, x as isize + dx, y as isize + dy);
            for (sx, sy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                // 空のドットの角: その角の側の縦横の隣が同じ色で点いていて、対角の隣が消えている
                let (dx, dy) = (2 * sx as isize - 1, 2 * sy as isize - 1);
                let own = g(0, 0);
                let fill = own == 0 && g(dx, 0) != 0 && g(dx, 0) == g(0, dy) && g(dx, dy) == 0;
                out[(2 * y + sy) * 2 * w + 2 * x + sx] = if fill { g(dx, 0) } else { own };
            }
        }
    }
    out
}

/// Scale2x
fn epx2(src: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0; 4 * w * h];
    for y in 0..h {
        for x in 0..w {
            let g = |dx: isize, dy: isize| at(src, w, h, x as isize + dx, y as isize + dy);
            let (e, b, d, f, k) = (g(0, 0), g(0, -1), g(-1, 0), g(1, 0), g(0, 1));
            let edge = b != k && d != f;
            let pick = |p: u8, q: u8| if edge && p == q { p } else { e };
            let i = 2 * y * 2 * w + 2 * x;
            out[i] = pick(d, b);
            out[i + 1] = pick(f, b);
            out[i + 2 * w] = pick(d, k);
            out[i + 2 * w + 1] = pick(f, k);
        }
    }
    out
}

/// Scale3x
fn epx3(src: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0; 9 * w * h];
    for y in 0..h {
        for x in 0..w {
            let g = |dx: isize, dy: isize| at(src, w, h, x as isize + dx, y as isize + dy);
            let [a, b, c, d, e, f, gg, k, i] =
                [g(-1, -1), g(0, -1), g(1, -1), g(-1, 0), g(0, 0), g(1, 0), g(-1, 1), g(0, 1), g(1, 1)];
            let mut cell = [e; 9];
            if b != k && d != f {
                let (tl, tr, bl, br) = (d == b, b == f, d == k, k == f);
                let corner = [(0, tl, d), (2, tr, f), (6, bl, d), (8, br, f)];
                for (n, on, v) in corner {
                    if on {
                        cell[n] = v;
                    }
                }
                if (tl && e != c) || (tr && e != a) {
                    cell[1] = b;
                }
                if (tl && e != gg) || (bl && e != a) {
                    cell[3] = d;
                }
                if (tr && e != i) || (br && e != c) {
                    cell[5] = f;
                }
                if (bl && e != i) || (br && e != gg) {
                    cell[7] = k;
                }
            }
            for (n, v) in cell.into_iter().enumerate() {
                out[(3 * y + n / 3) * 3 * w + 3 * x + n % 3] = v;
            }
        }
    }
    out
}

/// 角の混ぜ方
#[derive(Clone, Copy, PartialEq, Eq)]
enum Corner {
    Keep,
    /// 輪郭がある
    Normal,
    /// 輪郭がはっきりしている
    Strong,
}

/// 右下の角を切る形 (ドットの左上を原点、一辺 1)
#[derive(Clone, Copy)]
enum Cut {
    /// 角を丸める
    Round,
    /// 45°
    Diagonal,
    /// 緩い直線 (横に長い)、急な直線 (縦に長い)
    Line { shallow: bool, steep: bool },
}

impl Cut {
    fn contains(self, x: f32, y: f32) -> bool {
        match self {
            Cut::Round => x > 0.5 && y > 0.5 && (x - 0.5).hypot(y - 0.5) > 0.5,
            Cut::Diagonal => x + y > 1.5,
            Cut::Line { shallow, steep } => (shallow && y > 1.0 - x / 2.0) || (steep && x > 1.0 - y / 2.0),
        }
    }

    /// 一辺を n に分けたマス (cx, cy) のうち切り取る割合
    fn area(self, n: usize, cx: usize, cy: usize) -> f32 {
        const S: usize = 8;
        let at = |c: usize, k: usize| (c as f32 + (k as f32 + 0.5) / S as f32) / n as f32;
        let hit = (0..S * S).filter(|k| self.contains(at(cx, k % S), at(cy, k / S))).count();
        hit as f32 / (S * S) as f32
    }
}

fn xbr(src: &[u8], w: usize, h: usize, n: usize, labels: &[u8], dist: &dyn Fn(u8, u8) -> f32) -> Vec<Vec<f32>> {
    /// 輪郭がはっきりしているとみなす差の比
    const STRONG: f32 = 3.6;
    /// 緩い・急な直線とみなす差の比
    const SLOPE: f32 = 2.2;
    let g = |x: isize, y: isize| at(src, w, h, x, y);
    // 4 ドットの交点ごとに、左上・右上・左下・右下のドットの角の混ぜ方を決める
    // (交点 (x, y) は、ドット (x-1, y-1) と (x, y) の間)
    let corners: Vec<[Corner; 4]> = (0..(w + 1) * (h + 1))
        .map(|i| {
            let (x, y) = ((i % (w + 1)) as isize, (i / (w + 1)) as isize);
            let p = |dx: isize, dy: isize| g(x + dx, y + dy);
            let (tl, tr, bl, br) = (p(-1, -1), p(0, -1), p(-1, 0), p(0, 0));
            let mut out = [Corner::Keep; 4];
            if (tl == tr && bl == br) || (tl == bl && tr == br) {
                return out;
            }
            // 右上-左下の向きの差と、左上-右下の向きの差。小さい方に輪郭が走っている
            let rise = dist(p(-2, 0), tl) + dist(tl, p(0, -2)) + dist(p(-1, 1), br) + dist(br, p(1, -1)) + 4.0 * dist(bl, tr);
            let fall = dist(p(-2, -1), bl) + dist(bl, p(0, 1)) + dist(p(-1, -2), tr) + dist(tr, p(1, 0)) + 4.0 * dist(tl, br);
            let grade = |a: f32, b: f32| if STRONG * a < b { Corner::Strong } else { Corner::Normal };
            if rise < fall {
                let c = grade(rise, fall);
                if tl != tr && tl != bl {
                    out[0] = c;
                }
                if br != tr && br != bl {
                    out[3] = c;
                }
            } else if fall < rise {
                let c = grade(fall, rise);
                if tr != tl && tr != br {
                    out[1] = c;
                }
                if bl != tl && bl != br {
                    out[2] = c;
                }
            }
            out
        })
        .collect();

    let nw = n * w;
    let mut out: Vec<Vec<f32>> = labels.iter().map(|_| vec![0.0; nw * n * h]).collect();
    for y in 0..h {
        for x in 0..w {
            let own = src[y * w + x];
            for (o, &l) in out.iter_mut().zip(labels) {
                if own == l {
                    for cy in 0..n {
                        o[(n * y + cy) * nw + n * x..][..n].fill(1.0);
                    }
                }
            }
            // 4 つの角を、右下を向くように 90° ずつ回して同じ処理をする
            for turn in 0..4 {
                let rot = |mut dx: isize, mut dy: isize| {
                    for _ in 0..turn {
                        (dx, dy) = (-dy, dx);
                    }
                    (dx, dy)
                };
                let q = |dx: isize, dy: isize| {
                    let (dx, dy) = rot(dx, dy);
                    g(x as isize + dx, y as isize + dy)
                };
                // (sx, sy) の側の角。交点から見たこのドットの位置を番号にする
                let corner = |sx: isize, sy: isize| {
                    let (sx, sy) = rot(sx, sy);
                    let (right, down) = (sx > 0, sy > 0);
                    corners[(y + down as usize) * (w + 1) + x + right as usize][(!right) as usize + 2 * (!down) as usize]
                };
                let here = corner(1, 1);
                if here == Corner::Keep {
                    continue;
                }
                let (b, c, d, f, gg, k, i) = (q(0, -1), q(1, -1), q(-1, 0), q(1, 0), q(-1, 1), q(0, 1), q(1, 1));
                let line = here == Corner::Strong
                    || !((corner(1, -1) != Corner::Keep && own != gg)
                        || (corner(-1, 1) != Corner::Keep && own != c)
                        || (own != i && gg == k && k == i && i == f && f == c));
                let cut = if line {
                    let (fg, kc) = (dist(f, gg), dist(k, c));
                    let shallow = SLOPE * fg <= kc && own != gg && d != gg;
                    let steep = SLOPE * kc <= fg && own != c && b != c;
                    if shallow || steep { Cut::Line { shallow, steep } } else { Cut::Diagonal }
                } else {
                    Cut::Round
                };
                let with = if dist(own, f) <= dist(own, k) { f } else { k };
                for cy in 0..n {
                    for cx in 0..n {
                        let a = cut.area(n, cx, cy);
                        if a <= 0.0 {
                            continue;
                        }
                        // 回した座標のマスを元の向きに戻す
                        let (mut px, mut py) = (cx, cy);
                        for _ in 0..turn {
                            (px, py) = (n - 1 - py, px);
                        }
                        let at = (n * y + py) * nw + n * x + px;
                        for (o, &l) in out.iter_mut().zip(labels) {
                            o[at] = o[at] * (1.0 - a) + if l == with { a } else { 0.0 };
                        }
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn differs(a: u8, b: u8) -> f32 {
        (a != b) as u8 as f32
    }

    fn cover(kind: OsdSmoothing, scale: u32, rows: &[&str]) -> (Vec<f32>, usize) {
        let (w, h) = (rows[0].len(), rows.len());
        let src: Vec<u8> = rows.iter().flat_map(|r| r.bytes().map(|b| (b == b'#') as u8)).collect();
        let s = Smoothing::new(kind, scale);
        (s.cover(&src, w, h, &[1], &differs).remove(0), w * s.factor())
    }

    #[test]
    fn saa5050_fills_diagonal_corners() {
        let (r, w) = cover(OsdSmoothing::Saa5050, 6, &["#.", ".#"]);
        assert_eq!(w, 4);
        #[rustfmt::skip]
        assert_eq!(r, [
            1.0, 1.0, 0.0, 0.0,
            1.0, 1.0, 1.0, 0.0,
            0.0, 1.0, 1.0, 1.0,
            0.0, 0.0, 1.0, 1.0,
        ]);
    }

    /// 縦横の線と塗りつぶしは、どの方式でも形が変わらない
    #[test]
    fn straight_edges_are_kept() {
        for kind in OsdSmoothing::ALL {
            for scale in 1..=7 {
                let (r, w) = cover(kind, scale, &["....", "####", "####", "####", "####"]);
                let h = r.len() / w;
                for (i, v) in r.iter().enumerate() {
                    let (x, y) = (i % w, i / w);
                    // 右上・左下などの角は丸まってよい
                    if x >= w / 4 && x < 3 * w / 4 {
                        assert!((*v - (y * 5 / h > 0) as u8 as f32).abs() < 1e-5, "{kind:?} {scale} ({x}, {y})");
                    }
                }
            }
        }
    }

    /// 斜めの線は、上下・左右に対称な絵なら対称のまま滑らかになり、点灯面積はほぼ変わらない
    #[test]
    fn blending_kinds_are_symmetric_and_keep_area() {
        let rows = [".......", "...#...", "..###..", ".#####.", "..###..", "...#...", "......."];
        for (kind, scale) in [OsdSmoothing::Xbr, OsdSmoothing::OmniScale].into_iter().flat_map(|k| (2..=6).map(move |s| (k, s))) {
            let (r, w) = cover(kind, scale, &rows);
            for y in 0..w {
                for x in 0..w {
                    let v = r[y * w + x];
                    assert!((-1e-5..=1.0 + 1e-5).contains(&v));
                    for m in [r[y * w + w - 1 - x], r[(w - 1 - y) * w + x], r[x * w + y]] {
                        assert!((v - m).abs() < 1e-5, "{kind:?} {scale} ({x}, {y})");
                    }
                }
            }
            let area = r.iter().sum::<f32>() / (scale * scale) as f32;
            assert!((area - 13.0).abs() < 2.0, "{kind:?} {scale}: {area}");
            assert!(r.iter().any(|&v| v > 0.1 && v < 0.9), "{kind:?} {scale}");
        }
    }

    /// MMPX は 2:1 の斜めをつなぎ、直角はそのまま残す
    #[test]
    fn mmpx_keeps_corners_and_joins_slopes() {
        let square = ["......", ".####.", ".####.", ".####.", ".####.", "......"];
        assert_eq!(cover(OsdSmoothing::Mmpx, 2, &square), cover_nearest(&square));
        let slope = ["......", "....##", "..####", "######", "######"];
        assert_ne!(cover(OsdSmoothing::Mmpx, 2, &slope), cover_nearest(&slope));
    }

    fn cover_nearest(rows: &[&str]) -> (Vec<f32>, usize) {
        let (r, w) = cover(OsdSmoothing::None, 1, rows);
        ((0..4 * r.len()).map(|i| r[i / (2 * w) / 2 * w + i % (2 * w) / 2]).collect(), 2 * w)
    }

    /// 複数の色を混ぜても、色と透明の被覆率の合計は 1
    #[test]
    fn covers_add_up() {
        let src: Vec<u8> = (0..64).map(|i| ((i * 7 + i / 5 * 3) % 4) as u8).collect();
        for kind in OsdSmoothing::ALL {
            for scale in 2..=6 {
                let c = Smoothing::new(kind, scale).cover(&src, 8, 8, &[0, 1, 2, 3], &differs);
                for i in 0..c[0].len() {
                    assert!((c.iter().map(|c| c[i]).sum::<f32>() - 1.0).abs() < 1e-4);
                }
            }
        }
    }
}
