//! Small C ABI for render hosts such as Blender, plus a safe Rust API used by
//! hosts that link the crate directly (the OpenFX plugin does).
//!
//! The host passes one scene-linear, float32 RGBA image for each rendered frame.
//! A processor keeps VHS state between calls and advances the tape at the
//! requested render frame rate.

use rarvs_ntsc::{LinearFrame, Params, Pipeline};
use rayon::prelude::*;
use std::ffi::c_void;
use std::slice;

pub mod display;
pub mod knobs;

const OK: i32 = 0;
const ERR_ARGUMENT: i32 = -1;
const ERR_BUFFER: i32 = -2;
const ERR_FRAME_SIZE: i32 = -3;
const ERR_ALPHA_MODE: i32 = -4;

/// Why [`Processor::process_rgba_f32`] rejected a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessError {
    Argument,
    Buffer,
    FrameSize,
    AlphaMode,
}

impl ProcessError {
    fn code(self) -> i32 {
        match self {
            Self::Argument => ERR_ARGUMENT,
            Self::Buffer => ERR_BUFFER,
            Self::FrameSize => ERR_FRAME_SIZE,
            Self::AlphaMode => ERR_ALPHA_MODE,
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::Argument => "input and output pointers must be non-null",
            Self::Buffer => "output buffer is too small",
            Self::FrameSize => "input must contain width * height * 4 float samples",
            Self::AlphaMode => "alpha_mode must be 0 (straight) or 1 (premultiplied)",
        }
    }
}

/// Stateful VHS processor shared by the C ABI and the OpenFX plugin.
pub struct Processor {
    pipeline: Pipeline,
    fps_num: u32,
    fps_den: u32,
    /// Fractional fields carried into the next host frame (fixed-point numerator).
    field_remainder: u128,
    frames_processed: u64,
    last_error: String,
}

impl Processor {
    /// Create a processor from simulation parameters and the host frame rate.
    ///
    /// `fps_num / fps_den` is the host render frame rate. The rational field
    /// rate decides how many NTSC/PAL fields advance per host frame.
    pub fn new(params: Params, fps_num: u32, fps_den: u32) -> Result<Self, String> {
        if fps_num == 0 || fps_den == 0 {
            return Err("render frame rate must be positive".to_string());
        }
        let pipeline = Pipeline::new(params);
        let (_, field_rate_den) = pipeline.standard().field_rate_ratio;
        let fields_denominator = field_rate_den as u128 * fps_num as u128;
        Ok(Self {
            pipeline,
            fps_num,
            fps_den,
            // Round the first frame to the nearest field count so it normally
            // contains both interlaced parities instead of starting half blank.
            field_remainder: fields_denominator / 2,
            frames_processed: 0,
            last_error: String::new(),
        })
    }

    pub fn params(&self) -> &Params {
        self.pipeline.params()
    }

    /// Resolution of the internal simulation grid (754x480 for NTSC,
    /// 768x576 for PAL). Passing frames of this size to
    /// [`Self::process_rgba_f32`] avoids both resizes.
    pub fn core_size(&self) -> (usize, usize) {
        self.pipeline.input_size()
    }

    /// Replace the simulation parameters without resetting the tape state.
    ///
    /// Changing the television standard rebuilds the pipeline's internal state
    /// (the image size changes); the frame counter is preserved.
    pub fn set_params(&mut self, params: Params) {
        self.pipeline.set_params(params);
    }

    /// Drop all tape/decoder state and restart the simulation at the same
    /// frame rate. Call this on seeks, discontinuities, or a new sequence.
    pub fn reset(&mut self) {
        self.pipeline = Pipeline::new(self.pipeline.params().clone());
        let (_, field_rate_den) = self.pipeline.standard().field_rate_ratio;
        self.field_remainder = (field_rate_den as u128 * self.fps_num as u128) / 2;
        self.frames_processed = 0;
        self.last_error.clear();
    }

    pub fn last_error(&self) -> &str {
        &self.last_error
    }

