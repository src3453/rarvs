//! The autofocus.
//!
//! The lens is focused on one distance; everything else is blurred by how far
//! it is from that, the aperture and the zoom. The camcorder does not know
//! distances. Like a real one it only sees how sharp the middle of the picture
//! is, or the whole of it if set so: when that drops it drives the lens one way until the sharpness falls
//! again, comes back slower, and stops at the best point.
//!
//! Focus is counted in dioptres (1 / metres), blur in picture widths.

use super::{approach, lerp};
use rarvs_core::rng::Rng;

/// What the autofocus looks at: right, up, weight.
pub const PROBES: [(f32, f32, f32); 9] = [
    (0.0, 0.0, 2.0),
    (-1.0, 0.0, 1.0),
    (1.0, 0.0, 1.0),
    (0.0, -1.0, 1.0),
    (0.0, 1.0, 1.0),
    (-0.6, -0.6, 1.0),
    (0.6, -0.6, 1.0),
    (-0.6, 0.6, 1.0),
    (0.6, 0.6, 1.0),
];
/// How far that reaches, of half the picture width: the frame in the middle, and
/// the whole picture (whose upper edge is at 0.75).
pub const SPOT: f32 = 0.12;
pub const WHOLE: f32 = 0.65;

/// Blur at which the autofocus sees half the sharpness.
const HALF: f32 = 0.012;
/// Change of the sharpness that makes it search again.
const LOST: f32 = 0.87;
/// So does this much more blur in the middle of the picture.
const SOFTER: f32 = 0.003;
/// How long it waits before that, and how late it sees the lens move [s].
const PATIENCE: f32 = 0.35;
const DELAY: f32 = 0.11;
/// Speed of the lens: blur per second, and seconds for the whole range at most.
const SPEED: f32 = 0.055;
const SWEEP: f32 = 0.8;
/// Focused by hand, one step of the ring changes the blur by this much, but it goes
/// through the whole range in no less than `STEPS`. The lens follows in `RING` [s].
const STEP: f32 = 0.003;
const STEPS: f32 = 40.0;
const RING: f32 = 0.05;

/// What moves the lens in this frame.
pub struct Drive {
    /// Speed of the zoom.
    pub zooming: f32,
    /// 1 = as designed.
    pub hunt: f32,
    pub speed: f32,
    /// Focused by hand: steps of the ring, positive = farther.
    pub ring: Option<f32>,
}

/// One point of the scene. A distance that is not finite is the sky.
#[derive(Clone, Copy, Debug, Default)]
pub struct Probe {
    pub metres: f32,
    /// Light falling there without the camcorder's lamps, 0..1 linear.
    pub light: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Hold,
    Search,
    Settle,
    Rest,
}

pub struct Focus {
    lens: f32,
    state: State,
    /// Dioptres and contrast.
    points: Option<[(f32, f32); PROBES.len()]>,
    /// They are spread over the whole picture.
    pub whole: bool,
    /// Blur of one dioptre.
    scale: f32,
    time: f32,
    seen: Option<f32>,
    // Hold
    best: Option<f32>,
    soft: f32,
    lost_for: f32,
    idle: f32,
    /// How the zoom takes the focus along while it runs.
    drift: Option<f32>,
    // Search
    way: f32,
    motor: f32,
    speed: f32,
    turns: u32,
    ends: u32,
    began: f32,
    peak: f32,
    peak_at: f32,
    risen: bool,
    waited: f32,
    /// Blur still to go through before it looks.
    blind: f32,
    target: f32,
    retry: f32,
    // By hand
    /// The autofocus was asked for once.
    push: bool,
    /// Where the ring has the lens go.
    ring: Option<f32>,
}

impl Default for Focus {
    fn default() -> Self {
        Self {
            lens: 1.0 / 3.0,
            state: State::Hold,
            points: None,
            whole: false,
            scale: 0.0,
            time: 0.0,
            seen: None,
            best: None,
            soft: 0.0,
            lost_for: 0.0,
            idle: 0.0,
            drift: None,
            way: 1.0,
            motor: 0.0,
            speed: SPEED,
            turns: 0,
            ends: 0,
            began: 0.0,
            peak: 0.0,
            peak_at: 0.0,
            risen: false,
            waited: 0.0,
            blind: 0.0,
            target: 0.0,
            retry: 0.0,
            push: false,
            ring: None,
        }
    }
}

fn between(rng: &mut Rng, low: f32, high: f32) -> f32 {
    lerp(rng.uniform(), low, high)
}

impl Focus {
    pub fn lens(&self) -> f32 {
        self.lens
    }

    /// Taken up again. Focused by hand, the lens stays where it was.
    pub fn rest(&mut self, manual: bool) {
        let lens = if manual { self.lens } else { Self::default().lens };
        *self = Self { lens, ..Self::default() };
    }

