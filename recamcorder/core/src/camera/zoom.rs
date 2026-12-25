//! The zoom lever and its motor.

use super::{Settings, approach};

/// Seconds from one end to the other at full motor speed, and the time the
/// motor takes to get there.
const TIME: f32 = 3.5;
const RAMP: f32 = 0.1;

pub struct Zoom {
    /// 0 = wide, 1 = the long end of the lens, above that digital
    pub at: f32,
    /// Where the digital zoom ends.
    end: f32,
    speed: f32,
    /// Seconds since it moved or was asked to.
    pub idle: f32,
}

impl Default for Zoom {
    fn default() -> Self {
        Self { at: 0.0, end: 1.0, speed: 0.0, idle: f32::INFINITY }
    }
}

impl Zoom {
    pub fn step(&mut self, s: &Settings, lever: f32, dt: f32) {
        // The digital part runs as fast as the lens would.
        self.end = match (s.digital_zoom > 1.0, s.zoom_max > 1.0) {
            (false, _) => 1.0,
            (true, true) => 1.0 + (s.digital_zoom.ln() / s.zoom_max.ln()).min(4.0),
            (true, false) => 2.0,
        };
        self.speed = approach(self.speed, lever, dt / RAMP);
        let at = (self.at + self.speed * dt / TIME).clamp(0.0, self.end);
        if at == self.at && (at == 0.0 && self.speed < 0.0 || at == self.end && self.speed > 0.0) {
            self.speed = 0.0;
        }
        self.idle += dt;
        if at != self.at || lever != 0.0 {
            self.idle = 0.0;
        }
        self.at = at;
    }

    /// Equal steps of the lever are equal ratios, as on a real zoom.
    pub fn optical(&self, s: &Settings) -> f32 {
        s.zoom_max.powf(self.at.min(1.0))
    }

    pub fn digital(&self, s: &Settings) -> f32 {
        if self.at <= 1.0 || self.end <= 1.0 { 1.0 } else { s.digital_zoom.powf((self.at - 1.0) / (self.end - 1.0)) }
    }

    /// Speed of the motor, 0..1. It rests at the ends and has no part in the digital zoom.
    pub fn moving(&self) -> f32 {
        if self.at > 0.0 && self.at < 1.0 { self.speed.abs() } else { 0.0 }
    }
}
