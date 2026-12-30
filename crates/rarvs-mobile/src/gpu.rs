//! GPU version of [`crate::session::Session`] (wgpu): the camera conversion,
//! the composite encoder, the tape (Simple luma model) and the receiver all run
//! on the GPU. Only the per-field plans of the tape (defects, transport) and the
//! VBI lines are computed on the CPU.
//!
//! Shaders: `shaders/mobile.slang` (camera conversion, RGBA8 packing),
//! `rarvs-composite/shaders/composite.slang`, `rarvs-ntsc/shaders/tape.slang`.
//! Only the stages listed in [`GpuSession::unsupported`] are available; the app
//! falls back to the CPU session for anything else.

use crate::session::{CameraImage, FrameStats, disturbed, settle};
use rarvs_ntsc::Params;
use rarvs_ntsc::params::{Connection, DecoderParams, OutputParams};
use rarvs_ntsc::tape::gpu::GpuTape;
use rarvs_composite::params::YcSeparation;
use rarvs_composite::{CompositeParams, GpuComposite, GpuContext, wgpu};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

const WGSL: &str = include_str!("../generated/mobile.wgsl");
const MAX_FIELDS_PER_FRAME: u64 = 2;

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct MobileParams {
    img_w: u32,
    img_h: u32,
    rotation: u32,
    mirror: u32,
    out_w: u32,
    out_h: u32,
    upright_w: u32,
    upright_h: u32,
    crop_x: f32,
    crop_y: f32,
    crop_w: f32,
    crop_h: f32,
    y_offset: u32,
    y_row: u32,
    y_pixel: u32,
    u_offset: u32,
    u_row: u32,
    u_pixel: u32,
    v_offset: u32,
    v_row: u32,
    v_pixel: u32,
    pad0: u32,
    pad1: u32,
}

pub struct GpuSession {
    gpu: GpuContext,
    composite: GpuComposite,
    tape: Option<GpuTape>,
    params: Params,
    yuv: wgpu::ComputePipeline,
    pack: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    mobile_params: wgpu::Buffer,
    planes: wgpu::Buffer,
    staging: Vec<u8>,
    rgb: wgpu::Texture,
    rgba8: wgpu::Buffer,
    /// Two, so that one frame can be mapped while the next is copied.
    readback: [wgpu::Buffer; 2],
    overlap: bool,
    /// The frame submitted but not yet read back (overlap only).
    pending: Option<(usize, wgpu::SubmissionIndex)>,
    /// `out` holds a picture, so a call may return it without waiting.
    primed: bool,
    next_readback: usize,
    out: Vec<u8>,
    clock: Option<(i64, u64)>,
    /// See [`crate::session::Session::disturb`].
    disturbance: f32,
    stats: FrameStats,
    /// Set by wgpu's error handler. The default one panics, and the release
    /// build aborts on a panic.
    error: Arc<AtomicBool>,
}

