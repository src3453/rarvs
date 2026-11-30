//! Three-tube camera simulation and matching GPU implementation.

pub mod camera;
mod params;

pub use camera::{CameraInput, CameraSim, Tube, TubeMaps};
pub use params::CameraParams;

#[cfg(feature = "gpu")]
pub mod gpu;