    /// Process one host frame from scene-linear float32 RGBA.
    ///
    /// `alpha_mode` is 0 for straight alpha or 1 for premultiplied alpha.
    /// Output dimensions match the input dimensions. `input` and `output` each
    /// contain `width * height * 4` float samples.
    pub fn process_rgba_f32(
        &mut self,
        input: &[f32],
        output: &mut [f32],
        width: usize,
        height: usize,
        alpha_mode: u32,
    ) -> Result<(), ProcessError> {
        self.last_error.clear();
        let Some(pixel_count) = width.checked_mul(height) else {
            return Err(self.fail(ProcessError::FrameSize, "frame dimensions overflow"));
        };
        let Some(required_samples) = pixel_count.checked_mul(4) else {
            return Err(self.fail(ProcessError::FrameSize, "frame sample count overflow"));
        };
        if width == 0 || height == 0 || input.len() != required_samples {
            return Err(self.fail(ProcessError::FrameSize, ProcessError::FrameSize.message()));
        }
        if output.len() < required_samples {
            return Err(self.fail(ProcessError::Buffer, ProcessError::Buffer.message()));
        }
        if alpha_mode > 1 {
            return Err(self.fail(ProcessError::AlphaMode, ProcessError::AlphaMode.message()));
        }

        let mut rgb = Vec::with_capacity(pixel_count * 3);
        for rgba in input.chunks_exact(4) {
            let alpha = finite_unit(rgba[3]);
            for &channel in &rgba[..3] {
                let channel = finite_nonnegative(channel);
                let linear = if alpha <= 1e-8 {
                    0.0
                } else if alpha_mode == 1 {
                    channel / alpha
                } else {
                    channel
                };
                rgb.push(finite_nonnegative(linear));
            }
        }
        let Some(frame) = LinearFrame::from_raw(width, height, rgb) else {
            return Err(self.fail(
                ProcessError::FrameSize,
                "failed to create linear input frame",
            ));
        };

        let (field_rate_num, field_rate_den) = self.pipeline.standard().field_rate_ratio;
        let fields_numerator = field_rate_num as u128 * self.fps_den as u128;
        let fields_denominator = field_rate_den as u128 * self.fps_num as u128;
        self.field_remainder += fields_numerator;
        let mut fields = (self.field_remainder / fields_denominator) as usize;
        self.field_remainder %= fields_denominator;
        // Even when the host asks for more frames per second than the tape can
        // produce fields, initialize the first output from the first input frame.
        if self.frames_processed == 0 && fields == 0 {
            fields = 1;
        }
        for _ in 0..fields {
            self.pipeline.process_field_linear(&frame);
        }

        let decoded = self.pipeline.output();
        // The OpenFX plug-in resizes before calling this, so the common path is
        // an exact 1:1 grid copy. Use a 256-entry display-to-linear table and
        // skip the per-pixel bilinear weights and powf.
        if width == decoded.width && height == decoded.height {
            let lut: [f32; 256] = std::array::from_fn(|i| (i as f32 / 255.0).powf(2.2));
            output[..required_samples]
                .par_chunks_exact_mut(4)
                .enumerate()
                .for_each(|(i, dst)| {
                    let src_alpha = finite_unit(input[i * 4 + 3]);
                    for channel in 0..3 {
                        let mut linear = lut[decoded.data[i * 4 + channel] as usize];
                        if alpha_mode == 1 {
                            linear *= src_alpha;
                        }
                        dst[channel] = linear;
                    }
                    dst[3] = src_alpha;
                });
            self.frames_processed += 1;
            return Ok(());
        }

        output[..required_samples]
            .par_chunks_mut(width * 4)
            .enumerate()
            .for_each(|(y, row)| {
                let fy = ((y as f32 + 0.5) * decoded.height as f32 / height as f32 - 0.5)
                    .clamp(0.0, (decoded.height - 1) as f32);
                let y0 = fy.floor() as usize;
                let y1 = (y0 + 1).min(decoded.height - 1);
                let wy = fy - y0 as f32;
                for x in 0..width {
                    let fx = ((x as f32 + 0.5) * decoded.width as f32 / width as f32 - 0.5)
                        .clamp(0.0, (decoded.width - 1) as f32);
                    let x0 = fx.floor() as usize;
                    let x1 = (x0 + 1).min(decoded.width - 1);
                    let wx = fx - x0 as f32;
                    let dst = x * 4;
                    let src_alpha = finite_unit(input[(y * width + x) * 4 + 3]);
                    for channel in 0..3 {
                        let sample = |sx: usize, sy: usize| {
                            decoded.data[(sy * decoded.width + sx) * 4 + channel] as f32
                        };
                        let top = sample(x0, y0) * (1.0 - wx) + sample(x1, y0) * wx;
                        let bottom = sample(x0, y1) * (1.0 - wx) + sample(x1, y1) * wx;
                        // The decoder stores display-coded 8-bit video. Convert back
                        // to the scene-linear convention expected by render hosts.
                        let mut linear = ((top * (1.0 - wy) + bottom * wy) / 255.0).powf(2.2);
                        if alpha_mode == 1 {
                            linear *= src_alpha;
                        }
                        row[dst + channel] = linear;
                    }
                    row[dst + 3] = src_alpha;
                }
            });
        self.frames_processed += 1;
        Ok(())
    }