fn storage(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

impl GpuSession {
    /// Why `params` cannot run on the GPU, or None if it can.
    pub fn unsupported(p: &Params) -> Option<&'static str> {
        let tape = p.tape.enabled;
        if p.ntsc_228 {
            return Some("228-cycle lines");
        }
        if p.input.enabled {
            return Some("input adjustment");
        }
        if p.camera.enabled {
            return Some("tube camera");
        }
        if !p.encoder.enabled {
            return Some("encoder off");
        }
        if tape && (p.tape.format.is_digital() || p.tape.format.is_betacam() || p.tape.format.is_direct_composite() || p.dubs > 0 || !GpuTape::supports(&p.tape)) {
            return Some("tape model");
        }
        if p.connection() != Connection::Composite {
            return Some("connection");
        }
        if p.tbc.enabled || p.rf.enabled || p.cable.enabled || p.capture.enabled || p.osd.enabled {
            return Some("TBC / RF / cable noise / capture / OSD");
        }
        if p.decoder.caption_display || p.decoder.teletext_display {
            return Some("caption display");
        }
        if p.signal != Default::default() {
            return Some("signal degradation");
        }
        let d = &p.decoder;
        if !matches!(d.yc_separation, YcSeparation::Notch | YcSeparation::Comb) {
            return Some("adaptive Y/C separation");
        }
        if d.ynr_strength != 0.0 || d.dnr_strength != 0.0 {
            return Some("receiver noise reduction");
        }
        // Of the receiver clocks only the colour crystal offset is ported.
        let mut clocks = DecoderParams::default().clocks;
        clocks.chroma.offset_ppm = d.clocks.chroma.offset_ppm;
        if d.clocks != clocks {
            return Some("receiver clocks");
        }
        if p.encoder.white_point != d.white_point {
            return Some("white point");
        }
        let output = OutputParams::default();
        if p.output.deinterlace != output.deinterlace || p.output.deinterlace_params != output.deinterlace_params {
            return Some("deinterlacing");
        }
        None
    }

    /// Apply new parameters, keeping the pipelines. False if that needs a new
    /// session (the standard changed, or [`Self::unsupported`]).
    pub fn set_params(&mut self, params: Params) -> bool {
        if Self::unsupported(&params).is_some() || !std::ptr::eq(self.params.tv(), params.tv()) {
            return false;
        }
        self.composite.set_params(CompositeParams::new(params.standard, &params.encoder, &params.decoder));
        self.composite.set_vbi(&self.gpu, Some(params.vbi.clone()));
        // Kept while the tape is off, so that it resumes where it was, as on the CPU.
        if params.tape.enabled && self.tape.is_none() {
            self.tape = Some(GpuTape::new(&self.gpu, &self.composite, params.tv()));
        }
        self.params = params;
        true
    }

    /// wgpu has reported an error; the pictures cannot be trusted any more.
    pub fn failed(&self) -> bool {
        self.error.load(Ordering::Relaxed)
    }

    /// As [`crate::session::Session::disturb`].
    pub fn disturb(&mut self, amount: f32) {
        if amount.is_finite() {
            self.disturbance = self.disturbance.max(amount.clamp(0.0, 1.0));
        }
    }

    pub fn new(params: Params) -> Result<Self, String> {
        if let Some(what) = Self::unsupported(&params) {
            return Err(format!("not available on the GPU: {what}"));
        }
        let gpu = GpuContext::new()?;
        let error = Arc::new(AtomicBool::new(false));
        let flag = error.clone();
        gpu.device.on_uncaptured_error(Arc::new(move |e| {
            eprintln!("GPU error: {e}");
            flag.store(true, Ordering::Relaxed);
        }));
        let standard = params.standard;
        let s = standard.spec();
        let (w, h) = s.image_size();
        let mut composite = GpuComposite::new(&gpu, standard, CompositeParams::new(standard, &params.encoder, &params.decoder));
        composite.set_vbi(&gpu, Some(params.vbi.clone()));
        let tape = params.tape.enabled.then(|| GpuTape::new(&gpu, &composite, s));

        let device = &gpu.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mobile"),
            source: wgpu::ShaderSource::Wgsl(WGSL.into()),
        });
        // Binding numbers as assigned by slangc (see generated/mobile.wgsl).
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mobile"),
            entries: &[
                storage(0, true),
                storage(1, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba32Float,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                storage(4, false),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mobile"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |name: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let (yuv, pack) = (pipeline("yuvToRgb"), pipeline("packRgba8"));
        let buffer = |label: &str, size: u64, usage: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
        };
        let copy_dst = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        let mobile_params = buffer("mobile-params", std::mem::size_of::<MobileParams>() as u64, copy_dst);
        let planes = buffer("planes", 4, copy_dst);
        let out_bytes = (w * h * 4) as u64;
        let rgba8 = buffer("rgba8", out_bytes, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
        let readback = [0, 1].map(|_| buffer("readback", out_bytes, wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ));
        let rgb = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("camera-rgb"),
            size: wgpu::Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        composite.set_input_texture(&rgb);
        if error.load(Ordering::Relaxed) {
            return Err("GPU setup failed".into());
        }
        Ok(Self {
            error,
            gpu,
            composite,
            tape,
            params,
            yuv,
            pack,
            layout,
            mobile_params,
            planes,
            staging: Vec::new(),
            rgb,
            rgba8,
            readback,
            overlap: false,
            pending: None,
            primed: false,
            next_readback: 0,
            out: vec![0; w * h * 4],
            clock: None,
            disturbance: 0.0,
            stats: FrameStats::default(),
        })
    }

    pub fn adapter_name(&self) -> &str {
        &self.gpu.adapter_name
    }

    /// Overlap frames: [`Self::push_frame`] returns the picture of the previous
    /// call instead of waiting for its own, so the CPU work of one frame runs
    /// while the GPU works on the last one. The display is one frame late; the
    /// first picture is returned twice.
    pub fn set_overlap(&mut self, overlap: bool) -> Result<(), &'static str> {
        self.overlap = overlap;
        // The next call waits for its own picture rather than repeat an old one.
        self.primed = false;
        match self.pending.take() {
            Some((slot, index)) => self.read_back(slot, index),
            None => Ok(()),
        }
    }

    /// Wait for the submission that filled `readback[slot]` and copy it to `out`.
    fn read_back(&mut self, slot: usize, index: wgpu::SubmissionIndex) -> Result<(), &'static str> {
        let buffer = &self.readback[slot];
        self.gpu
            .device
            .poll(wgpu::PollType::Wait { submission_index: Some(index), timeout: None })
            .map_err(|_| "GPU wait failed")?;
        {
            let view = buffer.slice(..).get_mapped_range().map_err(|_| "GPU readback failed")?;
            self.out.copy_from_slice(&view);
        }
        buffer.unmap();
        Ok(())
    }

    /// The picture the last [`Self::push_frame`] returned.
    pub fn picture(&self) -> &[u8] {
        &self.out
    }

    pub fn output_size(&self) -> (usize, usize) {
        self.composite.output_size()
    }

    pub fn stats(&self) -> FrameStats {
        self.stats
    }

    fn bind_group(&self) -> wgpu::BindGroup {
        let rgb = self.rgb.create_view(&Default::default());
        let decoded = self.composite.output_texture().create_view(&Default::default());
        self.gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mobile"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.mobile_params.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: self.planes.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&rgb) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&decoded) },
                wgpu::BindGroupEntry { binding: 4, resource: self.rgba8.as_entire_binding() },
            ],
        })
    }

    /// Copy the three planes into one buffer (each starting on a 4-byte boundary)
    /// and describe the crop (same as `session::convert`).
    fn upload(&mut self, image: &CameraImage) {
        let (iw, ih) = (image.width, image.height);
        let (uw, uh) = if image.rotation % 180 == 90 { (ih, iw) } else { (iw, ih) };
        let (cw, ch) = if uw as f32 / uh as f32 > 4.0 / 3.0 {
            (uh as f32 * 4.0 / 3.0, uh as f32)
        } else {
            (uw as f32, uw as f32 * 3.0 / 4.0)
        };
        let (out_w, out_h) = self.output_size();
        self.staging.clear();
        let mut put = |data: &[u8]| {
            let at = self.staging.len() as u32;
            self.staging.extend_from_slice(data);
            self.staging.resize(self.staging.len().next_multiple_of(4), 0);
            at
        };
        let (y_offset, u_offset, v_offset) = (put(image.y.data), put(image.u.data), put(image.v.data));
        let p = MobileParams {
            img_w: iw as u32,
            img_h: ih as u32,
            rotation: image.rotation,
            mirror: u32::from(image.mirror),
            out_w: out_w as u32,
            out_h: out_h as u32,
            upright_w: uw as u32,
            upright_h: uh as u32,
            crop_x: (uw as f32 - cw) * 0.5,
            crop_y: (uh as f32 - ch) * 0.5,
            crop_w: cw,
            crop_h: ch,
            y_offset,
            y_row: image.y.row_stride as u32,
            y_pixel: image.y.pixel_stride as u32,
            u_offset,
            u_row: image.u.row_stride as u32,
            u_pixel: image.u.pixel_stride as u32,
            v_offset,
            v_row: image.v.row_stride as u32,
            v_pixel: image.v.pixel_stride as u32,
            pad0: 0,
            pad1: 0,
        };
        let device = &self.gpu.device;
        if self.planes.size() < self.staging.len() as u64 {
            self.planes = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("planes"),
                size: self.staging.len() as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        self.gpu.queue.write_buffer(&self.planes, 0, &self.staging);
        self.gpu.queue.write_buffer(&self.mobile_params, 0, bytemuck::bytes_of(&p));
    }

    fn dispatch(&self, cmd: &mut wgpu::CommandEncoder, group: &wgpu::BindGroup, pipeline: &wgpu::ComputePipeline) {
        let (w, h) = self.output_size();
        let mut pass = cmd.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("mobile"), timestamp_writes: None });
        pass.set_bind_group(0, group, &[]);
        pass.set_pipeline(pipeline);
        pass.dispatch_workgroups((w as u32).div_ceil(16), (h as u32).div_ceil(16), 1);
    }

    /// GPU time of each kernel for one more field (ms): the composite kernels
    /// (`vhsPrepare` first) and the tape kernels. None without TIMESTAMP_QUERY.
    pub fn profile_field(&mut self) -> Option<Vec<(&'static str, f64)>> {
        let index = self.composite.field_index();
        let mut list = self.composite.profile_field(&self.gpu)?;
        if let Some(tape) = self.tape.as_mut().filter(|_| self.params.tape.enabled) {
            let p = &self.params;
            list.extend(tape.profile(&self.gpu, index, &p.tape, &p.transport, p.seed)?);
        }
        Some(list)
    }

    /// Same contract as [`crate::session::Session::push_frame`], except that
    /// with [`Self::set_overlap`] the picture is one call late.
    pub fn push_frame(&mut self, image: &CameraImage, timestamp_ns: i64) -> Result<&[u8], &'static str> {
        if !image.is_complete() {
            return Err("camera plane is smaller than the image");
        }
        let started = Instant::now();
        self.upload(image);
        let group = self.bind_group();
        let mut cmd = self.gpu.device.create_command_encoder(&Default::default());
        self.dispatch(&mut cmd, &group, &self.yuv);
        self.gpu.queue.submit([cmd.finish()]);
        // The input texture changed: run vhsPrepare again.
        self.composite.set_input_texture(&self.rgb);
        let mut stats = FrameStats { convert: started.elapsed(), ..FrameStats::default() };

        let (num, den) = self.params.tv().field_rate_ratio;
        let (start, done) = *self.clock.get_or_insert((timestamp_ns, 0));
        let elapsed = timestamp_ns.saturating_sub(start).max(0) as u128;
        let due = (elapsed * num as u128 / (den as u128 * 1_000_000_000)) as u64 + MAX_FIELDS_PER_FRAME;
        let fields = due.saturating_sub(done).min(MAX_FIELDS_PER_FRAME);
        let t_fields = Instant::now();
        let (tp, tr, seed) = (&self.params.tape, &self.params.transport, self.params.seed);
        match self.tape.as_mut().filter(|_| tp.enabled) {
            Some(tape) => {
                tape.set_tape_speed(self.params.deck.tape_speed);
                let disturbance = &mut self.disturbance;
                let mut hook = |gpu: &GpuContext, cmd: &mut wgpu::CommandEncoder, index: u64| {
                    let mut transport = tr.clone();
                    disturbed(&mut transport, *disturbance);
                    *disturbance = settle(*disturbance);
                    tape.encode(gpu, cmd, index, tp, &transport, seed);
                };
                self.composite.run_fields(&self.gpu, fields as usize, None, Some(&mut hook));
            }
            None => {
                self.composite.run_fields(&self.gpu, fields as usize, None, None);
                for _ in 0..fields {
                    self.disturbance = settle(self.disturbance);
                }
            }
        }
        self.clock = Some((start, due.max(done)));

        let mut cmd = self.gpu.device.create_command_encoder(&Default::default());
        self.dispatch(&mut cmd, &group, &self.pack);
        let slot = self.next_readback;
        let readback = &self.readback[slot];
        cmd.copy_buffer_to_buffer(&self.rgba8, 0, readback, 0, readback.size());
        let index = self.gpu.queue.submit([cmd.finish()]);
        readback.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        if self.overlap && self.primed {
            self.next_readback ^= 1;
            if let Some((prev_slot, prev)) = self.pending.replace((slot, index)) {
                self.read_back(prev_slot, prev)?;
            }
        } else {
            self.read_back(slot, index)?;
            self.primed = true;
        }
        if self.failed() {
            return Err("GPU error");
        }
        stats.fields = fields as u32;
        stats.on_gpu = true;
        stats.gpu = t_fields.elapsed();
        self.stats = stats;
        Ok(&self.out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{Plane, Session};

    fn planes(w: usize, h: usize) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let y = (0..w * h).map(|i| ((i % w) * 255 / w) as u8).collect();
        let u = (0..w * h / 4).map(|i| ((i / (w / 2)) * 255 / (h / 2)) as u8).collect();
        let v = (0..w * h / 4).map(|i| (255 - (i % (w / 2)) * 255 / (w / 2)) as u8).collect();
        (y, u, v)
    }

    /// With overlap, call `n` returns what call `n - 1` returns without it.
    #[test]
    fn overlap_is_one_frame_late() {
        let (mut sync, mut late) = match (GpuSession::new(Params::default()), GpuSession::new(Params::default())) {
            (Ok(a), Ok(b)) => (a, b),
            (Err(e), _) | (_, Err(e)) => {
                eprintln!("skipping: {e}");
                return;
            }
        };
        late.set_overlap(true).unwrap();
        let (y, u, v) = planes(640, 480);
        let image = CameraImage {
            y: Plane { data: &y, row_stride: 640, pixel_stride: 1 },
            u: Plane { data: &u, row_stride: 320, pixel_stride: 1 },
            v: Plane { data: &v, row_stride: 320, pixel_stride: 1 },
            width: 640,
            height: 480,
            rotation: 0,
            mirror: false,
        };
        let mut previous: Option<Vec<u8>> = None;
        for i in 0..6 {
            let t = i * 33_366_667;
            let now = sync.push_frame(&image, t).unwrap().to_vec();
            let got = late.push_frame(&image, t).unwrap();
            assert!(got == &previous.unwrap_or_else(|| now.clone())[..], "frame {i}");
            previous = Some(now);
        }
        // Turning it off reads back the frame still in flight.
        late.set_overlap(false).unwrap();
        assert!(late.out == previous.unwrap());
    }

    #[test]
    fn settings_the_gpu_ignores_are_refused() {
        assert_eq!(GpuSession::unsupported(&Params::default()), None);
        let refused = |change: fn(&mut Params)| {
            let mut p = Params::default();
            change(&mut p);
            GpuSession::unsupported(&p).is_some()
        };
        assert!(refused(|p| p.ntsc_228 = true));
        assert!(refused(|p| p.input.enabled = true));
        assert!(!refused(|p| p.signal.color_burst = Default::default()));
        assert!(refused(|p| p.decoder.yc_separation = YcSeparation::Adaptive2d));
        assert!(refused(|p| p.decoder.ynr_strength = 0.5));
        assert!(refused(|p| p.decoder.clocks.horizontal.offset_ppm = 100.0));
    }

    /// Settings changed in place and a disturbance act as on the CPU.
    #[test]
    fn changed_settings_and_disturbance_match_cpu() {
        let mut gpu = match GpuSession::new(Params::default()) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("skipping: {e}");
                return;
            }
        };
        let mut cpu = Session::new(Params::default());
        let (y, u, v) = planes(640, 480);
        let image = CameraImage {
            y: Plane { data: &y, row_stride: 640, pixel_stride: 1 },
            u: Plane { data: &u, row_stride: 320, pixel_stride: 1 },
            v: Plane { data: &v, row_stride: 320, pixel_stride: 1 },
            width: 640,
            height: 480,
            rotation: 0,
            mirror: false,
        };
        let mut changed = Params::default();
        changed.decoder.saturation = 0.3;
        changed.tape.enabled = false;
        let mut restored = Params::default();
        restored.decoder.brightness = 0.1;
        for i in 0..12 {
            match i {
                2 => {
                    gpu.disturb(1.0);
                    cpu.disturb(1.0);
                }
                6 => {
                    assert!(gpu.set_params(changed.clone()));
                    cpu.set_params(changed.clone());
                }
                9 => {
                    assert!(gpu.set_params(restored.clone()));
                    cpu.set_params(restored.clone());
                }
                _ => {}
            }
            let t = i * 33_366_667;
            let a = cpu.push_frame(&image, t).unwrap().to_vec();
            let b = gpu.push_frame(&image, t).unwrap();
            let mean = a.iter().zip(b).map(|(x, y)| (*x as f64 - *y as f64).abs()).sum::<f64>() / a.len() as f64;
            eprintln!("frame {i}: mean {mean:.3} LSB");
            assert!(mean < 1.0, "frame {i}: mean {mean}");
        }
    }

    /// The GPU session follows the CPU one: same picture size, and on a smooth
    /// test image the pictures agree closely in every orientation.
    #[test]
    fn gpu_matches_cpu() {
        let mut gpu = match GpuSession::new(Params::default()) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("skipping: {e}");
                return;
            }
        };
        let mut cpu = Session::new(Params::default());
        assert_eq!(gpu.output_size(), cpu.output_size());
        let (y, u, v) = planes(640, 480);
        for (i, rotation) in [0u32, 90, 180, 270].into_iter().enumerate() {
            let image = CameraImage {
                y: Plane { data: &y, row_stride: 640, pixel_stride: 1 },
                u: Plane { data: &u, row_stride: 320, pixel_stride: 1 },
                v: Plane { data: &v, row_stride: 320, pixel_stride: 1 },
                width: 640,
                height: 480,
                rotation,
                mirror: rotation == 270,
            };
            let t = i as i64 * 33_366_667;
            let a = cpu.push_frame(&image, t).unwrap().to_vec();
            let b = gpu.push_frame(&image, t).unwrap();
            let mean = a.iter().zip(b).map(|(x, y)| (*x as f64 - *y as f64).abs()).sum::<f64>() / a.len() as f64;
            eprintln!("rotation {rotation} on {}: mean {mean:.3} LSB", gpu.adapter_name());
            assert!(mean < 1.0, "rotation {rotation}: mean {mean}");
        }
    }
}
