//! Format-neutral tape model: deck transport, tracking, media defects, and dropout compensation.
//! The FM channel itself lives in `rarvs-fm-core`.

pub mod deck;
pub mod defects;
pub mod doc;
pub mod tracking;

pub use rarvs_core::{filter, rng, simd, timing};
pub use rarvs_fm_core::Dropout;
