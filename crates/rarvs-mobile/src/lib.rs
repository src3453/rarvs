//! Camera-app bindings. [`session`] is platform independent; this file is the
//! JNI layer used by `dev.rarvs.camera.Native` in `mobile/android`.
//!
//! Frames and audio cross the boundary as direct `ByteBuffer`s, without copies
//! on the Java side. A handle must not be used after `destroy`.

pub mod engine;
pub mod session;
pub mod yuv;
#[cfg(feature = "gpu")]
pub mod gpu;

use jni::errors::{Error, ThrowRuntimeExAndDefault};
use jni::objects::{JByteBuffer, JObject, JString};
use jni::sys::{jboolean, jfloat, jint, jlong};
use jni::{Env, EnvUnowned};
use rarvs_ntsc::Params;
use engine::Engine;
use session::{CameraImage, Plane, Sound};
use std::sync::{Mutex, MutexGuard, PoisonError};

struct Handle {
    video: Mutex<Engine>,
    /// Locked on its own, so the audio thread does not queue behind video.
    sound: Mutex<Sound>,
    /// Full-range copies of the planes of a limited-range video frame.
    expanded: Mutex<[Vec<u8>; 3]>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// # Safety
/// `handle` must come from `create` and not have been destroyed.
unsafe fn state<'a>(handle: jlong) -> &'a Handle {
    unsafe { &*(handle as *const Handle) }
}

/// # Safety
/// As for [`state`].
unsafe fn lock<'a>(handle: jlong) -> MutexGuard<'a, Engine> {
    locked(&unsafe { state(handle) }.video)
}

/// # Safety
/// The returned slice must not outlive the native call that received `buffer`.
unsafe fn bytes<'a>(env: &Env, buffer: &JByteBuffer) -> Result<&'a mut [u8], Error> {
    let ptr = env.get_direct_buffer_address(buffer)?;
    let len = env.get_direct_buffer_capacity(buffer)?;
    Ok(unsafe { std::slice::from_raw_parts_mut(ptr, len) })
}

/// Fields missing from the JSON keep their defaults; invalid JSON gives all defaults.
fn parse(env: &mut Env, json: &JString) -> Result<Params, Error> {
    let json = json.try_to_string(env)?;
    Ok(serde_json::from_str(&json).unwrap_or_default())
}

/// `Params::default()` as JSON, the starting point of the settings drawer.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_rarvs_camera_Native_defaultParams<'a>(
    mut env: EnvUnowned<'a>,
    _this: JObject<'a>,
) -> JString<'a> {
    env.with_env(|env| -> Result<JString, Error> {
        let json = serde_json::to_string(&Params::default()).unwrap_or_default();
        env.new_string(json)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_rarvs_camera_Native_create<'a>(
    mut env: EnvUnowned<'a>,
    _this: JObject<'a>,
    params_json: JString<'a>,
    offline: jboolean,
) -> jlong {
    env.with_env(|env| -> Result<jlong, Error> {
        let params = parse(env, &params_json)?;
        let handle = Handle {
            video: Mutex::new(if offline {
                Engine::offline(params.clone())
            } else {
                Engine::new(params.clone())
            }),
            expanded: Mutex::default(),
            sound: Mutex::new(Sound::new(params)),
        };
        Ok(Box::into_raw(Box::new(handle)) as jlong)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_rarvs_camera_Native_destroy<'a>(
    _env: EnvUnowned<'a>,
    _this: JObject<'a>,
    handle: jlong,
) {
    if handle != 0 {
        // SAFETY: the Kotlin side destroys each handle exactly once.
        drop(unsafe { Box::from_raw(handle as *mut Handle) });
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_rarvs_camera_Native_setParams<'a>(
    mut env: EnvUnowned<'a>,
    _this: JObject<'a>,
    handle: jlong,
    params_json: JString<'a>,
) {
    env.with_env(|env| -> Result<(), Error> {
        let params = parse(env, &params_json)?;
        // SAFETY: live handle, see the module documentation.
        locked(&unsafe { state(handle) }.sound).set_params(params.clone());
        // SAFETY: as above.
        unsafe { lock(handle) }.set_params(params);
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_rarvs_camera_Native_disturb<'a>(
    _env: EnvUnowned<'a>,
    _this: JObject<'a>,
    handle: jlong,
    amount: jfloat,
) {
    // SAFETY: live handle, see the module documentation.
    unsafe { lock(handle) }.disturb(amount);
}

/// Writes the processed picture (RGBA8, `outputSize`) into `output`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_rarvs_camera_Native_pushFrame<'a>(
    mut env: EnvUnowned<'a>,
    _this: JObject<'a>,
    handle: jlong,
    y: JByteBuffer<'a>,
    u: JByteBuffer<'a>,
    v: JByteBuffer<'a>,
    y_row_stride: jint,
    uv_row_stride: jint,
    uv_pixel_stride: jint,
    width: jint,
    height: jint,
    rotation: jint,
    mirror: jboolean,
    limited_range: jboolean,
    timestamp_ns: jlong,
    output: JByteBuffer<'a>,
) -> jboolean {
    env.with_env(|env| -> Result<jboolean, Error> {
        // SAFETY: the buffers are only used during this call.
        let (y, u, v, out) = unsafe {
            (bytes(env, &y)?, bytes(env, &u)?, bytes(env, &v)?, bytes(env, &output)?)
        };
        // SAFETY: live handle, see the module documentation.
        let mut expanded = locked(&unsafe { state(handle) }.expanded);
        let (y, u, v): (&[u8], &[u8], &[u8]) = if limited_range {
            let [ey, eu, ev] = &mut *expanded;
            yuv::expand_range(y, false, ey);
            yuv::expand_range(u, true, eu);
            yuv::expand_range(v, true, ev);
            (ey, eu, ev)
        } else {
            (y, u, v)
        };
        let plane = |data, row: jint, pixel: jint| Plane {
            data,
            row_stride: row.max(0) as usize,
            pixel_stride: pixel.max(0) as usize,
        };
        let image = CameraImage {
            y: plane(y, y_row_stride, 1),
            u: plane(u, uv_row_stride, uv_pixel_stride),
            v: plane(v, uv_row_stride, uv_pixel_stride),
            width: width.max(0) as usize,
            height: height.max(0) as usize,
            rotation: rotation.rem_euclid(360) as u32,
            mirror,
        };
        // SAFETY: live handle, see the module documentation.
        let mut session = unsafe { lock(handle) };
        let Ok(frame) = session.push_frame(&image, timestamp_ns) else {
            return Ok(false);
        };
        let Some(out) = out.get_mut(..frame.len()) else {
            return Ok(false);
        };
        out.copy_from_slice(frame);
        Ok(true)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// [`session::FrameStats`] of the last frame as JSON, times in milliseconds.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_rarvs_camera_Native_frameStats<'a>(
    mut env: EnvUnowned<'a>,
    _this: JObject<'a>,
    handle: jlong,
) -> JString<'a> {
    env.with_env(|env| -> Result<JString, Error> {
        // SAFETY: live handle, see the module documentation.
        let s = unsafe { lock(handle) }.stats();
        let ms = |d: std::time::Duration| d.as_secs_f64() * 1e3;
        let json = serde_json::json!({
            "fields": s.fields,
            "convert": ms(s.convert),
            "input": ms(s.input),
            "camera": ms(s.camera),
            "encode": ms(s.encode),
            "tape": ms(s.tape),
            "rf": ms(s.rf),
            "decode": ms(s.decode),
            "capture": ms(s.capture),
            "gpu": ms(s.gpu),
            "onGpu": u8::from(s.on_gpu),
        });
        env.new_string(json.to_string())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// Processes `length` bytes of interleaved stereo float PCM in place.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_rarvs_camera_Native_processAudio<'a>(
    mut env: EnvUnowned<'a>,
    _this: JObject<'a>,
    handle: jlong,
    buffer: JByteBuffer<'a>,
    length: jint,
) {
    env.with_env(|env| -> Result<(), Error> {
        // SAFETY: the buffer is only used during this call.
        let data = unsafe { bytes(env, &buffer)? };
        let length = (length.max(0) as usize).min(data.len());
        // SAFETY: any bit pattern is a valid f32; unaligned ends are skipped.
        let (head, samples, _) = unsafe { data[..length].align_to_mut::<f32>() };
        if head.is_empty() {
            // SAFETY: live handle, see the module documentation.
            locked(&unsafe { state(handle) }.sound).process(samples);
        }
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// Width in the upper 16 bits, height in the lower 16 bits.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_rarvs_camera_Native_outputSize<'a>(
    _env: EnvUnowned<'a>,
    _this: JObject<'a>,
    handle: jlong,
) -> jint {
    // SAFETY: live handle, see the module documentation.
    let (w, h) = unsafe { lock(handle) }.output_size();
    ((w << 16) | h) as jint
}

/// Writes `picture` (RGBA8, `srcWidth` x `srcHeight`), scaled to `width` x
/// `height`, into the planes of an encoder input image.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_rarvs_camera_Native_toYuv<'a>(
    mut env: EnvUnowned<'a>,
    _this: JObject<'a>,
    picture: JByteBuffer<'a>,
    src_width: jint,
    src_height: jint,
    y: JByteBuffer<'a>,
    u: JByteBuffer<'a>,
    v: JByteBuffer<'a>,
    y_row_stride: jint,
    y_pixel_stride: jint,
    uv_row_stride: jint,
    uv_pixel_stride: jint,
    width: jint,
    height: jint,
) -> jboolean {
    env.with_env(|env| -> Result<jboolean, Error> {
        // SAFETY: the buffers are only used during this call. The U and V
        // buffers of a semi-planar image overlap, but at different samples,
        // and only one of them is written at a time.
        let (picture, y, u, v) = unsafe {
            (bytes(env, &picture)?, bytes(env, &y)?, bytes(env, &u)?, bytes(env, &v)?)
        };
        let plane = |data, row: jint, pixel: jint| yuv::PlaneMut {
            data,
            row_stride: row.max(0) as usize,
            pixel_stride: pixel.max(0) as usize,
        };
        let mut planes = [
            plane(y, y_row_stride, y_pixel_stride),
            plane(u, uv_row_stride, uv_pixel_stride),
            plane(v, uv_row_stride, uv_pixel_stride),
        ];
        let size = |v: jint| v.max(0) as usize;
        Ok(yuv::rgba_to_yuv420(picture, (size(src_width), size(src_height)), &mut planes, (size(width), size(height)))
            .is_ok())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}
