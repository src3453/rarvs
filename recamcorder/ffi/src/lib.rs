//! The C ABI of reCamcorder. `include/recamcorder.h` describes it.

use recam_core::camera::{Camera, Features, Input, Output, PROBES, Probe, Settings};
use recam_core::engine::{Recorder, lock};
use recam_core::mic::MicInput;
use recam_core::params;
use recam_core::sound::Sound;
use std::cell::RefCell;
use std::ffi::{CStr, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;

pub const ABI_VERSION: u32 = 4;
pub const ERROR_ARGUMENT: i32 = -1;
pub const ERROR_SETTINGS: i32 = -2;
pub const ERROR_PANIC: i32 = -3;
const BGRA: u32 = 1;
const BOTTOM_UP: u32 = 2;

pub struct Handle {
    camera: Mutex<Camera>,
    /// Last thing the microphone felt; knocks add up until heard.
    felt: Mutex<MicInput>,
    sound: Mutex<Sound>,
    recorder: Recorder,
    track: Mutex<Option<recam_core::sound::Track>>,
    error: Mutex<String>,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct RecamInput {
    pub clock: f64,
    pub tape_seconds: f64,
    pub dt: f32,
    pub aim_pitch: f32,
    pub aim_yaw: f32,
    pub ground_speed: f32,
    pub fall_speed: f32,
    pub air_speed: f32,
    pub facing: f32,
    pub zoom: f32,
    pub focus: f32,
    pub level: f32,
    pub impact: f32,
    pub on_ground: i32,
    pub under_water: i32,
    pub outdoors: i32,
    pub recording: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct RecamOutput {
    pub pitch: f32,
    pub yaw: f32,
    pub roll: f32,
    pub down: f32,
    pub fov: f32,
    pub digital: f32,
    pub magnification: f32,
    pub zoom_at: f32,
    pub focus: f32,
    pub blur: f32,
    pub iris: f32,
    pub af_reach: f32,
    pub gain: f32,
    pub noise: f32,
    pub shutter: f32,
    pub distortion: f32,
    pub vignette: f32,
    pub glare: f32,
    pub glare_knee: f32,
    pub flare: f32,
    pub dirt: f32,
    pub lens_x: f32,
    pub lens_y: f32,
    pub smear: f32,
    pub smear_threshold: f32,
    pub smear_length: f32,
    pub infrared: f32,
    pub light: f32,
    pub shock: f32,
    pub shock_time: f32,
    pub searching: i32,
    pub night: i32,
    pub iris_blades: i32,
}

impl From<&Output> for RecamOutput {
    fn from(o: &Output) -> Self {
        Self {
            pitch: o.pitch,
            yaw: o.yaw,
            roll: o.roll,
            down: o.down,
            fov: o.fov,
            digital: o.digital,
            magnification: o.magnification,
            zoom_at: o.zoom_at,
            focus: o.focus,
            blur: o.blur,
            iris: o.iris,
            af_reach: o.af_reach,
            gain: o.gain,
            noise: o.noise,
            shutter: o.shutter,
            distortion: o.distortion,
            vignette: o.vignette,
            glare: o.glare,
            glare_knee: o.glare_knee,
            flare: o.flare,
            dirt: o.dirt,
            lens_x: o.lens_x,
            lens_y: o.lens_y,
            smear: o.smear,
            smear_threshold: o.smear_threshold,
            smear_length: o.smear_length,
            infrared: o.infrared,
            light: o.light,
            shock: o.shock,
            shock_time: o.shock_time,
            searching: o.searching as i32,
            night: o.night as i32,
            iris_blades: o.iris_blades as i32,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct RecamProbe {
    pub metres: f32,
    pub light: f32,
}

struct Failure(i32, String);
type Outcome = Result<i32, Failure>;

fn argument<T>(message: &str) -> Result<T, Failure> {
    Err(Failure(ERROR_ARGUMENT, message.into()))
}

thread_local! {
    /// Why `recam_create` failed.
    static CREATE_ERROR: RefCell<String> = const { RefCell::new(String::new()) };
}

/// No panic may cross into the host.
unsafe fn with(handle: *const Handle, body: impl FnOnce(&Handle) -> Outcome) -> i32 {
    let Some(handle) = (unsafe { handle.as_ref() }) else { return ERROR_ARGUMENT };
    let result = catch_unwind(AssertUnwindSafe(|| body(handle)));
    match result.unwrap_or_else(|_| Err(Failure(ERROR_PANIC, "internal error (panic)".into()))) {
        Ok(value) => value,
        Err(Failure(code, message)) => {
            *lock(&handle.error) = message;
            code
        }
    }
}

unsafe fn text<'a>(p: *const c_char) -> Result<&'a str, Failure> {
    if p.is_null() {
        return Ok("");
    }
    unsafe { CStr::from_ptr(p) }.to_str().or_else(|_| argument("the text is not UTF-8"))
}

/// Returns the size needed; writes as much as fits, always with a zero.
unsafe fn give(value: &str, out: *mut c_char, size: u32) -> u32 {
    if !out.is_null() && size > 0 {
        let mut n = value.len().min(size as usize - 1);
        while !value.is_char_boundary(n) {
            n -= 1;
        }
        unsafe {
            std::ptr::copy_nonoverlapping(value.as_ptr(), out.cast(), n);
            *out.add(n) = 0;
        }
    }
    value.len() as u32 + 1
}

#[unsafe(no_mangle)]
pub extern "C" fn recam_abi_version() -> u32 {
    ABI_VERSION
}

#[unsafe(no_mangle)]
pub extern "C" fn recam_create(features: u32, seed: u64) -> *mut Handle {
    let made = catch_unwind(|| {
        let handle = Handle {
            camera: Mutex::new(Camera::new(Settings::default(), Features(features), seed)),
            felt: Mutex::new(MicInput::default()),
            sound: Mutex::new(Sound::new()),
            recorder: Recorder::new(),
            track: Mutex::new(None),
            error: Mutex::new(String::new()),
        };
        set_tape(&handle, "{}", "").map_err(|e| e.1)?;
        handle.recorder.start();
        Ok(Box::into_raw(Box::new(handle)))
    });
    made.unwrap_or_else(|_| Err("internal error (panic)".to_string())).unwrap_or_else(|message| {
        CREATE_ERROR.with(|e| *e.borrow_mut() = message);
        std::ptr::null_mut()
    })
}

/// # Safety
/// `handle` must come from `recam_create` and not be used by anyone any more.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn recam_destroy(handle: *mut Handle) {
    if !handle.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| drop(unsafe { Box::from_raw(handle) })));
    }
}

/// # Safety
/// `out` must have room for `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn recam_last_error(handle: *const Handle, out: *mut c_char, size: u32) -> u32 {
    let message = match unsafe { handle.as_ref() } {
        // The simulation thread reports on its own.
        Some(h) => Some(h.recorder.error()).filter(|e| !e.is_empty()).unwrap_or_else(|| lock(&h.error).clone()),
        None => CREATE_ERROR.with(|e| e.borrow().clone()),
    };
    unsafe { give(&message, out, size) }
}

fn apply_track(handle: &Handle) {
    let record = lock(&handle.camera).settings().records_sound();
    let track = lock(&handle.track).clone().filter(|_| record);
    lock(&handle.sound).set_track(track);
}

fn set_tape(handle: &Handle, knobs: &str, overrides: &str) -> Outcome {
    let knobs = if knobs.is_empty() { "{}" } else { knobs };
    let params = params::effective(knobs, overrides).map_err(|e| Failure(ERROR_SETTINGS, e))?;
    let clean = params::clean(knobs, overrides).map_err(|e| Failure(ERROR_SETTINGS, e))?;
    *lock(&handle.track) = params.audio.enabled.then(|| (params.audio.clone(), params.audio_env()));
    handle.recorder.set_tape(params, clean);
    apply_track(handle);
    Ok(0)
}

/// # Safety
/// `json` must be a text that ends with a zero.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn recam_set_settings(handle: *mut Handle, json: *const c_char) -> i32 {
    unsafe {
        with(handle, |h| {
            let settings = Settings::from_json(text(json)?).map_err(|e| Failure(ERROR_SETTINGS, e))?;
            lock(&h.sound).set_mic(settings.mic());
            h.recorder.set_view(settings.view());
            lock(&h.camera).set_settings(settings);
            apply_track(h);
            Ok(0)
        })
    }
}