    /// Diameter of the blur for each dioptre.
    pub fn blur(&self) -> f32 {
        if self.points.is_some() { self.scale } else { 0.0 }
    }

    pub fn searching(&self) -> bool {
        self.state != State::Hold
    }

    /// `lamp` is the light of the camcorder's own lamps at a distance.
    pub fn look(&mut self, probes: &[Probe; PROBES.len()], lamp: impl Fn(f32) -> f32) {
        self.points = Some(std::array::from_fn(|i| {
            let (Probe { metres, light }, weight) = (probes[i], PROBES[i].2);
            if !metres.is_finite() || metres <= 0.0 {
                return (0.0, 0.12 * weight);
            }
            let level = if light.is_finite() { light.max(0.0) } else { 0.0 } + lamp(metres);
            (1.0 / metres.max(0.05), (0.04 + 0.96 * level / (level + 0.02)) * weight)
        }));
    }

    /// How sharp the frame would be with the lens at `lens`, 0..1.
    fn sharpness(&self, lens: f32) -> f32 {
        let points = self.points.iter().flatten();
        points.map(|(at, contrast)| contrast / (1.0 + ((at - lens) * self.scale / HALF).powi(2))).sum::<f32>() / 10.0
    }

    fn middle_blur(&self) -> f32 {
        // Of the whole picture, what is sharpest counts.
        let seen = if self.whole { PROBES.len() } else { 1 };
        let off = self.points.iter().flat_map(|p| &p[..seen]).map(|p| (p.0 - self.lens).abs());
        off.reduce(f32::min).unwrap_or(0.0) * self.scale
    }

    pub fn search_again(&mut self, rng: &mut Rng) {
        if self.points.is_some() && self.scale > 0.0 {
            (self.push, self.ring) = (true, None);
            self.search(true, rng);
        }
    }

    fn search(&mut self, blind: bool, rng: &mut Rng) {
        self.state = State::Search;
        (self.speed, self.turns, self.ends) = (SPEED, 0, 0);
        (self.began, self.motor, self.waited) = (self.time, 0.0, 0.0);
        (self.peak, self.peak_at, self.risen) = (self.seen.unwrap_or(0.0), self.lens, false);
        // It guesses the way from a small movement, and is often wrong.
        let step = HALF / self.scale * 0.5;
        self.way = if self.sharpness(self.lens + step) > self.sharpness(self.lens - step) { 1.0 } else { -1.0 };
        if rng.uniform() < 0.25 {
            self.way = -self.way;
        }
        // Sometimes it sets off without looking first.
        self.blind = if blind || rng.uniform() < 0.35 { between(rng, 0.018, 0.042) / self.scale } else { 0.0 };
    }

    fn hold(&mut self, rng: &mut Rng) {
        (self.state, self.push) = (State::Hold, false);
        self.soft = self.middle_blur();
        (self.best, self.lost_for, self.motor) = (self.seen, 0.0, 0.0);
        self.idle = self.time + between(rng, 12.0, 35.0);
    }

    fn turn_round(&mut self) {
        self.way = -self.way;
        (self.motor, self.waited) = (0.0, 0.0);
        self.peak = self.seen.unwrap_or(0.0);
    }

    fn step_search(&mut self, dt: f32, range: f32, rng: &mut Rng) {
        let seen = self.seen.unwrap_or(0.0);
        self.motor = approach(self.motor, self.way, dt / 0.08);
        // Far off it runs at full speed.
        let speed = self.speed * if seen < 0.08 { 3.0 } else { 1.0 };
        let step = self.motor * (speed / self.scale).min(range / SWEEP) * dt;
        let before = self.lens;
        self.lens = (self.lens + step).clamp(0.0, range);
        let pushing = self.motor * self.way;

        if self.blind > 0.0 {
            self.blind -= step.abs();
            if self.lens == before && pushing > 0.0 {
                self.turn_round();
            }
            (self.peak, self.peak_at) = (seen, self.lens);
            return;
        }

        if seen > self.peak {
            if seen > self.peak * 1.004 {
                self.risen = true;
            }
            (self.peak, self.peak_at) = (seen, self.lens);
        }

        // What it sees comes late, so it waits a little at the end of the range.
        self.waited = if self.lens == before && pushing > 0.5 { self.waited + dt } else { 0.0 };
        if seen < self.peak * 0.9 - 0.004 {
            if self.risen {
                self.turns += 1;
                self.speed *= 0.42;
                self.target = self.peak_at;
            }
            self.turn_round();
            self.risen = false;
            if self.turns >= 2 {
                self.state = State::Settle;
            }
        } else if self.waited > DELAY * 3.0 {
            self.ends += 1;
            // Still the best at the end of the range: nothing better exists.
            if self.risen && seen >= self.peak * 0.985 && seen > 0.05 {
                return self.hold(rng);
            }
            self.turn_round();
        }

        if self.ends >= 3 || self.time - self.began > 7.0 {
            if self.push {
                return self.hold(rng);
            }
            // Nothing to focus on: rest at a middle distance and try again later.
            self.state = State::Rest;
            self.target = (1.0_f32 / 3.0).min(range);
            self.retry = self.time + between(rng, 1.2, 2.6);
        }
    }

