//! 可変サイズ (4〜64 点) の直交変換と、係数の量子化・符号量の見積もり。

use std::f32::consts::PI;
use std::sync::OnceLock;

/// 変換の最大の大きさ
pub const MAX_TX: usize = 64;

/// AVX2 があればそれを有効にした版を実行時に選ぶ関数を定義する。
/// どちらの版も同じ演算を同じ順序で行うので、結果はビット単位で一致する
macro_rules! hot {
    ($(#[$m:meta])* $vis:vis fn $name:ident($($arg:ident : $ty:ty),* $(,)?) $(-> $ret:ty)? $body:block) => {
        $(#[$m])*
        #[allow(clippy::too_many_arguments)]
        $vis fn $name($($arg: $ty),*) $(-> $ret)? {
            #[inline(always)]
            #[allow(clippy::too_many_arguments)]
            fn inner($($arg: $ty),*) $(-> $ret)? $body
            #[cfg(target_arch = "x86_64")]
            {
                #[target_feature(enable = "avx2")]
                #[allow(clippy::too_many_arguments)]
                fn avx2($($arg: $ty),*) $(-> $ret)? {
                    inner($($arg),*)
                }
                if rarvs_core::simd::x8() {
                    // SAFETY: x8() は AVX2 を検出したときだけ真になる
                    return unsafe { avx2($($arg),*) };
                }
            }
            inner($($arg),*)
        }
    };
}
pub(super) use hot;

/// 1 次元変換の種類
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kernel {
    Dct,
    /// DST-VII。イントラ予測の残差は予測元から離れるほど大きくなるので、DCT より合う
    Adst,
}

/// 変換行列と転置 (行優先)
struct Basis {
    fwd: Vec<f32>,
    inv: Vec<f32>,
}

fn basis(kernel: Kernel, n: usize) -> &'static Basis {
    static T: OnceLock<Vec<Basis>> = OnceLock::new();
    let t = T.get_or_init(|| {
        let mut v = Vec::new();
        for kernel in [Kernel::Dct, Kernel::Adst] {
            for lg in 2..=6 {
                let n = 1usize << lg;
                let nf = n as f32;
                let mut fwd = vec![0f32; n * n];
                let mut inv = vec![0f32; n * n];
                for k in 0..n {
                    for i in 0..n {
                        let (kf, xf) = (k as f32, i as f32);
                        let c = match kernel {
                            Kernel::Dct => {
                                let s = if k == 0 { 1.0 / nf } else { 2.0 / nf };
                                s.sqrt() * ((2.0 * xf + 1.0) * kf * PI / (2.0 * nf)).cos()
                            }
                            Kernel::Adst => {
                                let m = 2.0 * nf + 1.0;
                                2.0 / m.sqrt() * ((xf + 1.0) * (2.0 * kf + 1.0) * PI / m).sin()
                            }
                        };
                        fwd[k * n + i] = c;
                        inv[i * n + k] = c;
                    }
                }
                v.push(Basis { fwd, inv });
            }
        }
        v
    });
    let base = if kernel == Kernel::Dct { 0 } else { 5 };
    &t[base + n.trailing_zeros() as usize - 2]
}

hot! {
    /// `out = a · b` (n×n)。`a` は先頭 `rows` 行、各行の先頭 `cols` 列だけを使い、残りの行は 0 にする
    fn matmul(a: &[f32], b: &[f32], out: &mut [f32], n: usize, rows: usize, cols: usize) {
        for (i, o) in out[..n * n].chunks_exact_mut(n).enumerate() {
            o.fill(0.0);
            if i >= rows {
                continue;
            }
            for (k, &f) in a[i * n..][..cols].iter().enumerate() {
                if f != 0.0 {
                    for (d, &s) in o.iter_mut().zip(&b[k * n..][..n]) {
                        *d += f * s;
                    }
                }
            }
        }
    }
}

hot! {
    /// DCT の縦の順変換。`x` (n×n) の列ごとに、先頭 `rows` 個の係数を求める。
    /// 基底は偶数次が左右対称、奇数次が反対称なので、先に折り返して積和を半分にする
    fn dct_columns(m: &[f32], x: &[f32], fold: &mut [f32], out: &mut [f32], n: usize, rows: usize) {
        let h = n / 2;
        let (sum, dif) = fold[..n * n].split_at_mut(h * n);
        for i in 0..h {
            let (a, b) = (&x[i * n..][..n], &x[(n - 1 - i) * n..][..n]);
            for (((s, d), a), b) in sum[i * n..][..n].iter_mut().zip(&mut dif[i * n..][..n]).zip(a).zip(b) {
                *s = a + b;
                *d = a - b;
            }
        }
        for (k, o) in out[..n * n].chunks_exact_mut(n).enumerate() {
            o.fill(0.0);
            if k >= rows {
                continue;
            }
            let half = if k % 2 == 0 { &*sum } else { &*dif };
            for (&f, s) in m[k * n..][..h].iter().zip(half.chunks_exact(n)) {
                for (d, &s) in o.iter_mut().zip(s) {
                    *d += f * s;
                }
            }
        }
    }
}

fn transpose(a: &[f32], b: &mut [f32], n: usize) {
    for (r, row) in a[..n * n].chunks_exact(n).enumerate() {
        for (c, &v) in row.iter().enumerate() {
            b[c * n + r] = v;
        }
    }
}

/// 残す係数の範囲。64 点変換は AV1 と同じく低域の 32×32 だけを符号化する
fn kept(n: usize) -> usize {
    n.min(32)
}

/// 2 次元の順変換。`v` は縦、`h` は横の種類
pub fn forward(x: &[f32], n: usize, v: Kernel, h: Kernel, tmp: &mut [f32], y: &mut [f32]) {
    let k = kept(n);
    if v == Kernel::Dct && h == Kernel::Dct {
        // 縦の変換を、転置をはさんで 2 回かける
        let m = &basis(v, n).fwd;
        let (mut small, mut large);
        let fold: &mut [f32] = if n <= 16 {
            small = [0f32; 256];
            &mut small
        } else {
            large = [0f32; MAX_TX * MAX_TX];
            &mut large
        };
        dct_columns(m, x, fold, tmp, n, k);
        transpose(tmp, y, n);
        dct_columns(m, y, fold, tmp, n, k);
        transpose(tmp, y, n);
        return;
    }
    matmul(&basis(v, n).fwd, x, tmp, n, k, n);
    matmul(tmp, &basis(h, n).inv, y, n, k, n);
    if k < n {
        for row in y[..n * k].chunks_exact_mut(n) {
            row[k..].fill(0.0);
        }
    }
}

/// 2 次元の逆変換
pub fn inverse(y: &[f32], n: usize, v: Kernel, h: Kernel, tmp: &mut [f32], x: &mut [f32]) {
    let k = kept(n);
    matmul(y, &basis(h, n).fwd, tmp, n, k, k);
    matmul(&basis(v, n).inv, tmp, x, n, n, k);
}

/// 低域から順に係数をたどる順序 (斜め走査)
fn scan(n: usize) -> &'static [u16] {
    static S: OnceLock<Vec<Vec<u16>>> = OnceLock::new();
    &S.get_or_init(|| {
        (2..=6)
            .map(|lg| {
                let n = 1usize << lg;
                let k = kept(n);
                let mut v: Vec<u16> = (0..k * k).map(|i| ((i / k) * n + i % k) as u16).collect();
                v.sort_by_key(|&i| {
                    let (r, c) = (i as usize / n, i as usize % n);
                    // 斜めごとに向きを変える
                    (r + c, if (r + c) % 2 == 0 { c } else { r })
                });
                v
            })
            .collect()
    })[n.trailing_zeros() as usize - 2]
}

