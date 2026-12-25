//! The electronic image stabiliser.
//!
//! It feels how the camcorder turns and moves the picture the other way, as far
//! as the spare edge of the sensor reaches. It cannot tell a pan from a shake:
//! a pan first sticks, then slips, and drifts on for a moment when it ends. It
//! does not see roll, nor the camcorder moving up and down.

use super::{lerp, turn};

/// What the gyro catches.
const GYRO: f32 = 0.88;
/// Time to return to the middle when it is there and when it is at the edge [s].
const RETURN: (f32, f32) = (1.2, 0.07);
/// Reach as a part of the angle of view, and the least [degrees].
const REACH: (f32, f32) = (0.04, 0.3);

#[derive(Default)]
pub struct Steady {
    pitch: f32,
    yaw: f32,
    last: Option<(f32, f32)>,
}

fn follow(moved: f32, value: f32, reach: f32, dt: f32) -> f32 {
    let value = value - moved * GYRO;
    let out = (value.abs() / reach).min(1.0);
    (value * (-dt / lerp(out.powi(3), RETURN.0, RETURN.1)).exp()).clamp(-reach, reach)
}

impl Steady {
    pub fn rest(&mut self) {
        *self = Self::default();
    }

    /// `pitch` and `yaw` are those of the camcorder; returns what to add.
    pub fn step(&mut self, on: bool, pitch: f32, yaw: f32, fov: f32, dt: f32) -> (f32, f32) {
        let last = self.last.replace((pitch, yaw)).unwrap_or((pitch, yaw));
        if on {
            let reach = (fov * REACH.0).max(REACH.1);
            self.pitch = follow(turn(last.0, pitch), self.pitch, reach, dt);
            // A degree of yaw is less of the picture when looking up or down.
            let wide = pitch.to_radians().cos().max(0.2);
            self.yaw = follow(turn(last.1, yaw), self.yaw, reach / wide, dt);
        } else {
            // Switched off it slides back to the middle.
            self.pitch *= (-dt / 0.08).exp();
            self.yaw *= (-dt / 0.08).exp();
        }
        (self.pitch, self.yaw)
    }
}
