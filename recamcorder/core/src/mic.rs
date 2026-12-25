//! The built-in microphone of a cheap camcorder.
//!
//! game sound (mono) → + wind pressure, bumps and zoom motor → capsule
//! overload → narrow, nasal response → preamp hiss → slow automatic level →
//! clipping. The wind is added in front of the capsule: when it overloads,
//! everything else it hears is crushed along with it.

use crate::motor::Motor;
use rarvs_core::filter::{Biquad, Cascade};
use rarvs_core::rng::Rng;
use std::f32::consts::TAU;

/// 1 = as designed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MicParams {
    pub wind: f32,
    /// How far the level control overshoots into clipping.
    pub clip: f32,
    /// Bumps, footsteps and the zoom motor heard through the body.
    pub handling: f32,
    pub hiss: f32,
}

impl Default for MicParams {
    fn default() -> Self {
        Self { wind: 1.0, clip: 1.0, handling: 1.0, hiss: 1.0 }
    }
}

/// What happens around the microphone.
#[derive(Clone, Copy, Debug, Default)]
pub struct MicInput {
    /// Air speed at the microphone [m/s].
    pub wind_mps: f32,
    /// Zoom motor speed (0..1).
    pub motor: f32,
    /// A knock on the body that happened just now (0..1).
    pub bump: f32,
}

/// Wind speed that drives the capsule to its limit on average [m/s].
const OVERLOAD_WIND: f32 = 8.5;
/// Slow quantities are updated once per this many samples.
const CONTROL: u32 = 32;
/// Level the automatic control aims for (fraction of full scale, average).
const AGC_TARGET: f32 = 0.2;
const AGC_MAX: f32 = 8.0;
const AGC_MIN: f32 = 0.12;

/// Random walk around 0 with unit rms, updated at the control rate.
#[derive(Clone, Copy)]
struct Drift {
    value: f32,
    k: f32,
}

impl Drift {
    fn new(hz: f32, fs: f32) -> Self {
        Self { value: 0.0, k: 1.0 - (-TAU * hz * CONTROL as f32 / fs).exp() }
    }

    fn next(&mut self, rng: &mut Rng) -> f32 {
        // Scaled so that the filtered noise keeps unit variance.
        self.value += self.k * (rng.normal() * ((2.0 - self.k) / self.k).sqrt() - self.value);
        self.value
    }
}

pub struct Mic {
    fs: f32,
    p: MicParams,
    rng: Rng,
    count: u32,
    // Wind
    wind: f32,
    gust: [Drift; 2],
    wind_level: f32,
    rumble: [f32; 2],
    rumble_k: f32,
    rumble_norm: f32,
    hiss_band: f32,
    // Body noise
    thump: [Biquad; 2],
    rattle: f32,
    motor: f32,
    zoom: Motor,
    // Electronics
    dc: Biquad,
    tone: [Biquad; 3],
    top: Cascade,
    level: f32,
    gain: f32,
    link: Link,
}

/// Sounds that reach the same microphone through different buffers are
/// processed apart, but there is only one automatic level control.
#[derive(Clone, Copy, Debug, Default)]
pub struct Link {
    /// Level of the other sounds, for the microphone that sets the gain.
    pub others: f32,
    /// Gain to use instead of an own one.
    pub gain: Option<f32>,
}

impl Mic {
    pub fn new(p: MicParams, fs: f32, seed: u64) -> Self {
        Self {
            fs,
            p,
            rng: Rng::new(seed ^ 0x3113_C0DE),
            count: 0,
            wind: 0.0,
            gust: [Drift::new(0.6, fs), Drift::new(5.0, fs)],
            wind_level: 0.0,
            rumble: [0.0; 2],
            rumble_k: 0.01,
            rumble_norm: 1.0,
            hiss_band: 0.0,
            thump: [Biquad::bandpass_at(85.0, 3.0, fs), Biquad::bandpass_at(240.0, 4.0, fs)],
            rattle: 0.0,
            motor: 0.0,
            zoom: Motor::new(&mut Rng::new(seed ^ 0x2003)),
            dc: Biquad::highpass_at(20.0, 0.707, fs),
            tone: [
                Biquad::highpass_at(130.0, 0.8, fs),
                Biquad::peaking_at(420.0, 0.8, -3.0, fs),
                Biquad::peaking_at(3300.0, 1.3, 7.0, fs),
            ],
            top: Cascade::butter_lowpass_at(4, 6800.0, fs),
            level: 0.05,
            gain: 1.0,
            link: Link::default(),
        }
    }

    pub fn set_link(&mut self, link: Link) {
        self.link = link;
    }

    /// Level before the automatic control, and its gain.
    pub fn level(&self) -> (f32, f32) {
        (self.level, self.gain)
    }

    pub fn set_params(&mut self, p: MicParams) {
        self.p = p;
    }

    fn control(&mut self, input: &MicInput) {
        let step = CONTROL as f32 / self.fs;
        let toward = |seconds: f32| 1.0 - (-step / seconds).exp();
        self.wind += (input.wind_mps.clamp(0.0, 60.0) - self.wind) * toward(0.15);
        self.motor += (input.motor.clamp(0.0, 1.0) - self.motor) * toward(0.02);
        // The pressure grows with the square of the speed and comes in gusts.
        let gust = 0.55 * self.gust[0].next(&mut self.rng) + 0.5 * self.gust[1].next(&mut self.rng);
        self.wind_level = self.p.wind * 0.45 * (self.wind / OVERLOAD_WIND).powi(2) * gust.clamp(-3.0, 1.6).exp();
        // Faster air makes smaller eddies: the rumble moves up.
        let hz = (50.0 + 12.0 * self.wind).min(500.0);
        self.rumble_k = 1.0 - (-TAU * hz / self.fs).exp();
        // rms of white noise after two one-pole filters
        let k = self.rumble_k;
        let a = (1.0 - k) * (1.0 - k);
        self.rumble_norm = ((1.0 - a).powi(3) / (k.powi(4) * (1.0 + a))).sqrt();
    }

