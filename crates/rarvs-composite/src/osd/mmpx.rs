//! MMPX (Style-Preserving Pixel Art Magnification)。2 倍、色を混ぜない。
//!
//! 原典: <https://casual-effects.com/research/McGuire2021PixelArt/>
//! Copyright 2020 Morgan McGuire & Mara Gagiu. MIT License (全文は THIRD_PARTY_NOTICES.md)。
//! 色番号の格子に合わせて書き直した。輝度の比べ合いには色番号を使う (0 = 透明がいちばん暗い)。

/// `src` は色番号の格子 (範囲外は透明)
pub(super) fn mmpx(src: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0; 4 * w * h];
    for y in 0..h {
        for x in 0..w {
            let g = |dx: isize, dy: isize| super::smooth::at(src, w, h, x as isize + dx, y as isize + dy);
            let cell = pixel(&g);
            let i = 2 * y * 2 * w + 2 * x;
            out[i..i + 2].copy_from_slice(&cell[..2]);
            out[i + 2 * w..i + 2 * w + 2].copy_from_slice(&cell[2..]);
        }
    }
    out
}

/// 1 ドットを左上・右上・左下・右下に分けた色
#[allow(clippy::many_single_char_names)]
fn pixel(g: &dyn Fn(isize, isize) -> u8) -> [u8; 4] {
    let (a, b, c) = (g(-1, -1), g(0, -1), g(1, -1));
    let (d, e, f) = (g(-1, 0), g(0, 0), g(1, 0));
    let (gg, h, i) = (g(-1, 1), g(0, 1), g(1, 1));
    let [mut j, mut k, mut l, mut m] = [e; 4];
    if [a, b, c, d, f, gg, h, i].iter().all(|&v| v == e) {
        return [e; 4];
    }
    let (p, q, r, s) = (g(0, -2), g(-2, 0), g(2, 0), g(0, 2));
    let all = |v: u8, o: &[u8]| o.iter().all(|&x| x == v);
    let none = |v: u8, o: &[u8]| o.iter().all(|&x| x != v);
    let any = |v: u8, o: &[u8]| o.contains(&v);

    // 1:1 の斜め
    if d == b && d != h && d != f && (e >= d || e == a) && any(e, &[a, c, gg]) && (e < d || a != d || e != p || e != q) {
        j = d;
    }
    if b == f && b != d && b != h && (e >= b || e == c) && any(e, &[a, c, i]) && (e < b || c != b || e != p || e != r) {
        k = b;
    }
    if h == d && h != f && h != b && (e >= h || e == gg) && any(e, &[a, gg, i]) && (e < h || gg != h || e != s || e != q) {
        l = h;
    }
    if f == h && f != b && f != d && (e >= f || e == i) && any(e, &[c, gg, i]) && (e < f || i != h || e != r || e != s) {
        m = f;
    }

    // 線の交わり
    if e != f && all(e, &[c, i, d, q]) && all(f, &[b, h]) && f != g(3, 0) {
        (k, m) = (f, f);
    }
    if e != d && all(e, &[a, gg, f, r]) && all(d, &[b, h]) && d != g(-3, 0) {
        (j, l) = (d, d);
    }
    if e != h && all(e, &[gg, i, b, p]) && all(h, &[d, f]) && h != g(0, 3) {
        (l, m) = (h, h);
    }
    if e != b && all(e, &[a, c, h, s]) && all(b, &[d, f]) && b != g(0, -3) {
        (j, k) = (b, b);
    }
    // 明るい三角形の先
    if b < e && all(e, &[gg, h, i, s]) && none(e, &[a, d, c, f]) {
        (j, k) = (b, b);
    }
    if h < e && all(e, &[a, b, c, p]) && none(e, &[d, gg, i, f]) {
        (l, m) = (h, h);
    }
    if f < e && all(e, &[a, d, gg, q]) && none(e, &[b, c, i, h]) {
        (k, m) = (f, f);
    }
    if d < e && all(e, &[c, f, i, r]) && none(e, &[b, a, gg, h]) {
        (j, l) = (d, d);
    }

    // 2:1 と 1:2 の斜め
    if h != b {
        if none(h, &[a, e, c]) {
            if all(h, &[gg, f, r]) && none(h, &[d, g(2, -1)]) {
                l = m;
            }
            if all(h, &[i, d, q]) && none(h, &[f, g(-2, -1)]) {
                m = l;
            }
        }
        if none(b, &[i, gg, e]) {
            if all(b, &[a, f, r]) && none(b, &[d, g(2, 1)]) {
                j = k;
            }
            if all(b, &[c, d, q]) && none(b, &[f, g(-2, 1)]) {
                k = j;
            }
        }
    }
    if f != d {
        if none(d, &[i, e, c]) {
            if all(d, &[a, h, s]) && none(d, &[b, g(1, 2)]) {
                j = l;
            }
            if all(d, &[gg, b, p]) && none(d, &[h, g(1, -2)]) {
                l = j;
            }
        }
        if none(f, &[e, a, gg]) {
            if all(f, &[c, h, s]) && none(f, &[b, g(-1, 2)]) {
                k = m;
            }
            if all(f, &[i, b, p]) && none(f, &[h, g(-1, -2)]) {
                m = k;
            }
        }
    }
    [j, k, l, m]
}
