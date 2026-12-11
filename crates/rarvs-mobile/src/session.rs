//! Platform-independent camera session: YUV camera frames in, VHS RGBA out.

use rarvs_fx::audio::AudioProcessor;
use rarvs_ntsc::params::TransportParams;
use rarvs_ntsc::{Params, Pipeline, RgbFrame};
use rayon::prelude::*;
use std::time::{Duration, Instant};

pub const AUDIO_SAMPLE_RATE: u32 = 48_000;

/// Upper bound of fields simulated per camera frame. When the phone cannot keep
/// up, the tape runs slow instead of queueing ever more work.
const MAX_FIELDS_PER_FRAME: u64 = 2;

/// How much of a disturbance remains after each field (about 0.4 s to settle).
const DISTURBANCE_DECAY: f32 = 0.88;

/// One plane of an Android `YUV_420_888` image.
#[derive(Clone, Copy)]
pub struct Plane<'a> {
    pub data: &'a [u8],
    pub row_stride: usize,
    pub pixel_stride: usize,
}

impl Plane<'_> {
    fn at(&self, x: usize, y: usize) -> u8 {
        self.data[y * self.row_stride + x * self.pixel_stride]
    }

    pub(crate) fn covers(&self, width: usize, height: usize) -> bool {
        width > 0
            && height > 0
            && (height - 1)
                .checked_mul(self.row_stride)
                .zip((width - 1).checked_mul(self.pixel_stride))
                .and_then(|(a, b)| a.checked_add(b))
                .is_some_and(|last| last < self.data.len())
    }
}

#[derive(Clone, Copy)]
pub struct CameraImage<'a> {
    pub y: Plane<'a>,
    pub u: Plane<'a>,
    pub v: Plane<'a>,
    pub width: usize,
    pub height: usize,
    /// Clockwise rotation (0, 90, 180, 270) that makes the image upright.
    pub rotation: u32,
    /// Mirror horizontally after rotating (front camera).
    pub mirror: bool,
}

impl CameraImage<'_> {
    /// The planes cover the stated size (4:2:0).
    pub(crate) fn is_complete(&self) -> bool {
        let (w, h) = (self.width, self.height);
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        self.y.covers(w, h) && self.u.covers(cw, ch) && self.v.covers(cw, ch)
    }
}

/// Center-crop the upright camera image to 4:3 and scale it into `out`.
/// `out` has non-square pixels but covers a 4:3 screen.
fn convert(image: &CameraImage, out: &mut RgbFrame) {
    let (iw, ih) = (image.width, image.height);
    let (uw, uh) = if image.rotation % 180 == 90 { (ih, iw) } else { (iw, ih) };
    let (cw, ch) = if uw as f32 / uh as f32 > 4.0 / 3.0 {
        (uh as f32 * 4.0 / 3.0, uh as f32)
    } else {
        (uw as f32, uw as f32 * 3.0 / 4.0)
    };
    let (ox, oy) = ((uw as f32 - cw) * 0.5, (uh as f32 - ch) * 0.5);
    let (w, h) = (out.width, out.height);
    out.data.par_chunks_mut(w * 3).enumerate().for_each(|(y, row)| {
        let uy = ((oy + (y as f32 + 0.5) * ch / h as f32) as usize).min(uh - 1);
        for (x, px) in row.chunks_exact_mut(3).enumerate() {
            let mut ux = ((ox + (x as f32 + 0.5) * cw / w as f32) as usize).min(uw - 1);
            if image.mirror {
                ux = uw - 1 - ux;
            }
            let (sx, sy) = match image.rotation % 360 {
                90 => (uy, ih - 1 - ux),
                180 => (iw - 1 - ux, ih - 1 - uy),
                270 => (iw - 1 - uy, ux),
                _ => (ux, uy),
            };
            // CameraX delivers full-range BT.601.
            let luma = image.y.at(sx, sy) as f32;
            let u = image.u.at(sx / 2, sy / 2) as f32 - 128.0;
            let v = image.v.at(sx / 2, sy / 2) as f32 - 128.0;
            px[0] = (luma + 1.402 * v) as u8;
            px[1] = (luma - 0.344 * u - 0.714 * v) as u8;
            px[2] = (luma + 1.772 * u) as u8;
        }
    });
}

