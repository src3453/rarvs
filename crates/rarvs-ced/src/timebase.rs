//! 時間軸: 芯ずれと反りによる針の前後動、それを打ち消すアームストレッチャー。
//!
//! アームストレッチャーは、針のアームを溝の方向に動かすスピーカー型のモーター (共振 60 Hz 付近) で、
//! 再生した水平同期の周期の誤差から 2–200 Hz を負帰還で補正する。
//! ```text
//!               s²                    ωr²               1 + s/ωz
//! L(s) = K ─────────────────── · ─────────────────── · ───────── · e^{-s·132 µs}
//!          s² + (ωa/Qa) s + ωa²   s² + (ωr/Qr) s + ωr²   1 + s/ωp
//! ```
//! 定数は RCA Review 39-1 (1978) の図 8 の誤差伝達特性 (8 Hz で -27 dB、30 Hz で -18 dB、
//! 62 Hz で -26 dB、180 Hz で +4.5 dB) に 3 dB 以内で合うように当てはめた。

use crate::format::line_time;
use rarvs_core::timing::Standard;
use std::f64::consts::{PI, TAU};

const K: f64 = 6.854;
const LOW_HZ: f64 = 6.557;
const LOW_Q: f64 = 8.0;
const MOTOR_HZ: f64 = 60.03;
const MOTOR_Q: f64 = 2.293;
const LEAD_HZ: f64 = 307.8;
const LAG_HZ: f64 = 5000.0;
/// 誤差の検出 (1 ライン) と駆動の遅れ [ライン]
const DELAY: usize = 2;
/// 針のアームの高さと長さの比 (1.4 cm / 8.4 cm)。反りの上下動がこの比で前後動になる。
pub const ARM_SLOPE: f64 = 1.4 / 8.4;
/// 針を降ろしてから落ち着くまでの助走 [s]。
const SETTLE_S: f64 = 3.0;

#[derive(Clone, Copy, Default, Debug)]
struct Section {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Section {
    /// アナログの `(n0 + n1 s + n2 s²) / (d0 + d1 s + d2 s²)` を双一次変換する。
    fn new(n: [f64; 3], d: [f64; 3], fs: f64) -> Self {
        let c = 2.0 * fs;
        let map = |p: [f64; 3]| {
            let (a, b, d) = (p[2] * c * c, p[1] * c, p[0]);
            [a + b + d, 2.0 * d - 2.0 * a, a - b + d]
        };
        let (n, d) = (map(n), map(d));
        Self { b: n.map(|v| v / d[0]), a: [d[1] / d[0], d[2] / d[0]], ..Default::default() }
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1] - self.a[0] * self.y[0] - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

#[derive(Clone, Copy, Debug)]
struct Loop {
    sections: [Section; 3],
    delay: [f64; DELAY],
}

impl Loop {
    fn new(fs: f64) -> Self {
        let w = |hz: f64| TAU * hz;
        let (wa, wr) = (w(LOW_HZ), w(MOTOR_HZ));
        Self {
            sections: [
                Section::new([0.0, 0.0, K], [wa * wa, wa / LOW_Q, 1.0], fs),
                Section::new([wr * wr, 0.0, 0.0], [wr * wr, wr / MOTOR_Q, 1.0], fs),
                Section::new([1.0, 1.0 / w(LEAD_HZ), 0.0], [1.0, 1.0 / w(LAG_HZ), 0.0], fs),
            ],
            delay: [0.0; DELAY],
        }
    }