hot! {
    /// 絶対値の最大
    fn peak(v: &[f32]) -> f32 {
        let mut m = [0f32; 8];
        for c in v.chunks_exact(8) {
            for l in 0..8 {
                m[l] = m[l].max(c[l].abs());
            }
        }
        m.iter().fold(0.0, |a, &b| a.max(b))
    }
}

/// 量子化の結果
#[derive(Clone, Copy, Debug, Default)]
pub struct Coded {
    /// 見積もった符号量 [bit]
    pub bits: f32,
    /// 0 でない係数がある
    pub any: bool,
}

/// 係数を量子化し、その場で逆量子化した値に置き換える。
///
/// 算術符号は出現確率に適応するので、符号量は「最後の非零係数までの 0/非 0 の並び」の
/// エントロピーと、レベルの大きさ・符号から見積もる。残しても歪みの減りが符号量に
/// 見合わないブロックは、実際のエンコーダと同じく全部 0 にする。
/// `any` が偽のとき、`y` の中身は使わないこと
pub fn quantize(y: &mut [f32], n: usize, step: f32, round: f32, lambda: f32, entropy: f32) -> Coded {
    let inv = 1.0 / step;
    // 動き補償の残差は、どの係数も量子化で 0 になることが多い
    if peak(y) * inv + round < 1.0 {
        return Coded { bits: 0.2, any: false };
    }
    let scan = scan(n);
    let mut nz = 0u32;
    let mut eob = 0usize;
    let mut level_bits = 0f32;
    // 全部 0 にしたときに増える歪み
    let mut gain = 0f32;
    for (i, &p) in scan.iter().enumerate() {
        let c = y[p as usize];
        let l = (c.abs() * inv + round).floor();
        if l > 0.0 {
            let r = l * step;
            gain += c * c - (c.abs() - r) * (c.abs() - r);
            y[p as usize] = r.copysign(c);
            nz += 1;
            eob = i + 1;
            level_bits += 1.0 + if l < 2.0 { 0.4 } else { 1.5 + 2.0 * (l - 1.0).log2() };
        } else {
            y[p as usize] = 0.0;
        }
    }
    if nz == 0 {
        return Coded { bits: 0.2, any: false };
    }
    let p = nz as f32 / eob as f32;
    let h = if nz as usize == eob { 0.0 } else { -p * p.log2() - (1.0 - p) * (1.0 - p).log2() };
    let bits = (2.0 + (eob as f32).log2() + eob as f32 * h + level_bits) * entropy;
    if gain < lambda * bits {
        for &p in &scan[..eob] {
            y[p as usize] = 0.0;
        }
        return Coded { bits: 0.2, any: false };
    }
    Coded { bits, any: true }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transforms_invert() {
        for n in [4, 8, 16, 32] {
            // 64 点は高域を捨てるので、低域だけの入力で別に確かめる
            let x: Vec<f32> = (0..n * n).map(|i| ((i * 37) % 255) as f32 - 128.0).collect();
            for (v, h) in [(Kernel::Dct, Kernel::Dct), (Kernel::Adst, Kernel::Dct), (Kernel::Adst, Kernel::Adst)] {
                let (mut t, mut y, mut z) = (vec![0.0; n * n], vec![0.0; n * n], vec![0.0; n * n]);
                forward(&x, n, v, h, &mut t, &mut y);
                let (ex, ey) = (x.iter().map(|v| v * v).sum::<f32>(), y.iter().map(|v| v * v).sum::<f32>());
                assert!((ex / ey - 1.0).abs() < 1e-3, "{n}: not orthonormal");
                inverse(&y, n, v, h, &mut t, &mut z);
                for (a, b) in x.iter().zip(&z) {
                    assert!((a - b).abs() < 0.02, "{n} {a} {b}");
                }
            }
        }
        let x = vec![10.0; 64 * 64];
        let (mut t, mut y, mut z) = (vec![0.0; 4096], vec![0.0; 4096], vec![0.0; 4096]);
        forward(&x, 64, Kernel::Dct, Kernel::Dct, &mut t, &mut y);
        assert!((y[0] - 640.0).abs() < 0.05);
        inverse(&y, 64, Kernel::Dct, Kernel::Dct, &mut t, &mut z);
        assert!(z.iter().all(|v| (v - 10.0).abs() < 0.02));
    }

    #[test]
    fn coarser_step_costs_fewer_bits() {
        let src: Vec<f32> = (0..256).map(|i| (((i * 7919) % 101) as f32 - 50.0) * 4.0).collect();
        let bits = |step| quantize(&mut src.clone(), 16, step, 0.33, 0.0, 1.0).bits;
        assert!(bits(4.0) > bits(16.0) && bits(16.0) > bits(64.0));
    }
}