/// Where the time of the last [`Session::push_frame`] went.
#[derive(Clone, Copy, Default)]
pub struct FrameStats {
    /// Fields simulated for the camera frame.
    pub fields: u32,
    /// YUV to RGB conversion, cropping and rotation.
    pub convert: Duration,
    /// Pipeline stages, summed over the fields.
    pub input: Duration,
    pub camera: Duration,
    pub encode: Duration,
    pub tape: Duration,
    pub rf: Duration,
    pub decode: Duration,
    pub capture: Duration,
    /// The frame was processed by [`crate::gpu::GpuSession`], which does not
    /// split the stages: `gpu` covers the fields and the readback.
    pub on_gpu: bool,
    pub gpu: Duration,
}

/// Upset the tape transport by a disturbance of strength `d` (0 to 1).
pub(crate) fn disturbed(t: &mut TransportParams, d: f32) {
    if d > 0.0 {
        t.tracking_error = t.tracking_error.max(0.8 * d);
        t.tracking_speed += 12.0 * d;
        t.jitter_samples += 5.0 * d * d;
        t.vertical_jitter += 6.0 * d * d;
        t.skew_samples += 24.0 * d;
    }
}

/// The disturbance that remains after one field.
pub(crate) fn settle(d: f32) -> f32 {
    let d = d * DISTURBANCE_DECAY;
    if d < 0.02 { 0.0 } else { d }
}

pub struct Session {
    pipeline: Pipeline,
    input: RgbFrame,
    /// Parameters as chosen in the app; the disturbance is applied on top.
    params: Params,
    /// Timestamp of the first frame and number of fields produced since then.
    clock: Option<(i64, u64)>,
    /// Picture instability from shaking or swiping, 0 (steady) to 1.
    disturbance: f32,
    stats: FrameStats,
}

/// The sound track. It is separate from [`Session`] so that it never waits for
/// a video frame, which would lose microphone samples on a slow device.
pub struct Sound {
    processor: AudioProcessor,
    params: Params,
}

fn audio_processor(p: &Params) -> AudioProcessor {
    AudioProcessor::new(&p.audio, &p.audio_env(), AUDIO_SAMPLE_RATE)
}

impl Sound {
    pub fn new(params: Params) -> Self {
        Self { processor: audio_processor(&params), params }
    }

    pub fn set_params(&mut self, params: Params) {
        let old = &self.params;
        // Rebuilding the audio chain clears its state, so only do it when needed.
        if old.audio != params.audio
            || old.standard != params.standard
            || old.seed != params.seed
            || old.tape != params.tape
            || old.transport != params.transport
            || old.rf != params.rf
        {
            self.processor = audio_processor(&params);
        }
        self.params = params;
    }

    /// Process interleaved stereo samples at [`AUDIO_SAMPLE_RATE`] in place.
    pub fn process(&mut self, samples: &mut [f32]) {
        if !self.params.audio.enabled {
            return;
        }
        let even = samples.len() & !1;
        self.processor.process(&mut samples[..even]);
    }
}

impl Session {
    pub fn new(params: Params) -> Self {
        let (w, h) = params.tv().image_size();
        Self {
            pipeline: Pipeline::new(params.clone()),
            input: RgbFrame::new(w, h),
            params,
            clock: None,
            disturbance: 0.0,
            stats: FrameStats::default(),
        }
    }

    /// Timings of the last frame, for the on-screen profiler.
    pub fn stats(&self) -> FrameStats {
        self.stats
    }

    /// Changes with the television standard.
    pub fn output_size(&self) -> (usize, usize) {
        self.pipeline.output_size()
    }

    pub fn set_params(&mut self, params: Params) {
        let standard_changed = !std::ptr::eq(self.params.tv(), params.tv());
        self.params = params;
        self.apply();
        if standard_changed {
            let (w, h) = self.pipeline.input_size();
            self.input = RgbFrame::new(w, h);
            self.clock = None;
        }
    }

    /// Upset the tape transport, as tilting the camera or swiping the screen
    /// does. `amount` is 0..1; it wears off over the following fields.
    pub fn disturb(&mut self, amount: f32) {
        if amount.is_finite() {
            self.disturbance = self.disturbance.max(amount.clamp(0.0, 1.0));
        }
    }

    fn apply(&mut self) {
        let mut p = self.params.clone();
        disturbed(&mut p.transport, self.disturbance);
        self.pipeline.set_params(p);
    }

    /// Feed one camera frame and return the picture as RGBA8. The number of
    /// simulated fields follows the camera timestamps.
    pub fn push_frame(&mut self, image: &CameraImage, timestamp_ns: i64) -> Result<&[u8], &'static str> {
        if !image.is_complete() {
            return Err("camera plane is smaller than the image");
        }
        let started = Instant::now();
        convert(image, &mut self.input);
        let mut stats = FrameStats { convert: started.elapsed(), ..FrameStats::default() };
        if self.disturbance > 0.0 {
            self.apply();
        }