/// # Safety
/// Both must be texts that end with a zero, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn recam_set_tape(handle: *mut Handle, knobs: *const c_char, params: *const c_char) -> i32 {
    unsafe { with(handle, |h| set_tape(h, text(knobs)?, text(params)?)) }
}

/// # Safety
/// `handle` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn recam_rest(handle: *mut Handle) -> i32 {
    let rest = |h: &Handle| {
        lock(&h.camera).rest();
        Ok(0)
    };
    unsafe { with(handle, rest) }
}

/// # Safety
/// `handle` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn recam_refocus(handle: *mut Handle) -> i32 {
    let refocus = |h: &Handle| {
        lock(&h.camera).refocus();
        Ok(0)
    };
    unsafe { with(handle, refocus) }
}

/// # Safety
/// The pointers must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn recam_step(handle: *mut Handle, input: *const RecamInput, output: *mut RecamOutput) -> i32 {
    unsafe {
        with(handle, |h| {
            let (Some(i), Some(output)) = (input.as_ref(), output.as_mut()) else {
                return argument("input and output must not be null");
            };
            let mut camera = lock(&h.camera);
            let whole = camera.settings().ae_whole;
            let result = camera.step(&Input {
                dt: i.dt,
                aim_pitch: i.aim_pitch,
                aim_yaw: i.aim_yaw,
                ground_speed: i.ground_speed,
                fall_speed: i.fall_speed,
                on_ground: i.on_ground != 0,
                air_speed: i.air_speed,
                facing: i.facing,
                under_water: i.under_water != 0,
                outdoors: i.outdoors != 0,
                zoom: i.zoom,
                focus: i.focus,
                recording: i.recording != 0,
                tape_seconds: (i.tape_seconds >= 0.0).then_some(i.tape_seconds),
                clock: i.clock,
                level: if i.level >= 0.0 { Some(i.level) } else { h.recorder.level(whole) },
                impact: i.impact,
            });
            *output = result.into();
            h.recorder.hit(result.shock, result.shock_time);
            let osd = camera.osd(h.recorder.size());
            let now = camera.take_mic();
            drop(camera);
            h.recorder.set_osd(osd);
            let mut felt = lock(&h.felt);
            *felt = MicInput { bump: (felt.bump + now.bump).min(1.0), ..now };
            Ok(0)
        })
    }
}

