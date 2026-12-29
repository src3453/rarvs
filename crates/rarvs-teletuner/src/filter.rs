//! 受信機の音声出力のフィルター。

use std::f64::consts::PI;

/// 谷のある 2 次のローパスと、1 次のローパスの縦続
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// 谷の周波数 [Hz]
    pub zero_hz: f64,
    pub pole_hz: f64,
    pub q: f64,
    /// 1 次のほうの遮断周波数 [Hz]
    pub lowpass_hz: f64,
}

#[derive(Clone, Copy, Default)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    /// (b0 + b1 s + b2 s²) / (a0 + a1 s + a2 s²) を双一次変換する。s の単位は 2 × サンプルレート
    fn new(b: [f64; 3], a: [f64; 3]) -> Self {
        let z = |c: [f64; 3]| [c[0] + c[1] + c[2], 2.0 * (c[0] - c[2]), c[0] - c[1] + c[2]];
        let (b, a) = (z(b), z(a));
        Biquad { b: b.map(|v| v / a[0]), a: [a[1] / a[0], a[2] / a[0]], z: [0.0; 2] }
    }

    fn next(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z = [self.b[1] * x - self.a[0] * y + self.z[1], self.b[2] * x - self.a[1] * y];
        y
    }
}

pub struct Filter([Biquad; 2]);

impl Filter {
    pub fn new(s: Shape, rate: f64) -> Self {
        // 双一次変換で縮む分を先に直す
        let w = |hz: f64| (PI * hz / rate).tan();
        let (z, p, l) = (w(s.zero_hz), w(s.pole_hz), w(s.lowpass_hz));
        let gain = (p / z).powi(2);
        Filter([
            Biquad::new([z * z * gain, 0.0, gain], [p * p, p / s.q, 1.0]),
            Biquad::new([l, 0.0, 0.0], [l, 1.0, 0.0]),
        ])
    }

    pub fn next(&mut self, x: f32) -> f32 {
        self.0.iter_mut().fold(f64::from(x), |v, b| b.next(v)) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gain_db(hz: f64) -> f64 {
        let shape = Shape { zero_hz: 5970.0, pole_hz: 4560.0, q: 0.73, lowpass_hz: 3290.0 };
        let mut f = Filter::new(shape, 48_000.0);
        let y = (0..48_000).map(|i| f.next((2.0 * PI * hz * f64::from(i) / 48_000.0).sin() as f32));
        let e: f32 = y.skip(24_000).map(|v| v * v).sum();
        10.0 * (f64::from(e) / 12_000.0).log10()
    }

    #[test]
    fn passes_low_and_notches() {
        assert!(gain_db(100.0).abs() < 0.1);
        assert!((-14.0..-7.0).contains(&gain_db(4000.0)), "{}", gain_db(4000.0));
        assert!(gain_db(5970.0) < -60.0);
        assert!((-30.0..-10.0).contains(&gain_db(10_000.0)), "{}", gain_db(10_000.0));
    }
}