    /// One sample; `input.bump` counts once, so clear it after the first sample.
    pub fn process(&mut self, x: f32, input: &MicInput) -> f32 {
        if self.count == 0 {
            self.control(input);
        }
        self.count = (self.count + 1) % CONTROL;

        let mut air = x;
        if self.wind_level > 1e-5 {
            let n = self.rng.normal();
            self.rumble[0] += self.rumble_k * (n - self.rumble[0]);
            self.rumble[1] += self.rumble_k * (self.rumble[0] - self.rumble[1]);
            self.hiss_band += 0.12 * (n - self.hiss_band);
            air += self.wind_level * (self.rumble[1] * self.rumble_norm + 0.10 * self.hiss_band);
        }

        let mut body = 0.0;
        let knock = input.bump * self.p.handling;
        if knock > 0.0 {
            self.rattle += knock;
        }
        for (filter, (hz, q, amount)) in self.thump.iter_mut().zip([(85.0, 3.0, 0.9), (240.0, 4.0, 0.5)]) {
            // Scaled so that a knock of 1 rings at about `amount`.
            body += filter.process(knock * self.fs * q / (TAU * hz)) * amount;
        }
        if self.rattle > 1e-4 {
            body += self.rattle * 0.25 * self.rng.normal();
            self.rattle *= 1.0 - 1.0 / (0.004 * self.fs);
        }
        if self.motor > 1e-3 {
            // It gets quieter before it gets slow.
            body += 0.0135 * self.motor.sqrt() * self.p.handling * self.zoom.process(self.motor, self.fs, &mut self.rng);
        }

        // The capsule gives way softly, more on one side than on the other.
        let p = air + body;
        let limit = if p > 0.0 { 1.0 } else { 0.8 };
        let capsule = self.dc.process(limit * (p / limit).tanh());

        let mut v = capsule;
        for filter in &mut self.tone {
            v = filter.process(v);
        }
        v = self.top.process(v) + self.p.hiss * 0.0011 * self.rng.normal();

        // Slow to turn down, so every sudden sound clips first; slower to turn
        // up again, which brings the hiss forward in quiet moments.
        let seconds = if v.abs() > self.level { 0.004 } else { 0.18 };
        self.level += (v.abs() - self.level) / (seconds * self.fs);
        let (want, seconds) = match self.link.gain {
            Some(gain) => (gain, 0.01),
            None => {
                let level = (self.level + self.link.others).max(1e-4);
                let want = (AGC_TARGET / level).clamp(AGC_MIN, AGC_MAX);
                (want, if want < self.gain { 0.09 } else { 1.6 })
            }
        };
        self.gain += (want - self.gain) / (seconds * self.fs);

        let v = v * self.gain * (1.0 + 1.4 * self.p.clip);
        // The rails are not symmetric either.
        v.clamp(-0.86, 1.0) * 0.6
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f32 = 48000.0;

    fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
    }

    fn run(seconds: f32, input: MicInput, x: impl Fn(f32) -> f32) -> Vec<f32> {
        let mut mic = Mic::new(MicParams::default(), FS, 1);
        (0..(seconds * FS) as usize).map(|i| mic.process(x(i as f32 / FS), &input)).collect()
    }

    #[test]
    fn wind_grows_with_speed_and_overloads() {
        let quiet = run(3.0, MicInput::default(), |_| 0.0);
        let breeze = run(3.0, MicInput { wind_mps: 2.0, ..Default::default() }, |_| 0.0);
        let storm = run(3.0, MicInput { wind_mps: 15.0, ..Default::default() }, |_| 0.0);
        assert!(rms(&breeze) > 2.0 * rms(&quiet) && rms(&storm) > rms(&breeze));
        assert!(storm.iter().any(|v| *v >= 0.599));
        // Turned off, only the hiss is left.
        let mut mic = Mic::new(MicParams { wind: 0.0, ..Default::default() }, FS, 1);
        let off: Vec<f32> =
            (0..48000).map(|_| mic.process(0.0, &MicInput { wind_mps: 15.0, ..Default::default() })).collect();
        assert!(rms(&off) < 0.05);
    }

    #[test]
    fn sudden_sounds_clip_before_the_level_follows() {
        let tone = |t: f32| if t > 1.0 { 0.7 * (TAU * 700.0 * t).sin() } else { 0.0 };
        let out = run(3.0, MicInput::default(), tone);
        let clipped = |v: &[f32]| v.iter().filter(|v| **v >= 0.599).count();
        let start = clipped(&out[48000..48000 + 4800]);
        let later = clipped(&out[120000..120000 + 4800]);
        assert!(start > 500 && later * 4 < start, "{start} then {later}");
    }

    #[test]
    fn stays_finite_and_in_range() {
        let input = MicInput { wind_mps: 60.0, motor: 1.0, bump: 1.0 };
        for v in run(2.0, input, |t| 4.0 * (TAU * 50.0 * t).sin()) {
            assert!(v.is_finite() && v.abs() <= 0.6);
        }
    }
}