/// # Safety
/// `x` and `y` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn recam_probe_place(index: u32, x: *mut f32, y: *mut f32) -> i32 {
    match (PROBES.get(index as usize), unsafe { x.as_mut() }, unsafe { y.as_mut() }) {
        (Some(place), Some(x), Some(y)) => {
            (*x, *y) = (place.0, place.1);
            0
        }
        _ => ERROR_ARGUMENT,
    }
}

/// # Safety
/// `probes` must point to `count` probes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn recam_set_probes(handle: *mut Handle, probes: *const RecamProbe, count: u32) -> i32 {
    unsafe {
        with(handle, |h| {
            if probes.is_null() || count as usize != PROBES.len() {
                return argument("recam_set_probes expects RECAM_PROBES points");
            }
            let given = std::slice::from_raw_parts(probes, PROBES.len());
            let probes = std::array::from_fn(|i| Probe { metres: given[i].metres, light: given[i].light });
            lock(&h.camera).set_probes(&probes);
            Ok(0)
        })
    }
}

/// # Safety
/// `out` must have room for `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn recam_osd(handle: *const Handle, width: u32, height: u32, stamp: i32, out: *mut c_char, size: u32) -> u32 {
    let Some(handle) = (unsafe { handle.as_ref() }) else { return 0 };
    let osd = catch_unwind(AssertUnwindSafe(|| lock(&handle.camera).osd((width.min(8192), height.min(8192)))));
    match osd {
        Ok(Some(osd)) => unsafe { give(if stamp != 0 { &osd.stamp } else { &osd.display }, out, size) },
        _ => 0,
    }
}