    fn fail(&mut self, code: ProcessError, message: &str) -> ProcessError {
        self.last_error.clear();
        self.last_error.push_str(message);
        code
    }
}

/// Create a stateful processor from a serialized `rarvs_ntsc::Params` value.
///
/// `fps_num / fps_den` is the host render frame rate. On failure this returns
/// null and writes a UTF-8 error message into `error_buffer` when provided.
///
/// # Safety
/// `params_json` must point to `params_json_len` readable bytes unless the
/// length is zero. If `error_capacity` is nonzero, `error_buffer` must point to
/// that many writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vhs_processor_new(
    params_json: *const u8,
    params_json_len: usize,
    fps_num: u32,
    fps_den: u32,
    error_buffer: *mut u8,
    error_capacity: usize,
) -> *mut c_void {
    if params_json.is_null() && params_json_len != 0 {
        unsafe { write_error(error_buffer, error_capacity, "params_json is null") };
        return std::ptr::null_mut();
    }

    // SAFETY: the caller provides a readable byte range of params_json_len bytes.
    let bytes = if params_json_len == 0 {
        &[]
    } else {
        unsafe { slice::from_raw_parts(params_json, params_json_len) }
    };
    let params: Params = match serde_json::from_slice(bytes) {
        Ok(params) => params,
        Err(error) => {
            unsafe {
                write_error(
                    error_buffer,
                    error_capacity,
                    &format!("invalid params JSON: {error}"),
                )
            };
            return std::ptr::null_mut();
        }
    };

    match Processor::new(params, fps_num, fps_den) {
        Ok(processor) => Box::into_raw(Box::new(processor)).cast(),
        Err(error) => {
            unsafe { write_error(error_buffer, error_capacity, &error) };
            std::ptr::null_mut()
        }
    }
}

/// Create a processor from the host knobs, a JSON object matching
/// [`knobs::Knobs`]. Missing fields keep their defaults. Failure is reported
/// like `vhs_processor_new`.
///
/// # Safety
/// `knobs_json` must point to `knobs_json_len` readable bytes unless the
/// length is zero. If `error_capacity` is nonzero, `error_buffer` must point to
/// that many writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vhs_processor_new_knobs(
    knobs_json: *const u8,
    knobs_json_len: usize,
    fps_num: u32,
    fps_den: u32,
    error_buffer: *mut u8,
    error_capacity: usize,
) -> *mut c_void {
    if knobs_json.is_null() && knobs_json_len != 0 {
        unsafe { write_error(error_buffer, error_capacity, "knobs_json is null") };
        return std::ptr::null_mut();
    }
    // SAFETY: the caller provides a readable byte range of knobs_json_len bytes.
    let bytes = if knobs_json_len == 0 {
        &b"{}"[..]
    } else {
        unsafe { slice::from_raw_parts(knobs_json, knobs_json_len) }
    };
    let processor = serde_json::from_slice::<knobs::Knobs>(bytes)
        .map_err(|error| format!("invalid knobs JSON: {error}"))
        .and_then(|values| knobs::build(&values))
        .and_then(|params| Processor::new(params, fps_num, fps_den));
    match processor {
        Ok(processor) => Box::into_raw(Box::new(processor)).cast(),
        Err(error) => {
            unsafe { write_error(error_buffer, error_capacity, &error) };
            std::ptr::null_mut()
        }
    }
}

