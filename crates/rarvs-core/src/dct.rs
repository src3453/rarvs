//! Shared 8x8 orthonormal 2D DCT primitives used by DV and capture codecs.

use std::sync::OnceLock;

pub const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

fn dct_matrix() -> &'static [[f32; 8]; 8] {
    static M: OnceLock<[[f32; 8]; 8]> = OnceLock::new();
    M.get_or_init(|| {
        let mut m = [[0f32; 8]; 8];
        for (k, row) in m.iter_mut().enumerate() {
            let c = if k == 0 {
                (1.0f32 / 8.0).sqrt()
            } else {
                (2.0f32 / 8.0).sqrt()
            };
            for (n, v) in row.iter_mut().enumerate() {
                *v = c * ((2 * n + 1) as f32 * k as f32 * std::f32::consts::PI / 16.0).cos();
            }
        }
        m
    })
}

/// Orthonormal 2D forward DCT.
pub fn fdct(x: &[f32; 64]) -> [f32; 64] {
    let m = dct_matrix();
    let mut t = [0f32; 64];
    for r in 0..8 {
        for k in 0..8 {
            let mut s = 0.0;
            for n in 0..8 {
                s += m[k][n] * x[r * 8 + n];
            }
            t[r * 8 + k] = s;
        }
    }
    let mut y = [0f32; 64];
    for c in 0..8 {
        for k in 0..8 {
            let mut s = 0.0;
            for n in 0..8 {
                s += m[k][n] * t[n * 8 + c];
            }
            y[k * 8 + c] = s;
        }
    }
    y
}

/// Orthonormal 2D inverse DCT.
pub fn idct(y: &[f32; 64]) -> [f32; 64] {
    let m = dct_matrix();
    let mut t = [0f32; 64];
    for c in 0..8 {
        for n in 0..8 {
            let mut s = 0.0;
            for k in 0..8 {
                s += m[k][n] * y[k * 8 + c];
            }
            t[n * 8 + c] = s;
        }
    }
    let mut x = [0f32; 64];
    for r in 0..8 {
        for n in 0..8 {
            let mut s = 0.0;
            for k in 0..8 {
                s += m[k][n] * t[r * 8 + k];
            }
            x[r * 8 + n] = s;
        }
    }
    x
}