/// # Safety
/// `width` and `height` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn recam_picture_size(handle: *const Handle, width: *mut u32, height: *mut u32) -> i32 {
    unsafe {
        with(handle, |h| {
            let (Some(width), Some(height)) = (width.as_mut(), height.as_mut()) else {
                return argument("width and height must not be null");
            };
            (*width, *height) = h.recorder.size();
            Ok(0)
        })
    }
}

/// Row length to use, and the bytes from the first to the end of the last row.
fn layout(width: u32, height: u32, stride: u32) -> Result<(usize, usize), Failure> {
    if width == 0 || height == 0 || width > 16384 || height > 16384 {
        return argument("the size of the picture is out of range");
    }
    let row = width as usize * 4;
    let stride = if stride == 0 { row } else { stride as usize };
    if stride < row {
        return argument("the stride is shorter than a row");
    }
    Ok((stride, stride * (height as usize - 1) + row))
}

fn copy_row(from: &[u8], to: &mut [u8], swap: bool) {
    to.copy_from_slice(from);
    if swap {
        to.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
    }
}

/// # Safety
/// `pixels` must hold a picture of this layout.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn recam_push_picture(
    handle: *mut Handle,
    pixels: *const u8,
    width: u32,
    height: u32,
    stride: u32,
    flags: u32,
) -> i32 {
    unsafe {
        with(handle, |h| {
            let (stride, size) = layout(width, height, stride)?;
            if pixels.is_null() {
                return argument("pixels must not be null");
            }
            let pixels = std::slice::from_raw_parts(pixels, size);
            let (row, height_) = (width as usize * 4, height as usize);
            h.recorder.push_input(width, height, |bgra| {
                for (y, to) in bgra.chunks_exact_mut(row).enumerate() {
                    let y = if flags & BOTTOM_UP != 0 { height_ - 1 - y } else { y };
                    copy_row(&pixels[y * stride..][..row], to, flags & BGRA == 0);
                }
            });
            Ok(0)
        })
    }
}

/// # Safety
/// `pixels` must have room for `size` bytes; `serial` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn recam_pull_picture(
    handle: *mut Handle,
    pixels: *mut u8,
    size: u32,
    stride: u32,
    flags: u32,
    serial: *mut u64,
) -> i32 {
    unsafe {
        with(handle, |h| {
            let Some(serial) = serial.as_mut() else { return argument("serial must not be null") };
            let picture = lock(&h.recorder.output);
            if picture.seq == 0 || picture.seq == *serial {
                return Ok(0);
            }
            let (stride, needed) = layout(picture.width, picture.height, stride)?;
            if pixels.is_null() || (size as usize) < needed {
                return argument("the buffer is too small for recam_picture_size()");
            }
            let pixels = std::slice::from_raw_parts_mut(pixels, needed);
            let (row, height) = (picture.width as usize * 4, picture.height as usize);
            for (y, from) in picture.bgra.chunks_exact(row).enumerate() {
                let y = if flags & BOTTOM_UP != 0 { height - 1 - y } else { y };
                copy_row(from, &mut pixels[y * stride..][..row], flags & BGRA == 0);
            }
            *serial = picture.seq;
            Ok(1)
        })
    }
}

