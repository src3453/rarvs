//! What a hit on the camcorder does to the recording.
//!
//! The tape jumps off the drum for a moment, which leaves noise in uneven
//! bands. Then the servos of the drum and the capstan find their speed again:
//! the picture wavers sideways and up and down, and the bar of the missed track
//! runs through it. A digital tape loses blocks instead.

use rarvs_core::rng::Rng;
use rarvs_ntsc::Params;

/// Time for the tape to lie on the drum again, after the weakest and the hardest hit [s].
const LIFT: (f32, f32) = (0.05, 0.16);
/// The same for the servos.
const SERVO: (f32, f32) = (0.15, 0.45);
/// Below this nothing is left to see.
const END: f32 = 0.03;
/// Height of the bands where the tape lies on or is off the drum [lines of a field].
const BAND: f32 = 14.0;
/// Height of the bar of the missed track, and its way [lines, lines / s].
const BAR: f32 = 26.0;
const BAR_SPEED: f32 = 420.0;
/// Signal that is left where the tape is off.
const LEAST: f32 = 0.02;

pub struct Shock {
    rng: Rng,
    /// Of the hit that is dying away, 0..1.
    strength: f32,
    /// How long it takes to die away, 1 = as designed.
    time: f32,
    lift: f32,
    servo: f32,
    bar: f32,
    /// Phase of the wavering, and its direction.
    swing: f32,
    side: f32,
}

fn between((a, b): (f32, f32), t: f32) -> f32 {
    a + (b - a) * t
}

impl Shock {
    pub fn new(seed: u64) -> Self {
        Self { rng: Rng::new(seed ^ 0x5110_C4ED), strength: 0.0, time: 1.0, lift: 0.0, servo: 0.0, bar: 0.0, swing: 0.0, side: 1.0 }
    }

    /// `strength` in 0..1; `time` is a factor for how long it lasts. A weaker hit
    /// than what is left of the last one changes nothing.
    pub fn hit(&mut self, strength: f32, time: f32) {
        let strength = if strength.is_finite() { strength.clamp(0.0, 1.0) } else { 0.0 };
        if strength < END || strength <= self.servo {
            return;
        }
        (self.strength, self.lift, self.servo) = (strength, strength, strength);
        self.time = if time.is_finite() { time.clamp(0.1, 10.0) } else { 1.0 };
        self.bar = self.rng.uniform() * 0.5;
        self.swing = 0.0;
        self.side = if self.rng.uniform() < 0.5 { -1.0 } else { 1.0 };
    }

    pub fn active(&self) -> bool {
        self.servo > 0.0
    }

    /// For the next field, `dt` seconds after the last: the parameters with the
    /// disturbance, and the signal that the head gets in each line (1 = all).
    pub fn disturb(&mut self, base: &Params, lines: usize, dt: f32) -> (Params, Vec<f32>) {
        let (lift, servo) = (self.lift, self.servo);
        let mut p = base.clone();

        let t = &mut p.transport;
        let sway = self.side * (std::f32::consts::TAU * self.swing).cos();
        t.jitter_samples += 5.0 * lift + 1.2 * servo;
        t.skew_samples += 45.0 * servo * sway;
        t.wow_samples += 7.0 * servo;
        t.vertical_jitter += 7.0 * lift * lift;
        p.tape.dropout_rate += 0.03 * lift;
        p.dv.error_rate = (p.dv.error_rate + 0.5 * lift + 0.02 * servo).min(1.0);
        // Some of it is taken for good and shown.
        p.dv.ecc_miss = (p.dv.ecc_miss + 0.3 * lift).min(1.0);
        p.dv.burst_rate += 90.0 * lift;

        let mut signal = Vec::with_capacity(lines);
        let (mut from, mut to) = (self.rng.uniform(), self.rng.uniform());
        let bar = self.bar * lines as f32;
        for l in 0..lines {
            let at = (l as f32 / BAND).fract();
            if l > 0 && l % BAND as usize == 0 {
                (from, to) = (to, self.rng.uniform());
            }
            let uneven = from + (to - from) * at * at * (3.0 - 2.0 * at);
            let off = (lift * (0.45 + 1.1 * uneven)).min(1.0);
            let d = (l as f32 - bar) / BAR;
            let missed = (1.6 * servo).min(0.95) * (-2.0 * d * d).exp();
            signal.push(((1.0 - off) * (1.0 - missed)).max(LEAST));
        }

        self.lift *= (-dt / (between(LIFT, self.strength) * self.time)).exp();
        self.servo *= (-dt / (between(SERVO, self.strength) * self.time)).exp();
        self.bar = (self.bar + BAR_SPEED * dt / lines.max(1) as f32).fract();
        self.swing += 3.5 * dt;
        if self.servo < END {
            (self.lift, self.servo) = (0.0, 0.0);
        }
        (p, signal)
    }
}
