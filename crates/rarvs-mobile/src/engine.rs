//! The session the app uses: [`GpuSession`] when the settings and the device
//! allow it, the CPU [`Session`] otherwise.

use crate::session::{CameraImage, FrameStats, Session};
use rarvs_ntsc::Params;
#[cfg(feature = "gpu")]
use crate::gpu::GpuSession;

pub struct Engine {
    cpu: Session,
    /// Whether the GPU session returns the previous picture.
    #[cfg(feature = "gpu")]
    overlap: bool,
    /// Kept while the settings need the CPU, to avoid building it again.
    #[cfg(feature = "gpu")]
    gpu: Option<Box<GpuSession>>,
    /// The settings can run on the GPU and it has not failed.
    #[cfg(feature = "gpu")]
    on_gpu: bool,
    /// After a GPU error, stay on the CPU.
    #[cfg(feature = "gpu")]
    failed: bool,
}

impl Engine {
    pub fn new(params: Params) -> Self {
        Self::build(params, true)
    }

    /// For video files: each call returns the picture of its own frame, at the
    /// cost of the overlap that keeps the camera preview fast.
    pub fn offline(params: Params) -> Self {
        Self::build(params, false)
    }

    fn build(params: Params, overlap: bool) -> Self {
        #[cfg(not(feature = "gpu"))]
        let _ = overlap;
        #[allow(unused_mut)]
        let mut engine = Self {
            cpu: Session::new(params.clone()),
            #[cfg(feature = "gpu")]
            overlap,
            #[cfg(feature = "gpu")]
            gpu: None,
            #[cfg(feature = "gpu")]
            on_gpu: false,
            #[cfg(feature = "gpu")]
            failed: false,
        };
        #[cfg(feature = "gpu")]
        engine.select(params);
        engine
    }

    pub fn set_params(&mut self, params: Params) {
        self.cpu.set_params(params.clone());
        #[cfg(feature = "gpu")]
        self.select(params);
    }

    /// Choose the session for `params`, building or updating the GPU one.
    #[cfg(feature = "gpu")]
    fn select(&mut self, params: Params) {
        let was_on_gpu = std::mem::take(&mut self.on_gpu);
        if self.failed || GpuSession::unsupported(&params).is_some() {
            return;
        }
        if let Some(session) = self.gpu.as_mut() {
            // Drops the picture still in flight, which is stale after the CPU.
            if !was_on_gpu && session.set_overlap(self.overlap).is_err() {
                return self.fail();
            }
            if session.set_params(params.clone()) {
                self.on_gpu = !session.failed();
                if !self.on_gpu {
                    self.fail();
                }
                return;
            }
        }
        self.gpu = None;
        match GpuSession::new(params) {
            Ok(mut session) => {
                if session.set_overlap(self.overlap).is_err() {
                    return self.fail();
                }
                self.gpu = Some(Box::new(session));
                self.on_gpu = true;
            }
            Err(_) => self.fail(),
        }
    }

    #[cfg(feature = "gpu")]
    fn fail(&mut self) {
        self.failed = true;
        self.on_gpu = false;
        self.gpu = None;
    }

    pub fn disturb(&mut self, amount: f32) {
        #[cfg(feature = "gpu")]
        if self.on_gpu {
            if let Some(gpu) = self.gpu.as_mut() {
                gpu.disturb(amount);
            }
            return;
        }
        self.cpu.disturb(amount);
    }

    pub fn output_size(&self) -> (usize, usize) {
        self.cpu.output_size()
    }

    pub fn stats(&self) -> FrameStats {
        #[cfg(feature = "gpu")]
        if self.on_gpu {
            if let Some(gpu) = self.gpu.as_ref() {
                return gpu.stats();
            }
        }
        self.cpu.stats()
    }

    /// As [`Session::push_frame`]. On the GPU the picture is one call late
    /// ([`GpuSession::set_overlap`]).
    pub fn push_frame(&mut self, image: &CameraImage, timestamp_ns: i64) -> Result<&[u8], &'static str> {
        #[cfg(feature = "gpu")]
        if self.on_gpu {
            // A bad camera image is the caller's fault, not a reason to give up the GPU.
            if !image.is_complete() {
                return Err("camera plane is smaller than the image");
            }
            // Checked first: returning the picture from the same borrow would
            // keep `self` borrowed on the failure path too.
            let done = self.gpu.as_mut().is_some_and(|g| g.push_frame(image, timestamp_ns).is_ok());
            if done && self.gpu.is_some() {
                return Ok(self.gpu.as_deref().map_or(&[], GpuSession::picture));
            }
            self.fail();
        }
        self.cpu.push_frame(image, timestamp_ns)
    }
}

#[cfg(all(test, feature = "gpu"))]
mod tests {
    use super::*;
    use crate::session::Plane;

    #[test]
    fn follows_the_settings_between_gpu_and_cpu() {
        let (y, c) = (vec![128u8; 640 * 480], vec![128u8; 320 * 240]);
        let plane = |data, row_stride| Plane { data, row_stride, pixel_stride: 1 };
        let image = CameraImage {
            y: plane(&y, 640),
            u: plane(&c, 320),
            v: plane(&c, 320),
            width: 640,
            height: 480,
            rotation: 0,
            mirror: false,
        };
        let mut engine = Engine::new(Params::default());
        if engine.failed {
            eprintln!("skipping: no GPU");
            return;
        }
        let mut frame = 0;
        let mut run = |engine: &mut Engine, on_gpu: bool| {
            for _ in 0..3 {
                let (w, h) = engine.output_size();
                let out = engine.push_frame(&image, frame * 33_366_667).unwrap();
                assert_eq!(out.len(), w * h * 4);
                frame += 1;
                assert_eq!(engine.stats().on_gpu, on_gpu);
            }
        };
        run(&mut engine, true);
        let mut input = Params::default();
        input.input.enabled = true;
        engine.set_params(input);
        run(&mut engine, false);
        engine.set_params(Params::default());
        run(&mut engine, true);
        engine.set_params(Params { standard: rarvs_ntsc::TvStandard::Pal, ..Params::default() });
        assert_eq!(engine.output_size(), (922, 576));
        run(&mut engine, true);
    }
}