    /// 針の前後動 `d` を入れて、補正後に残る誤差を返す。
    fn step(&mut self, d: f64) -> f64 {
        let error = d - self.sections.iter_mut().fold(self.delay[DELAY - 1], |x, s| s.run(x));
        self.delay.rotate_right(1);
        self.delay[0] = error;
        error
    }
}

/// 1 回転に 1 回の揺れの形。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wobble {
    /// 芯ずれの振幅と反りの振幅 [m]
    pub eccentric_m: f64,
    pub warp_m: f64,
    /// 位相 [周]
    pub eccentric_phase: f64,
    pub warp_phase: f64,
}

impl Wobble {
    /// 番組の先頭から `rev` 回転したところでの針の遅れ [s]。
    pub fn delay(&self, rev: f64, velocity: f64) -> f64 {
        let u = rev.fract();
        let ecc = self.eccentric_m * (TAU * (u + self.eccentric_phase)).sin();
        // 反りは 1 回転に 2 山が普通
        let warp = self.warp_m * ARM_SLOPE * (TAU * (2.0 * u + self.warp_phase)).sin();
        (ecc + warp) / velocity
    }
}

#[derive(Default)]
pub struct TimeBase {
    state: Option<Loop>,
}

/// 1 フィールドぶんの条件。
pub struct Span {
    /// 先頭のラインの、番組の先頭からの回転数
    pub rev: f64,
    pub rev_per_line: f64,
    pub velocity: f64,
    pub lines: usize,
    /// 次のフィールドの先頭になるライン
    pub handover: usize,
}

impl TimeBase {
    pub fn reset(&mut self) {
        self.state = None;
    }

    /// 各ラインの先頭での (針の前後動, 補正後の残り) [s]。
    pub fn run(&mut self, s: &Standard, wobble: &Wobble, corrected: bool, span: &Span, raw: &mut Vec<f64>, left: &mut Vec<f64>) {
        raw.clear();
        raw.extend((0..span.lines).map(|l| wobble.delay(span.rev + l as f64 * span.rev_per_line, span.velocity)));
        left.clear();
        if !corrected {
            self.state = None;
            left.extend_from_slice(raw);
            return;
        }
        let mut lp = self.state.unwrap_or_else(|| {
            let mut lp = Loop::new(1.0 / line_time(s));
            let n = (SETTLE_S / line_time(s)) as usize;
            for i in 0..n {
                let fade = 0.5 - 0.5 * (PI * (i as f64 / (0.4 * n as f64)).min(1.0)).cos();
                let rev = span.rev - (n - i) as f64 * span.rev_per_line;
                lp.step(fade * wobble.delay(rev.rem_euclid(1.0), span.velocity));
            }
            lp
        });
        for (l, &d) in raw.iter().enumerate() {
            if l == span.handover {
                self.state = Some(lp);
            }
            left.push(lp.step(d));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rarvs_core::timing::NTSC;

    /// 図 8 の読み取り値。2.2 Hz の山は減衰が遅いので 8 Hz から上を見る
    #[test]
    fn error_transfer_follows_the_published_curve() {
        let fs = 1.0 / line_time(&NTSC);
        for (hz, want) in [(8.0, -27.0), (30.0, -18.0), (62.0, -26.0), (130.0, 0.0), (180.0, 4.5), (1000.0, 1.0)] {
            let mut lp = Loop::new(fs);
            let n = (6.0 * fs) as usize;
            let (mut a, mut b) = (0.0f64, 0.0f64);
            for i in 0..n {
                let t = i as f64 / fs;
                let e = lp.step((t / 2.0).min(1.0) * (TAU * hz * t).sin());
                if t >= 5.0 {
                    a += e * (TAU * hz * t).sin();
                    b += e * (TAU * hz * t).cos();
                }
            }
            let db = 20.0 * (2.0 * a.hypot(b) / fs).log10();
            assert!((db - want).abs() < 3.5, "{hz} Hz: {db:.1} dB, published {want}");
        }
    }

    #[test]
    fn residual_error_is_continuous_across_fields() {
        let w = Wobble { eccentric_m: 60e-6, warp_m: 0.1e-3, eccentric_phase: 0.2, warp_phase: 0.7 };
        let mut tb = TimeBase::default();
        let (mut raw, mut left) = (vec![], vec![]);
        let mut last: Option<f64> = None;
        let mut peak = 0f64;
        for f in 0..16 {
            let span = Span { rev: (f * 262) as f64 / 2100.0, rev_per_line: 1.0 / 2100.0, velocity: 5.0, lines: 264, handover: 262 };
            tb.run(&NTSC, &w, true, &span, &mut raw, &mut left);
            if let Some(v) = last {
                assert!((left[0] - v).abs() < 1e-12, "{} {v}", left[0]);
            }
            last = Some(left[262]);
            peak = left.iter().fold(peak, |m, v| m.max(v.abs()));
        }
        // 12 µs の芯ずれが 1 µs 以下に縮む
        assert!(peak < 1.5e-6 && peak > 0.05e-6, "{peak}");
    }
}
