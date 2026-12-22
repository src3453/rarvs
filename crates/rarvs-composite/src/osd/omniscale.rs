//! OmniScale。HQnx の型の分類をもとに、任意の倍率で輪郭を描く。
//!
//! 原典: SameBoy の Shaders/OmniScale.fsh <https://github.com/LIJI32/SameBoy>
//! Copyright (c) 2015-2026 Lior Halphon. Expat License (全文は THIRD_PARTY_NOTICES.md)。
//! 色そのものではなく、周囲 9 ドットの混合比を計算するように書き直した。

use std::cmp::Ordering;

/// w0..w8 (左上から右下へ) の混合比
type Mix = [f32; 9];

fn only(i: usize) -> Mix {
    let mut m = [0.0; 9];
    m[i] = 1.0;
    m
}

fn mix(a: Mix, b: Mix, t: f32) -> Mix {
    std::array::from_fn(|i| a[i] * (1.0 - t) + b[i] * t)
}

/// 縦横 `n` 倍したときの、`labels` ごとの被覆率。`differs` は 2 色を別の色とみなすか
pub(super) fn omniscale(
    src: &[u8],
    w: usize,
    h: usize,
    n: usize,
    labels: &[u8],
    differs: &dyn Fn(u8, u8) -> bool,
) -> Vec<Vec<f32>> {
    let nw = n * w;
    let mut out: Vec<Vec<f32>> = labels.iter().map(|_| vec![0.0; nw * n * h]).collect();
    for y in 0..n * h {
        for x in 0..nw {
            // 左上の四半分だけを計算し、ほかは座標を反転する。真ん中のマスは両側の平均
            let halves = |c: usize| {
                let (k, p) = (c % n, ((c % n) as f32 + 0.5) / n as f32);
                match (2 * k + 1).cmp(&n) {
                    Ordering::Less => [(1, p, 1.0), (1, p, 0.0)],
                    Ordering::Equal => [(1, 0.5, 0.5), (-1, 0.5, 0.5)],
                    Ordering::Greater => [(-1, 1.0 - p, 1.0), (-1, 1.0 - p, 0.0)],
                }
            };
            for (ox, px, kx) in halves(x) {
                for (oy, py, ky) in halves(y).into_iter().filter(|h| h.2 * kx > 0.0) {
                    let g = |dx: isize, dy: isize| {
                        super::smooth::at(src, w, h, (x / n) as isize + ox * dx, (y / n) as isize + oy * dy)
                    };
                    let weights = sample(&g, px, py, n, differs);
                    for (i, m) in weights.into_iter().enumerate().filter(|(_, m)| *m > 0.0) {
                        let v = g(i as isize % 3 - 1, i as isize / 3 - 1);
                        if let Some(k) = labels.iter().position(|&l| l == v) {
                            out[k][y * nw + x] += m * kx * ky;
                        }
                    }
                }
            }
        }
    }
    out
}

