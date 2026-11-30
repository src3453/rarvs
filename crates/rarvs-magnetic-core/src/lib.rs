//! Magnetic media transfer curves and hysteresis models.

pub mod config;
pub mod magnetic;

pub use config::{JaSolver, MagneticMedia, MagneticModel};
pub use magnetic::{JaCoeffs, MagneticState, MagneticTransfer};

pub use rarvs_core::simd;
