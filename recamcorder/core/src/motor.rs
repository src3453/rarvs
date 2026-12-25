//! The zoom motor, played from a recording of a real camcorder.
//!
//! The recording (assets/zoom-motor.py) has only 1.4 s of an even run. So that
//! it does not repeat, the player jumps to another place in it now and then,
//! fading across with the whine in step. Its speed follows the motor.

use rarvs_core::rng::Rng;

/// 48 kHz, 16 bits, little endian
static RECORDING: &[u8] = include_bytes!("../assets/zoom_motor.raw");
const RECORDED_FS: f32 = 48000.0;
/// Loudest to rms is made up for, so the output has an rms of about 1.
const RMS: f32 = 0.271;
const LEN: usize = RECORDING.len() / 2;

/// Length of a fade, and how far a jump is shifted to meet the whine
/// (one period of its 410 Hz), in samples of the recording.
const FADE: f32 = 2400.0;
const SHIFT: usize = 118;
/// A jump lands at least this far from the end.
const LEAST: usize = 16000;

fn sample(i: usize) -> f32 {
    match RECORDING.get(i * 2..i * 2 + 2) {
        Some(b) => i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0,
        None => 0.0,
    }
}

fn at(position: f32) -> f32 {
    let i = position as usize;
    let f = position - i as f32;
    sample(i) + (sample(i + 1) - sample(i)) * f
}

pub struct Motor {
    now: f32,
    /// Where the next stretch begins; it plays along during the fade.
    next: f32,
    /// Position at which the fade to `next` begins.
    until: f32,
}

impl Motor {
    pub fn new(rng: &mut Rng) -> Self {
        let mut motor = Self { now: 0.0, next: 0.0, until: 0.0 };
        motor.plan(rng);
        motor
    }

    /// Chooses how far to play from here, and where to go on.
    fn plan(&mut self, rng: &mut Rng) {
        let last = LEN as f32 - FADE - 2.0;
        let shortest = (self.now + 8000.0).min(last);
        self.until = shortest + (last - shortest) * rng.uniform();
        let from = (rng.uniform() * (LEN - LEAST - SHIFT) as f32) as usize;
        let end = self.until as usize;
        // The shift at which both sound most alike.
        let alike = |shift: usize| (0..480).step_by(6).map(|i| sample(end + i) * sample(from + shift + i)).sum::<f32>();
        let mut best = (f32::MIN, 0);
        for shift in 0..SHIFT {
            let value = alike(shift);
            if value > best.0 {
                best = (value, shift);
            }
        }
        self.next = (from + best.1) as f32;
    }

    /// One sample at `fs` with the motor running at `speed` (0..1).
    pub fn process(&mut self, speed: f32, fs: f32, rng: &mut Rng) -> f32 {
        let step = (0.55 + 0.45 * speed) * RECORDED_FS / fs;
        let mut v = at(self.now);
        self.now += step;
        if self.now >= self.until {
            let fade = (self.now - self.until) / FADE;
            v += (at(self.next) - v) * fade.min(1.0);
            self.next += step;
            if fade >= 1.0 {
                self.now = self.next;
                self.plan(rng);
            }
        }
        v / RMS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_on_evenly_without_repeating() {
        let mut rng = Rng::new(5);
        let mut motor = Motor::new(&mut rng);
        let out: Vec<f32> = (0..48000 * 20).map(|_| motor.process(1.0, 48000.0, &mut rng)).collect();
        for part in out.chunks(4800) {
            let rms = (part.iter().map(|v| v * v).sum::<f32>() / part.len() as f32).sqrt();
            assert!((0.5..1.6).contains(&rms), "{rms}");
        }
        // No clicks where it jumps.
        let recorded = (1..LEN).map(|i| (sample(i) - sample(i - 1)).abs()).fold(0.0, f32::max) / RMS;
        assert!(out.windows(2).all(|w| (w[1] - w[0]).abs() <= recorded * 1.2));
    }
}