fn sample(g: &dyn Fn(isize, isize) -> u8, px: f32, py: f32, n: usize, differs: &dyn Fn(u8, u8) -> bool) -> Mix {
    let c: [u8; 9] = std::array::from_fn(|i| g(i as isize % 3 - 1, i as isize / 3 - 1));
    let own = c[4];
    let mut pattern = 0u32;
    for (bit, i) in [0, 1, 2, 3, 5, 6, 7, 8].into_iter().enumerate() {
        pattern |= (differs(c[i], own) as u32) << bit;
    }
    let any = |t: &[(u32, u32)]| t.iter().any(|&(m, r)| pattern & m == r);
    let [w0, w1, w3, w4] = [0, 1, 3, 4].map(only);
    let split = differs(c[3], c[1]);
    let pixel = std::f32::consts::SQRT_2 / n as f32;

    // 角の外側の色
    let outside = || {
        if differs(c[0], c[1]) || differs(c[0], c[3]) {
            mix(w1, w3, py - px + 0.5)
        } else {
            let mut m = [0.0; 9];
            (m[1], m[0], m[3]) = (0.375, 0.25, 0.375);
            mix(mix(m, w3, py * 2.0), w1, px * 2.0)
        }
    };
    // dist が edge より手前なら near、奥なら far。境目は幅 width でぼかす
    let edge = |dist: f32, edge: f32, width: f32, near: &dyn Fn() -> Mix, far: Mix| {
        let t = (dist - edge) / width + 0.5;
        if t >= 1.0 { far } else { mix(near(), far, t.max(0.0)) }
    };
    let steep = pixel * 5f32.sqrt();

    let flat_x: &[(u32, u32)] = &[(0xBF, 0x37), (0xDB, 0x13)];
    let flat_y: &[(u32, u32)] = &[(0xDB, 0x49), (0xEF, 0x6D)];
    if any(flat_x) && differs(c[1], c[5]) {
        return mix(w4, w3, 0.5 - px);
    }
    if any(flat_y) && differs(c[7], c[3]) {
        return mix(w4, w1, 0.5 - py);
    }
    if split && any(&[(0x0B, 0x0B), (0xFE, 0x4A), (0xFE, 0x1A)]) {
        return w4;
    }
    #[rustfmt::skip]
    let corner_only: &[(u32, u32)] = &[
        (0x6F, 0x2A), (0x5B, 0x0A), (0xBF, 0x3A), (0xDF, 0x5A), (0x9F, 0x8A), (0xCF, 0x8A), (0xEF, 0x4E),
        (0x3F, 0x0E), (0xFB, 0x5A), (0xBB, 0x8A), (0x7F, 0x5A), (0xAF, 0x8A), (0xEB, 0x8A),
    ];
    if split && any(corner_only) {
        return mix(w4, mix(w4, w0, 0.5 - px), 0.5 - py);
    }
    if any(&[(0x0B, 0x08)]) {
        let mut m = [0.0; 9];
        (m[0], m[1], m[4]) = (0.375, 0.25, 0.375);
        return mix(mix(m, mix(w4, w1, 0.5), px * 2.0), w4, py * 2.0);
    }
    if any(&[(0x0B, 0x02)]) {
        let mut m = [0.0; 9];
        (m[0], m[3], m[4]) = (0.375, 0.25, 0.375);
        return mix(mix(m, mix(w4, w3, 0.5), py * 2.0), w4, px * 2.0);
    }
    if any(&[(0x2F, 0x2F)]) {
        // 円弧: 中心から 0.5 より遠い側が外
        let dist = (px - 0.5).hypot(py - 0.5);
        return edge(-dist, -0.5, pixel, &outside, w4);
    }
    if any(flat_x) {
        return edge(px - 2.0 * py, 0.0, steep, &|| mix(w3, w4, px + 0.5), w1);
    }
    if any(flat_y) {
        // 原典は px で混ぜているが、上の場合と縦横対称になるよう py にした
        return edge(py - 2.0 * px, 0.0, steep, &|| mix(w1, w4, py + 0.5), w3);
    }
    if any(&[(0xBF, 0x8F), (0x7E, 0x0E)]) {
        return edge(px + 2.0 * py, 1.0, steep, &outside, w4);
    }
    if any(&[(0x7E, 0x2A), (0xEF, 0xAB)]) {
        return edge(py + 2.0 * px, 1.0, steep, &outside, w4);
    }
    if any(&[(0x1B, 0x03), (0x4F, 0x43), (0x8B, 0x83), (0x6B, 0x43)]) {
        return mix(w4, w3, 0.5 - px);
    }
    if any(&[(0x4B, 0x09), (0x8B, 0x89), (0x1F, 0x19), (0x3B, 0x19)]) {
        return mix(w4, w1, 0.5 - py);
    }
    if any(&[(0xFB, 0x6A), (0x6F, 0x6E), (0x3F, 0x3E), (0xFB, 0xFA), (0xDF, 0xDE), (0xDF, 0x1E)]) {
        return mix(w4, w0, (1.0 - px - py) / 2.0);
    }
    #[rustfmt::skip]
    let diagonal: &[(u32, u32)] = &[
        (0x4F, 0x4B), (0x9F, 0x1B), (0x2F, 0x0B), (0xBE, 0x0A), (0xEE, 0x0A), (0x7E, 0x0A), (0xEB, 0x4B), (0x3B, 0x1B),
    ];
    if any(diagonal) {
        return edge(px + py, 0.5, pixel, &outside, w4);
    }
    if any(&[(0x0B, 0x01)]) {
        return mix(mix(w4, w3, 0.5 - px), mix(w1, mix(w1, w3, 0.5), 0.5 - px), 0.5 - py);
    }
    if any(&[(0x0B, 0x00)]) {
        return mix(mix(w4, w3, 0.5 - px), mix(w1, w0, 0.5 - px), 0.5 - py);
    }
    // 残りは、もう一回り外のドットまで見て、少ない方の色の線をつなぐ
    let far = [(-2, -2), (-1, -2), (0, -2), (1, -2), (-2, -1), (-2, 0), (-2, 1)];
    let others = pattern.count_ones() as usize + far.iter().filter(|&&(x, y)| differs(g(x, y), own)).count();
    if others <= 7 { edge(px + py, 0.5, pixel, &|| mix(w1, w3, py - px + 0.5), w4) } else { w4 }
}
