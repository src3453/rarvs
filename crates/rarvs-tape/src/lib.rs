//! Format-neutral FM recording channel and head spacing loss.

pub mod deck;
pub mod defects;
pub mod doc;
pub mod envelope;
pub mod tape;
pub mod tracking;

pub use rarvs_core::{filter, rng, simd, timing};
pub use rarvs_magnetic_core as magnetic;
pub use tape::demod::FmDemod;
pub use tape::fm::{FmChannel, FmConfig, rf_len};
pub use tape::head::{Fir, design_fir, playback_loss, spacing_kernel, spacing_loss};

/// One dropout interval on a recorded line: start, end, and tape spacing.
pub type Dropout = (usize, usize, f32);
