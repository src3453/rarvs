//! ドット絵・ドット文字の角の補間。
//!
//! 入力は 1 ドット = 1 バイトの「色番号」の格子 (0 = 透明)。縦横を整数倍に分けた格子の上で、
//! 色番号ごとの被覆率 (0..1) を返す。画面への拡大はそのあと面積平均で行う。
//!
//! - SAA5050: テレテキストの文字発生器の方式。斜めだけでつながる 2 ドットの角を半ドットで埋める (2 倍固定)
//! - EPX: Scale2x / Scale3x。色を混ぜずに段差だけを細かくする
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
            OsdSmoothing::OmniScale => scale.clamp(2, 6),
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
        for scale in 2..=6 {
            let kind = OsdSmoothing::OmniScale;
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
