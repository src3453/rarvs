//! GPU implementation of the tube-camera model.

mod camera;

pub use camera::{CAMERA_OPTICS_KERNELS, CAMERA_WGSL, CameraGpuParams, GpuCamera, TubeGpu};
