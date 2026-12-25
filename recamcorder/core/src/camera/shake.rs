//! The hand that holds the camcorder.
//!
//! Inside, pitch is positive down and yaw to the left.

use super::{Input, lerp, turn};
use rarvs_core::rng::Rng;

/// A camera held in the hand follows the aim like a mass on a soft spring.
const FOLLOW: (f32, f32) = (110.0, 15.0);
/// Knees and arms after a landing.
const KICK: (f32, f32) = (90.0, 9.0);
/// The amounts below were found with this unit of length [m].
const UNIT: f32 = 0.01905;

#[derive(Default, Clone, Copy)]
struct Spring {
    value: f32,
    speed: f32,
}

impl Spring {
    fn step(&mut self, (stiffness, damping): (f32, f32), dt: f32) {
        self.speed += (-self.value * stiffness - self.speed * damping) * dt;
        self.value += self.speed * dt;
    }
}

pub struct Shake {
    lattice: [f32; 256],
    time: f64,
    /// Steps taken.
    step: f64,
    walk: f32,
    fall: f32,
    ground: bool,
    aim: Option<(f32, f32)>,
    pitch: Spring,
    yaw: Spring,
    kick: Spring,
}

/// Same directions as [`super::Output`].
pub struct Offset {
    pub pitch: f32,
    pub yaw: f32,
    pub roll: f32,
    pub down: f32,
}

impl Shake {
    pub fn new(rng: &mut Rng) -> Self {
        Self {
            lattice: std::array::from_fn(|_| rng.uniform() * 2.0 - 1.0),
            time: 0.0,
            step: 0.0,
            walk: 0.0,
            fall: 0.0,
            ground: true,
            aim: None,
            pitch: Spring::default(),
            yaw: Spring::default(),
            kick: Spring::default(),
        }
    }

    pub fn rest(&mut self) {
        self.aim = None;
        self.ground = true;
        (self.pitch, self.yaw, self.kick) = Default::default();
    }

    /// Smooth noise in about -1..1 that wanders at `t` cycles per unit.
    fn noise(&self, t: f64, seed: u32) -> f32 {
        let t = t + seed as f64 * 37.7;
        let i = t.floor();
        let f = (t - i) as f32;
        let at = |i: i64| self.lattice[i.rem_euclid(256) as usize];
        let (a, b) = (at(i as i64) * f, at(i as i64 + 1) * (f - 1.0));
        2.0 * (a + (b - a) * f * f * (3.0 - 2.0 * f))
    }

    /// Returns the knock on the body of the camcorder, 0..1.
    pub fn step(&mut self, input: &Input, rng: &mut Rng) -> f32 {
        let (dt, mut knock) = (input.dt, 0.0);
        let aim = (-input.aim_pitch, -input.aim_yaw);
        if let Some(last) = self.aim {
            self.pitch.value = (self.pitch.value - turn(last.0, aim.0)).clamp(-5.0, 5.0);
            self.yaw.value = (self.yaw.value - turn(last.1, aim.1)).clamp(-7.0, 7.0);
        }
        self.aim = Some(aim);

        if input.on_ground && !self.ground {
            self.kick.speed += (self.fall / 5.0).clamp(8.0, 70.0);
            knock += (self.fall / 700.0).clamp(0.12, 0.9);
        }
        self.ground = input.on_ground;
        self.fall = (input.fall_speed / UNIT).max(0.0);

        let speed = if input.on_ground { input.ground_speed.abs() / UNIT } else { 0.0 };
        self.walk = lerp(1.0 - (-dt * 7.0).exp(), self.walk, (speed / 200.0).min(1.8));
        // Steps per second: about 1.8 walking, 2.8 running.
        let before = self.step.floor();
        self.step += (dt * (1.1 + 0.95 * self.walk.min(1.8))) as f64;
        if self.step.floor() != before && self.walk > 0.15 {
            knock += 0.035 * self.walk * (0.6 + 0.8 * rng.uniform());
        }
        self.time += dt as f64;

        // Short steps keep the springs stable at a low frame rate.
        let steps = (dt / 0.01).ceil().max(1.0);
        for _ in 0..steps as u32 {
            self.pitch.step(FOLLOW, dt / steps);
            self.yaw.step(FOLLOW, dt / steps);
            self.kick.step(KICK, dt / steps);
        }
        knock
    }

    pub fn offset(&self, amount: f32, magnification: f32) -> Offset {
        let (t, walk) = (self.time, self.walk);
        let noise = |hz: f64, seed| self.noise(t * hz, seed);
        // The angles matter more the longer the lens; people hold still for it.
        let hold = amount / magnification.powf(0.45);
        let lag = amount.min(1.0);

        let mut pitch = 0.55 * noise(0.45, 1) + 0.22 * noise(1.6, 2) + 0.07 * noise(6.5, 3);
        let mut yaw = 0.65 * noise(0.4, 4) + 0.24 * noise(1.4, 5) + 0.06 * noise(7.1, 6);
        let mut roll = 0.7 * noise(0.3, 7) + 0.15 * noise(2.1, 8);

        // One swing sideways takes two steps.
        let phase = ((self.step % 2.0) * std::f64::consts::TAU) as f32;
        let uneven = 1.0 + 0.35 * self.noise(self.step * 0.7, 9);
        pitch += walk * uneven * 0.55 * phase.sin() + walk * 0.25 * noise(4.0, 10);
        yaw += walk * uneven * 0.5 * (phase / 2.0).sin() + walk * 0.2 * noise(3.7, 11);
        roll += walk * 0.7 * (phase / 2.0 + 0.6).sin();

        let kick = self.kick.value;
        Offset {
            pitch: -(pitch * hold + kick * amount * 0.5 + self.pitch.value * lag),
            yaw: -(yaw * hold + self.yaw.value * lag),
            roll: roll * amount + self.yaw.value * 0.25 * lag,
            down: UNIT * amount * (walk * 0.9 * (phase / 2.0).sin().abs() + kick * 0.35),
        }
    }
}
