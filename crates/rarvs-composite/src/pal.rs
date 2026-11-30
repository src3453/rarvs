//! PAL-specific composite color processing.
//!
//! The PAL timing table still lives in `rarvs-core` because `TvStandard` selects
//! between NTSC and PAL. This crate owns the PAL color math and the PAL ident so
//! the composite encoder, receiver, and OSD share one implementation. The matching
//! GPU helpers live in `shaders/pal.slang` and are imported by the composite shader.

use rarvs_core::timing::{COS4, SIN4};
use std::f32::consts::{FRAC_PI_4, TAU};

/// PAL switch for a stream line: +1 on even lines, -1 on odd lines.
#[inline(always)]
pub fn switch(stream_line: u64) -> f32 {
    if stream_line & 1 == 0 { 1.0 } else { -1.0 }
}

/// Line-comb partner distance for PAL (2H).
pub const COMB_LAG_LINES: u64 = 2;

/// Frame-comb partner distance for PAL (2 frames: the V switch also flips).
pub const FRAME_LAG_FRAMES: u64 = 2;

/// Wrap a phase into `[-π, π)`.
#[inline(always)]
pub fn wrap_phase(a: f32) -> f32 {
    a - TAU * (a / TAU).round()
}

/// PAL swinging burst: measured μ = φ - 45°·sV, so the subcarrier phase is μ + 45°·sV.
#[inline(always)]
pub fn burst_phase(mu: f32, sv: f32) -> f32 {
    mu + FRAC_PI_4 * sv
}

/// Pb = 0.564 (B-Y) = U · 0.564 / 0.493
pub const PB_PER_U: f32 = 0.564 / 0.493;

/// Pr = 0.713 (R-Y) = V · 0.713 / 0.877
pub const PR_PER_V: f32 = 0.713 / 0.877;

/// PAL U and V from gamma-corrected RGB. `span` is the 100 IRE level.
#[inline(always)]
pub fn uv_from_rgb(span: f32, r: f32, g: f32, b: f32) -> (f32, f32) {
    let u = span * (-0.147 * r - 0.289 * g + 0.436 * b);
    let v = span * (0.615 * r - 0.515 * g - 0.100 * b);
    (u, v)
}

/// PAL U/V to RGB offsets (U and V in the same units as Y).
#[inline(always)]
pub fn rgb_from_uv(y: f32, u: f32, v: f32) -> (f32, f32, f32) {
    (y + 1.140 * v, y - 0.395 * u - 0.581 * v, y + 2.032 * u)
}

/// Swinging-burst carrier on sample phase `k` (0..3), ignoring amplitude.
#[inline(always)]
pub fn burst_wave(sv: f32, k: usize) -> f32 {
    sv * COS4[k & 3] - SIN4[k & 3]
}

/// Burst (I, Q) components for the PAL swinging burst.
#[inline(always)]
pub fn burst_components(burst_half: f32, sv: f32) -> (f32, f32) {
    (sv * burst_half, -burst_half)
}

/// Delay-line average of V and U with the previous line.
#[inline(always)]
pub fn delay_line(v: f32, u: f32, prev_v: f32, prev_u: f32) -> (f32, f32) {
    (0.5 * (v + prev_v), 0.5 * (u + prev_u))
}

/// PAL ident: accumulate the sign of the line-to-line burst-phase difference.
#[derive(Clone, Debug)]
pub struct Ident {
    prev_mu: Option<(u64, f32)>,
    vote: f32,
    clamp: f32,
}

impl Ident {
    /// `clamp` bounds the vote. The receiver does not clamp; the deck path uses ±20.
    pub const fn new(clamp: f32) -> Self {
        Self { prev_mu: None, vote: 0.0, clamp }
    }

    pub fn reset(&mut self) {
        self.prev_mu = None;
        self.vote = 0.0;
    }

    /// Feed one line's measured burst phase μ and return its PAL switch sV.
    pub fn update(&mut self, stream_line: u64, mu: f32, valid: bool, step: f32) -> f32 {
        let alt = switch(stream_line);
        if valid {
            if let Some((prev_line, prev_mu)) = self.prev_mu {
                if prev_line + 1 == stream_line {
                    let d = wrap_phase(mu - prev_mu - step);
                    // d ≒ -90°·sV。±45° 以内のずれなら判定に使う
                    if d.abs() > FRAC_PI_4 && d.abs() < 3.0 * FRAC_PI_4 {
                        self.vote = (0.95 * self.vote - d.signum() * alt).clamp(-self.clamp, self.clamp);
                    }
                }
            }
        }
        self.prev_mu = valid.then_some((stream_line, mu));
        if self.vote < 0.0 { -alt } else { alt }
    }
}

impl Default for Ident {
    fn default() -> Self {
        Self::new(f32::INFINITY)
    }
}

/// Majority vote over a field's measured burst phases (used by the OSD).
pub fn ident(mus: &[Option<f32>], step: f32) -> f32 {
    let mut vote = 0.0;
    for l in 1..mus.len() {
        if let (Some(a), Some(b)) = (mus[l - 1], mus[l]) {
            let d = wrap_phase(b - a - step);
            // d ≒ -90°·sV。±45° 以内のずれなら判定に使う
            if d.abs() > FRAC_PI_4 && d.abs() < 3.0 * FRAC_PI_4 {
                let sv = -d.signum();
                vote += if l % 2 == 0 { sv } else { -sv };
            }
        }
    }
    if vote < 0.0 { -1.0 } else { 1.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    #[test]
    fn switch_alternates() {
        assert_eq!(switch(0), 1.0);
        assert_eq!(switch(1), -1.0);
        assert_eq!(switch(2), 1.0);
    }

    #[test]
    fn uv_roundtrips_to_rgb() {
        let span = 100.0;
        for (r, g, b) in [(0.2, 0.4, 0.9), (0.8, 0.1, 0.3), (0.5, 0.5, 0.5)] {
            let y = 0.299 * r + 0.587 * g + 0.114 * b;
            let (u, v) = uv_from_rgb(span, r, g, b);
            let (r2, g2, b2) = rgb_from_uv(y, u / span, v / span);
            // 係数は規格値を小数 3 桁に丸めたものなので、往復にはその丸め誤差が残る
            assert!((r2 - r).abs() < 1e-3 && (g2 - g).abs() < 1e-3 && (b2 - b).abs() < 1e-3);
        }
    }

    #[test]
    fn ident_follows_the_swinging_burst() {
        // PAL: one line = 283.75 subcarrier cycles, which is 270° on the 4fsc grid.
        let step = 3.0 * FRAC_PI_2;
        let mut ident_state = Ident::new(f32::INFINITY);
        let mut phi = 0.5;
        for line in 0..16u64 {
            let sv = switch(line);
            let mu = phi - FRAC_PI_4 * sv;
            assert_eq!(ident_state.update(line, mu, true, step), sv);
            phi += step;
        }
    }
}
