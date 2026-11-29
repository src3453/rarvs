//! 準定輝度処理（§3.2.1, §3.2.8, Fig.5〜8）。
//!
//! 処理順: R,G,B → 逆ガンマ（線形化）→ 伝送マトリクス → C 伝送ガンマ → MUSE エンコード → YM 伝送ガンマ。
//! YM の伝送ガンマはサブサンプリングの後段、C の伝送ガンマは前段に置かれる。

/// 逆ガンマ y = A (x − B)^2.2 + C の定数。(0,0)・(1,1) を通り、両端の傾き比が 1:5 になる条件から解いた値。
pub const INV_GAMMA_A: f64 = 0.541579;
/// 逆ガンマの定数 B。
pub const INV_GAMMA_B: f64 = -0.354155;
/// 逆ガンマの定数 C。
pub const INV_GAMMA_C: f64 = -0.055193;
/// 逆ガンマの指数。
pub const INV_GAMMA_EXP: f64 = 2.2;

/// ガンマ補正済みの値 x（0〜1）を線形光に戻す（Fig.6）。x < B は B に丸める。
pub fn inverse_gamma(x: f32) -> f32 {
    let d = (x as f64 - INV_GAMMA_B).max(0.0);
    (INV_GAMMA_A * d.powf(INV_GAMMA_EXP) + INV_GAMMA_C) as f32
}

/// [`inverse_gamma`] の逆（線形光 → ガンマ補正済み）。デコーダ出力側で使う。
pub fn gamma(y: f32) -> f32 {
    let d = ((y as f64 - INV_GAMMA_C) / INV_GAMMA_A).max(0.0);
    (d.powf(1.0 / INV_GAMMA_EXP) + INV_GAMMA_B) as f32
}

/// 伝送マトリクスの係数（§3.2.8）。SMPTE 240M とは異なる。
pub const YM_R: f32 = 0.294;
/// YM の G 係数。
pub const YM_G: f32 = 0.588;
/// YM の B 係数。
pub const YM_B: f32 = 0.118;

/// 伝送マトリクスの出力。値はいずれも線形光。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ymc {
    /// 輝度 YM。
    pub ym: f32,
    /// R − YM。
    pub r_ym: f32,
    /// B − YM。
    pub b_ym: f32,
}

/// 伝送する B−YM の縮小率。受信側の逆マトリクス B = YM + (5/4)(B−YM) から、送る値は (B−YM) × 4/5 になる。
///
/// このとき G の厳密な係数は (0.118/0.588)·(5/4) ≈ 0.2509 で、逆マトリクスの ¼ はその近似になる。
pub const B_YM_SCALE: f32 = 0.8;

/// 線形 R,G,B → YM, R−YM, (B−YM)×4/5。
pub fn matrix(r: f32, g: f32, b: f32) -> Ymc {
    let ym = YM_R * r + YM_G * g + YM_B * b;
    Ymc { ym, r_ym: r - ym, b_ym: B_YM_SCALE * (b - ym) }
}

/// 受信側の逆マトリクス（§3.2.8）。G = YM − ¼(B−YM) − ½(R−YM)。
pub fn inverse_matrix(c: Ymc) -> [f32; 3] {
    let r = c.ym + c.r_ym;
    let b = c.ym + 1.25 * c.b_ym;
    let g = c.ym - 0.25 * c.b_ym - 0.5 * c.r_ym;
    [r, g, b]
}

/// YM 伝送ガンマ（Fig.7）。入力 x（線形 YM、0〜1）から出力 y を求める。x = (3/5) y² + (2/5) y を y について解く。
///
/// x < 0 の範囲は規格に記述がないため、原点での傾き（5/2）で直線延長する。
pub fn ym_transmission_gamma(x: f32) -> f32 {
    if x <= 0.0 {
        2.5 * x
    } else {
        let x = x as f64;
        (((0.16 + 2.4 * x).sqrt() - 0.4) / 1.2) as f32
    }
}

/// [`ym_transmission_gamma`] の逆（デコーダ側）。
pub fn ym_inverse_transmission_gamma(y: f32) -> f32 {
    if y <= 0.0 { 0.4 * y } else { 0.6 * y * y + 0.4 * y }
}

/// C 伝送ガンマの区切り点 A（Fig.8）。
pub const C_GAMMA_KNEE_A: f64 = 1.0 / 24.0;
/// C 伝送ガンマの区切り点 B（Fig.8）。
pub const C_GAMMA_KNEE_B: f64 = 1.0 / 8.0;

fn c_gamma_pos(x: f64) -> f64 {
    if x <= C_GAMMA_KNEE_A {
        5.0 / 3.0 * x
    } else if x <= C_GAMMA_KNEE_B {
        -48.0 / 11.0 * x * x + 67.0 / 33.0 * x - 1.0 / 132.0
    } else {
        31.0 / 33.0 * x + 2.0 / 33.0
    }
}