        let (num, den) = self.pipeline.standard().field_rate_ratio;
        let (start, done) = *self.clock.get_or_insert((timestamp_ns, 0));
        let elapsed = timestamp_ns.saturating_sub(start).max(0) as u128;
        let due = (elapsed * num as u128 / (den as u128 * 1_000_000_000)) as u64 + MAX_FIELDS_PER_FRAME;
        let fields = due.saturating_sub(done).min(MAX_FIELDS_PER_FRAME);
        for _ in 0..fields {
            self.pipeline.process_field(&self.input);
            let t = &self.pipeline.timings;
            stats.fields += 1;
            stats.input += t.input;
            stats.camera += t.camera;
            stats.encode += t.encode;
            stats.tape += t.tape;
            stats.rf += t.rf;
            stats.decode += t.decode;
            stats.capture += t.capture;
            if self.disturbance > 0.0 {
                self.disturbance = settle(self.disturbance);
                self.apply();
            }
        }
        // Skipped fields are dropped rather than caught up later.
        self.clock = Some((start, due.max(done)));
        self.stats = stats;
        Ok(&self.pipeline.output().data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rarvs_ntsc::TvStandard;

    fn gray_planes() -> (Vec<u8>, Vec<u8>) {
        (vec![128; 640 * 480], vec![128; 320 * 240])
    }

    fn image<'a>(y: &'a [u8], c: &'a [u8], rotation: u32) -> CameraImage<'a> {
        let plane = |data, row_stride| Plane { data, row_stride, pixel_stride: 1 };
        CameraImage {
            y: plane(y, 640),
            u: plane(c, 320),
            v: plane(c, 320),
            width: 640,
            height: 480,
            rotation,
            mirror: rotation == 270,
        }
    }

    #[test]
    fn frames_come_out_in_every_orientation() {
        let (y, c) = gray_planes();
        let mut session = Session::new(Params::default());
        let (w, h) = session.output_size();
        for (i, rotation) in [0, 90, 180, 270].into_iter().enumerate() {
            let out = session.push_frame(&image(&y, &c, rotation), i as i64 * 33_000_000).unwrap();
            assert_eq!(out.len(), w * h * 4);
        }
        let out = session.push_frame(&image(&y, &c, 0), 200_000_000).unwrap();
        let center = (h / 2 * w + w / 2) * 4;
        assert!((out[center] as i32 - 128).abs() < 40, "{}", out[center]);
    }

    #[test]
    fn disturbance_distorts_then_settles() {
        let (y, c) = gray_planes();
        let mut calm = Session::new(Params::default());
        let mut shaken = Session::new(Params::default());
        shaken.disturb(1.0);
        let a = calm.push_frame(&image(&y, &c, 0), 0).unwrap().to_vec();
        let b = shaken.push_frame(&image(&y, &c, 0), 0).unwrap().to_vec();
        assert_ne!(a, b);
        for i in 1..30 {
            shaken.push_frame(&image(&y, &c, 0), i * 33_366_667).unwrap();
        }
        assert_eq!(shaken.disturbance, 0.0);
        assert_eq!(shaken.pipeline.params().transport, calm.pipeline.params().transport);
    }

    #[test]
    fn stats_cover_the_fields_of_the_last_frame() {
        let (y, c) = gray_planes();
        let mut session = Session::new(Params::default());
        session.push_frame(&image(&y, &c, 0), 0).unwrap();
        let stats = session.stats();
        assert_eq!(stats.fields, 2);
        assert!(stats.decode > Duration::ZERO);
    }

    #[test]
    fn short_plane_is_rejected() {
        let (y, c) = gray_planes();
        let mut session = Session::new(Params::default());
        assert!(session.push_frame(&image(&y[..1000], &c, 0), 0).is_err());
    }

    #[test]
    fn switching_the_standard_resizes_the_picture() {
        let (y, c) = gray_planes();
        let mut session = Session::new(Params::default());
        session.push_frame(&image(&y, &c, 0), 0).unwrap();
        session.set_params(Params { standard: TvStandard::Pal, ..Params::default() });
        let (w, h) = session.output_size();
        assert_eq!((w, h), (922, 576));
        let out = session.push_frame(&image(&y, &c, 0), 33_000_000).unwrap();
        assert_eq!(out.len(), w * h * 4);
    }

    #[test]
    fn audio_stays_finite_with_odd_length() {
        let mut sound = Sound::new(Params::default());
        let mut buf = vec![0.1f32; 4097];
        sound.process(&mut buf);
        assert!(buf.iter().all(|v| v.is_finite()));
    }
}