/// # Safety
/// `samples` must hold `frames * channels` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn recam_process_sound(handle: *mut Handle, samples: *mut f32, frames: u32, channels: u32, rate: u32) -> i32 {
    unsafe {
        with(handle, |h| {
            if samples.is_null() || !(1..=32).contains(&channels) || !(8000..=384_000).contains(&rate) {
                return argument("invalid sound format");
            }
            let samples = std::slice::from_raw_parts_mut(samples, frames as usize * channels as usize);
            let felt = {
                let mut felt = lock(&h.felt);
                MicInput { bump: std::mem::take(&mut felt.bump), ..*felt }
            };
            lock(&h.sound).process(samples, channels as usize, rate, felt);
            Ok(0)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn error(h: *const Handle) -> String {
        let mut buffer = [0 as c_char; 200];
        unsafe {
            recam_last_error(h, buffer.as_mut_ptr(), 200);
            CStr::from_ptr(buffer.as_ptr()).to_str().unwrap().into()
        }
    }

    #[test]
    fn films_a_picture() {
        unsafe {
            let h = recam_create(127, 1);
            assert!(!h.is_null());
            assert_eq!(recam_set_settings(h, c"{\"hand_shake\":0,\"osd\":0,\"autofocus\":false}".as_ptr()), 0);
            assert_eq!(recam_set_tape(h, c"{\"wear\":0,\"noise\":0}".as_ptr(), std::ptr::null()), 0);
            // Red above, blue below, given from the bottom up with a gap after each row.
            let (w, height, stride) = (320u32, 240u32, 1300u32);
            let mut pixels = vec![9u8; (stride * height) as usize];
            for y in 0..height as usize {
                for p in pixels[y * stride as usize..][..w as usize * 4].chunks_exact_mut(4) {
                    p.copy_from_slice(if y < 120 { &[0, 0, 200, 255] } else { &[200, 0, 0, 255] });
                }
            }
            let input = RecamInput { dt: 0.016, level: -1.0, tape_seconds: -1.0, on_ground: 1, ..Default::default() };
            let mut out = RecamOutput::default();
            let (mut pw, mut ph) = (0, 0);
            recam_picture_size(h, &mut pw, &mut ph);
            assert_eq!((pw, ph), (754, 480));
            let mut back = vec![0u8; (pw * ph * 4) as usize];
            let (mut serial, mut got) = (0, 0);
            let started = Instant::now();
            while got < 12 && started.elapsed() < Duration::from_secs(20) {
                assert_eq!(recam_push_picture(h, pixels.as_ptr(), w, height, stride, BOTTOM_UP), 0);
                assert_eq!(recam_step(h, &input, &mut out), 0);
                got += recam_pull_picture(h, back.as_mut_ptr(), back.len() as u32, 0, 0, &mut serial);
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(got, 12, "{}", error(h));
            let at = |y: usize| &back[(y * 754 + 377) * 4..][..3];
            assert!(at(120)[0] > 120 && at(120)[2] < 80, "{:?}", at(120));
            assert!(at(360)[2] > 120 && at(360)[0] < 80, "{:?}", at(360));
            assert_eq!(recam_pull_picture(h, back.as_mut_ptr(), 10, 0, 0, &mut 0), ERROR_ARGUMENT);
            recam_destroy(h);
        }
    }

    #[test]
    fn records_sound_and_reports_errors() {
        unsafe {
            let h = recam_create(0, 1);
            let mut sound: Vec<f32> = (0..9600).map(|i| if i % 2 == 0 { (i as f32 * 0.03).sin() * 0.3 } else { 0.0 }).collect();
            let before = sound.clone();
            assert_eq!(recam_process_sound(h, sound.as_mut_ptr(), 4800, 2, 48000), 0);
            assert!(sound != before && sound.iter().all(|v| v.is_finite() && v.abs() <= 1.5));
            assert!(sound.chunks(2).all(|f| f[0] == f[1]));
            assert_eq!(recam_process_sound(h, sound.as_mut_ptr(), 4800, 0, 48000), ERROR_ARGUMENT);
            assert_eq!(recam_set_settings(h, c"{\"zoom\":1}".as_ptr()), ERROR_SETTINGS);
            assert!(error(h).contains("zoom"), "{}", error(h));

            // Too little room cuts the text off, still with a zero at the end.
            let mut small = [1 as c_char; 8];
            assert!(recam_osd(h, 754, 480, 0, small.as_mut_ptr(), 8) > 100 && small[7] == 0);
            assert_eq!(recam_osd(std::ptr::null(), 754, 480, 0, small.as_mut_ptr(), 8), 0);
            assert_eq!(recam_step(std::ptr::null_mut(), std::ptr::null(), std::ptr::null_mut()), ERROR_ARGUMENT);
            recam_destroy(h);
        }
    }
}