    /// `half` is the tangent of half the angle of view of the 4:3 picture,
    /// `iris` how far the aperture is open.
    pub fn step(&mut self, dt: f32, half: f32, magnification: f32, iris: f32, drive: &Drive, rng: &mut Rng) {
        // Aperture in metres.
        let open = (0.008 * magnification.powf(0.4)).min(0.02) / (2.0 * half);
        self.scale = open * iris;
        if self.points.is_none() {
            return;
        }
        // The closest focus grows from 10 cm to 80 cm with the zoom.
        let range = 1.0 / (0.1 * magnification.powf(0.9)).min(0.8);
        if let Some(steps) = drive.ring {
            if steps != 0.0 {
                // Whoever turns it takes over.
                let to = self.ring.unwrap_or(self.lens) - steps * (STEP / open).min(range / STEPS);
                (self.ring, self.push) = (Some(to.clamp(0.0, range)), false);
            }
            if !self.push {
                let to = self.ring.unwrap_or(self.lens).min(range);
                self.lens = lerp(1.0 - (-dt / RING).exp(), self.lens.min(range), to);
                // The autofocus starts afresh from here when it is needed.
                self.state = State::Hold;
                (self.seen, self.best, self.lost_for) = (None, None, 0.0);
                return;
            }
        } else {
            (self.push, self.ring) = (false, None);
        }
        let first = self.best.is_none() && self.state == State::Hold;
        // The whole search runs faster or slower, also the eye of the autofocus: a
        // faster lens alone would only run further past the best point.
        let dt = dt * drive.speed;
        if self.state == State::Hold {
            self.idle += dt - dt / drive.speed;
        }
        // Short steps, so that the search is the same at any frame rate.
        let steps = (dt / 0.01).ceil().max(1.0);
        for _ in 0..steps as u32 {
            self.short_step(dt / steps, range, drive, rng);
        }
        if first {
            self.search(true, rng);
        }
    }

    fn short_step(&mut self, dt: f32, range: f32, drive: &Drive, rng: &mut Rng) {
        let (zooming, hunt) = (drive.zooming, drive.hunt);
        self.time += dt;
        let bright = self.points.iter().flatten().map(|p| p.1).sum::<f32>() / 10.0;
        // The noise of the picture looks like detail too; it matters in the dark.
        let now = self.sharpness(self.lens) * (1.0 + between(rng, -1.0, 1.0) * 0.03 / bright.max(0.1));
        let seen = self.seen.map_or(now, |seen| lerp(1.0 - (-dt / DELAY).exp(), seen, now));
        self.seen = Some(seen);
        if self.best.is_none() && self.state == State::Hold {
            self.hold(rng);
        }

        // The zoom takes the focus along, but not exactly.
        if zooming > 0.0 {
            let drift = *self.drift.get_or_insert_with(|| between(rng, -1.0, 1.0));
            self.lens = (self.lens + drift * zooming * 0.02 / self.scale * dt / drive.speed).clamp(0.0, range);
        } else {
            self.drift = None;
        }

        match self.state {
            State::Hold => {
                self.lens = self.lens.min(range);
                let best = self.best.unwrap_or(seen);
                // Up counts too: a different subject may have been sharper still.
                let changed = seen < best * LOST || seen > best / LOST || self.middle_blur() > self.soft + SOFTER;
                self.lost_for = if changed { self.lost_for + dt } else { (self.lost_for - dt).max(0.0) };
                if self.lost_for > PATIENCE {
                    self.search(false, rng);
                } else if hunt > 0.0 && self.time > self.idle {
                    self.search(true, rng);
                } else if hunt > 0.0 {
                    self.idle -= dt / drive.speed * (hunt - 1.0);
                }
            }
            State::Search => self.step_search(dt, range, rng),
            State::Settle => {
                self.lens = approach(self.lens, self.target, SPEED * 0.4 / self.scale * dt);
                if self.lens == self.target {
                    self.hold(rng);
                }
            }
            State::Rest => {
                self.lens = approach(self.lens, self.target, range / SWEEP * 0.5 * dt);
                if self.time > self.retry {
                    // What it has now may do.
                    if seen > 0.3 { self.hold(rng) } else { self.search(false, rng) }
                }
            }
        }
    }
}
