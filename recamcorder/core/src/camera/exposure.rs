//! Iris, amplifier and lamps.
//!
//! The camcorder sees only the picture it has just recorded. It closes the iris
//! when that is too bright and turns the amplifier up when it is too dark,
//! which brings up the noise. Night vision takes the infrared filter away: the
//! amplifier goes much further, but in daylight it cannot turn down far enough
//! and the picture burns out.

use super::{Settings, lerp};

/// Mean brightness it aims at (linear).
const AIM: f32 = 0.17;
/// Part of the way it goes there by day, so that a dark place still looks dark.
const DAY: f32 = 0.6;
/// Range of the gain.
const DAY_RANGE: (f32, f32) = (0.35, 4.0);
/// The same where the picture still has what is brighter than white.
const HDR_RANGE: (f32, f32) = (1.0 / 64.0, 8.0);
/// Longest exposure of a field [s], and the gain from which on it gets shorter
/// because the iris is closed as far as it goes.
const SHUTTER: f32 = 1.0 / 60.0;
const IRIS_LEAST: f32 = 1.0 / 16.0;
const NIGHT_LEAST: f32 = 2.4;
const NIGHT_MOST: f32 = 60.0;
/// Time to turn down and up [s].
const TIME: (f32, f32) = (0.35, 0.8);

/// Light of a lamp next to the lens on something in front of it.
pub struct Lamp {
    /// Brightness at 1 m.
    power: f32,
    /// [m]
    reach: f32,
}

pub const INFRARED: Lamp = Lamp { power: 0.3, reach: 13.3 };
pub const LIGHT: Lamp = Lamp { power: 0.5, reach: 10.0 };

impl Lamp {
    pub fn at(&self, metres: f32) -> f32 {
        if metres > self.reach { 0.0 } else { self.power / metres.max(0.5).powi(2) }
    }
}

#[derive(Default)]
pub struct Exposure {
    /// log2 of the gain
    stops: f32,
    /// Set after the first measurement, which is taken over at once.
    seen: bool,
}

fn range(s: &Settings, hdr: bool) -> (f32, f32) {
    match (s.night, hdr) {
        (true, _) => (NIGHT_LEAST, (NIGHT_MOST * s.night_gain / 100.0).max(NIGHT_LEAST)),
        (false, true) => HDR_RANGE,
        (false, false) => DAY_RANGE,
    }
}

impl Exposure {
    pub fn step(&mut self, s: &Settings, hdr: bool, level: Option<f32>, dt: f32) {
        if !s.night && !s.auto_exposure {
            self.stops = 0.0;
            return;
        }
        let (least, most) = range(s, hdr);
        let (least, most) = (least.log2(), most.log2());
        if let Some(level) = level.filter(|v| v.is_finite()) {
            let scene = level.max(1e-5) / self.gain();
            let part = if s.night { 1.0 } else { DAY };
            let wanted = (part * (AIM / scene).log2()).clamp(least, most);
            if self.seen {
                let seconds = if wanted < self.stops { TIME.0 } else { TIME.1 };
                self.stops = lerp(1.0 - (-dt / seconds).exp(), self.stops, wanted);
            } else {
                self.stops = wanted;
                self.seen = true;
            }
        }
        self.stops = self.stops.clamp(least, most);
    }

    pub fn gain(&self) -> f32 {
        self.stops.exp2()
    }

    /// Diameter of the iris, 1 = open. Closing it makes more of the scene sharp.
    pub fn iris(&self) -> f32 {
        self.gain().clamp(IRIS_LEAST, 1.0).sqrt()
    }

    pub fn shutter(&self) -> f32 {
        SHUTTER * (self.gain() / IRIS_LEAST).min(1.0)
    }

    /// rms of the noise after the gain, for a dark picture (linear).
    pub fn noise(&self, s: &Settings) -> f32 {
        if s.night {
            s.night_noise / 100.0 * (0.005 + 0.031 * self.gain() / range(s, false).1)
        } else {
            0.004 * (self.gain() - 1.0).max(0.0)
        }
    }
}