/// Destroy a processor returned by `vhs_processor_new`.
///
/// # Safety
/// `handle` must be null or a live handle returned by `vhs_processor_new` that
/// has not already been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vhs_processor_free(handle: *mut c_void) {
    if !handle.is_null() {
        // SAFETY: handle must be a live value returned by vhs_processor_new.
        drop(unsafe { Box::from_raw(handle.cast::<Processor>()) });
    }
}

/// Return the last error message as UTF-8, including a trailing NUL when it
/// fits. The return value is the required capacity including that NUL.
///
/// # Safety
/// `handle` must be null or a live processor handle. If `error_capacity` is
/// nonzero, `error_buffer` must point to that many writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vhs_processor_last_error(
    handle: *const c_void,
    error_buffer: *mut u8,
    error_capacity: usize,
) -> usize {
    if handle.is_null() {
        return unsafe { write_error(error_buffer, error_capacity, "processor handle is null") };
    }
    // SAFETY: handle must be a live value returned by vhs_processor_new.
    let processor = unsafe { &*handle.cast::<Processor>() };
    unsafe { write_error(error_buffer, error_capacity, processor.last_error()) }
}

/// Process one Blender/render-host frame from scene-linear float32 RGBA.
///
/// `alpha_mode` is 0 for straight alpha or 1 for premultiplied alpha. Output
/// dimensions match the input dimensions. RGB output is scene-linear float32;
/// alpha is preserved from the input. Input and output buffers each contain
/// `width * height * 4` float samples.
///
/// # Safety
/// `handle` must be a live processor handle. `input` must point to
/// `input_samples` readable floats and `output` to `output_samples` writable
/// floats. The input and output ranges must not overlap.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vhs_processor_process_rgba_f32(
    handle: *mut c_void,
    input: *const f32,
    input_samples: usize,
    output: *mut f32,
    output_samples: usize,
    width: usize,
    height: usize,
    alpha_mode: u32,
) -> i32 {
    if handle.is_null() {
        return ERR_ARGUMENT;
    }
    // SAFETY: handle is checked above and must be a live processor pointer.
    let processor = unsafe { &mut *handle.cast::<Processor>() };
    if input.is_null() || output.is_null() {
        processor.last_error.clear();
        processor
            .last_error
            .push_str(ProcessError::Argument.message());
        return ERR_ARGUMENT;
    }

    // SAFETY: the caller provides readable/writable ranges of the given sizes.
    let input = unsafe { slice::from_raw_parts(input, input_samples) };
    let output = unsafe { slice::from_raw_parts_mut(output, output_samples) };
    match processor.process_rgba_f32(input, output, width, height, alpha_mode) {
        Ok(()) => OK,
        Err(error) => error.code(),
    }
}

fn finite_nonnegative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

fn finite_unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

unsafe fn write_error(buffer: *mut u8, capacity: usize, message: &str) -> usize {
    let required = message.len() + 1;
    if !buffer.is_null() && capacity > 0 {
        let count = message.len().min(capacity - 1);
        // SAFETY: caller supplies writable buffer of `capacity` bytes.
        unsafe {
            std::ptr::copy_nonoverlapping(message.as_ptr(), buffer, count);
            *buffer.add(count) = 0;
        }
    }
    required
}
