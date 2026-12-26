//! Hits hard enough to disturb the tape: hard landings, crashes, and what the
//! host reports (damage, a blast).

use super::Input;

/// Falling speed that the transport still takes, and that of the worst hit [m/s].
/// A jump on the spot lands with 3.8.
const FALL: (f32, f32) = (4.5, 14.5);
/// The same for speed that is lost at once ...
const STOP: (f32, f32) = (3.0, 15.0);
/// ... which means faster than by braking [m/s²].
const BRAKING: f32 = 60.0;

pub struct Impact {
    ground: bool,
    fall: f32,
    speed: Option<f32>,
}

impl Default for Impact {
    fn default() -> Self {
        Self { ground: true, fall: 0.0, speed: None }
    }
}

fn part(value: f32, (least, most): (f32, f32)) -> f32 {
    ((value - least) / (most - least)).clamp(0.0, 1.0)
}

impl Impact {
    /// Returns how hard the camcorder was hit in this frame, 0..1.
    pub fn step(&mut self, input: &Input) -> f32 {
        let landing = if input.on_ground && !self.ground { part(self.fall, FALL) } else { 0.0 };
        let lost = self.speed.map_or(0.0, |before| before - input.air_speed - BRAKING * input.dt);
        (self.ground, self.fall, self.speed) = (input.on_ground, input.fall_speed, Some(input.air_speed));
        landing.max(part(lost, STOP)).max(input.impact.clamp(0.0, 1.0))
    }
}