fn c_gamma_pos_inv(y: f64) -> f64 {
    let ya = c_gamma_pos(C_GAMMA_KNEE_A);
    let yb = c_gamma_pos(C_GAMMA_KNEE_B);
    if y <= ya {
        0.6 * y
    } else if y <= yb {
        // −(48/11)x² + (67/33)x − (1/132 + y) = 0 の小さい方の根（区間 A–B は単調増加側）
        let a = 48.0 / 11.0;
        let b = 67.0 / 33.0;
        let c = 1.0 / 132.0 + y;
        (b - (b * b - 4.0 * a * c).max(0.0).sqrt()) / (2.0 * a)
    } else {
        (y - 2.0 / 33.0) * 33.0 / 31.0
    }
}

/// C 伝送ガンマ（Fig.8）。フルスケールの半分を 1 に正規化した色差信号に適用する。原点対称。
pub fn c_transmission_gamma(x: f32) -> f32 {
    let v = c_gamma_pos((x as f64).abs());
    (v.copysign(x as f64)) as f32
}

/// [`c_transmission_gamma`] の逆（デコーダ側）。
pub fn c_inverse_transmission_gamma(y: f32) -> f32 {
    let v = c_gamma_pos_inv((y as f64).abs());
    (v.copysign(y as f64)) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inv_gamma_slope(x: f64) -> f64 {
        INV_GAMMA_A * INV_GAMMA_EXP * (x - INV_GAMMA_B).powf(INV_GAMMA_EXP - 1.0)
    }

    #[test]
    fn inverse_gamma_constants_satisfy_conditions() {
        assert!(inverse_gamma(0.0).abs() < 1e-5);
        assert!((inverse_gamma(1.0) - 1.0).abs() < 1e-5);
        let ratio = inv_gamma_slope(1.0) / inv_gamma_slope(0.0);
        assert!((ratio - 5.0).abs() < 1e-3, "slope ratio {ratio}");
    }

    #[test]
    fn gamma_round_trip() {
        for i in 0..=100 {
            let x = i as f32 / 100.0;
            assert!((gamma(inverse_gamma(x)) - x).abs() < 1e-5);
        }
    }

    #[test]
    fn matrix_round_trip_and_white() {
        let w = matrix(1.0, 1.0, 1.0);
        assert!((w.ym - 1.0).abs() < 1e-6 && w.r_ym.abs() < 1e-6 && w.b_ym.abs() < 1e-6);
        for &(r, g, b) in &[(1.0, 0.0, 0.0), (0.0, 1.0, 0.0), (0.0, 0.0, 1.0), (0.3, 0.7, 0.2)] {
            let [r2, g2, b2] = inverse_matrix(matrix(r, g, b));
            // G は ¼ ≈ 0.2509 の近似分だけずれる（|B−YM| ≤ 1 で 1e-3 未満）
            assert!((r2 - r).abs() < 1e-5 && (g2 - g).abs() < 1e-3 && (b2 - b).abs() < 1e-5, "{r2} {g2} {b2}");
        }
    }

    #[test]
    fn ym_transmission_gamma_endpoints_and_round_trip() {
        assert_eq!(ym_transmission_gamma(0.0), 0.0);
        assert!((ym_transmission_gamma(1.0) - 1.0).abs() < 1e-6);
        for i in -20..=100 {
            let x = i as f32 / 100.0;
            assert!((ym_inverse_transmission_gamma(ym_transmission_gamma(x)) - x).abs() < 1e-5);
        }
    }

    #[test]
    fn c_gamma_is_continuous_in_value_and_slope() {
        let eps = 1e-7;
        for knee in [C_GAMMA_KNEE_A, C_GAMMA_KNEE_B] {
            let lo = c_gamma_pos(knee - eps);
            let hi = c_gamma_pos(knee + eps);
            assert!((lo - hi).abs() < 1e-6, "value jump at {knee}");
            let slope_lo = (c_gamma_pos(knee - eps) - c_gamma_pos(knee - 2.0 * eps)) / eps;
            let slope_hi = (c_gamma_pos(knee + 2.0 * eps) - c_gamma_pos(knee + eps)) / eps;
            assert!((slope_lo - slope_hi).abs() < 1e-3, "slope jump at {knee}");
        }
        assert!((c_gamma_pos(C_GAMMA_KNEE_A) - 5.0 / 72.0).abs() < 1e-12);
        assert!((c_gamma_pos(1.0) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn c_gamma_round_trip_and_odd_symmetry() {
        for i in -200..=200 {
            let x = i as f32 / 200.0;
            let y = c_transmission_gamma(x);
            assert_eq!(c_transmission_gamma(-x), -y);
            assert!((c_inverse_transmission_gamma(y) - x).abs() < 1e-6, "x={x}");
        }
    }
}
