//! The Lua side: `require("recamcorder")` defines the global table `recamcorder`.
//!
//! The Lua C API is resolved from the game's lua_shared.dll, so no SDK or
//! import library is needed. No function raises a Lua error (that would jump
//! over Rust frames); failures are returned as `nil, message`.

use crate::audio;
use crate::hook;
use recam_core::camera::{Camera, Features, Input, OSD_TAPE_TEXT, OSD_TEXT, PROBES, Probe, Settings};
use recam_core::engine::{OUTPUT_MARGIN, View, lock, shared};
use recam_core::params;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::Ordering::Relaxed;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_PIN, GetModuleHandleA, GetModuleHandleExA,
    GetProcAddress,
};
use windows::core::{PCSTR, s};

type State = *mut c_void;
type Function = unsafe extern "C" fn(State) -> c_int;

const GLOBALS: c_int = -10002;

struct Api {
    createtable: unsafe extern "C" fn(State, c_int, c_int),
    setfield: unsafe extern "C" fn(State, c_int, *const c_char),
    pushcclosure: unsafe extern "C" fn(State, Function, c_int),
    pushnumber: unsafe extern "C" fn(State, f64),
    pushboolean: unsafe extern "C" fn(State, c_int),
    pushnil: unsafe extern "C" fn(State),
    pushlstring: unsafe extern "C" fn(State, *const c_char, usize),
    kind: unsafe extern "C" fn(State, c_int) -> c_int,
    tolstring: unsafe extern "C" fn(State, c_int, *mut usize) -> *const c_char,
    tonumber: unsafe extern "C" fn(State, c_int) -> f64,
}

static API: OnceLock<Api> = OnceLock::new();

#[allow(clippy::missing_transmute_annotations)] // the fields of Api give the types
fn load_api() -> Option<Api> {
    unsafe {
        let module = GetModuleHandleA(s!("lua_shared.dll")).ok()?;
        macro_rules! import {
            ($name:literal) => {
                std::mem::transmute(GetProcAddress(module, s!($name))?)
            };
        }
        Some(Api {
            createtable: import!("lua_createtable"),
            setfield: import!("lua_setfield"),
            pushcclosure: import!("lua_pushcclosure"),
            pushnumber: import!("lua_pushnumber"),
            pushboolean: import!("lua_pushboolean"),
            pushnil: import!("lua_pushnil"),
            pushlstring: import!("lua_pushlstring"),
            kind: import!("lua_type"),
            tolstring: import!("lua_tolstring"),
            tonumber: import!("lua_tonumber"),
        })
    }
}

/// Run a Lua-callable body; it returns the number of pushed values.
fn guarded(l: State, body: impl FnOnce(&Api) -> Result<c_int, String>) -> c_int {
    let Some(api) = API.get() else { return 0 };
    let result = catch_unwind(AssertUnwindSafe(|| body(api))).unwrap_or_else(|_| Err("internal error (panic)".into()));
    match result {
        Ok(count) => count,
        Err(message) => unsafe {
            (api.pushnil)(l);
            (api.pushlstring)(l, message.as_ptr().cast(), message.len());
            2
        },
    }
}

/// The string argument at `index`, or None for any other type.
fn text(api: &Api, l: State, index: c_int) -> Option<String> {
    const STRING: c_int = 4;
    if unsafe { (api.kind)(l, index) } != STRING {
        return None;
    }
    let mut len = 0;
    let bytes = unsafe {
        let p = (api.tolstring)(l, index, &mut len);
        std::slice::from_raw_parts(p.cast::<u8>(), len)
    };
    Some(String::from_utf8_lossy(bytes).into_owned())
}

fn succeed(api: &Api, l: State) -> Result<c_int, String> {
    unsafe { (api.pushboolean)(l, 1) };
    Ok(1)
}

/// `recamcorder.Start()` → true | nil, message
unsafe extern "C" fn start(l: State) -> c_int {
    guarded(l, |api| {
        hook::install(s!("shaderapidx9.dll"))?;
        shared().start();
        succeed(api, l)
    })
}

/// `recamcorder.Stop()`
unsafe extern "C" fn stop(l: State) -> c_int {
    guarded(l, |api| {
        shared().stop();
        succeed(api, l)
    })
}

/// `recamcorder.SetKnobs(json, params)` → true | nil, message. `json` is an object
/// matching `rarvs_ffi::knobs::Knobs`; `params` is the text of an optional JSON
/// object merged over the resulting `rarvs_ntsc::Params`. Its audio part is for
/// the microphone.
unsafe extern "C" fn set_knobs(l: State) -> c_int {
    guarded(l, |api| {
        let json = text(api, l, 1).ok_or("SetKnobs expects a JSON string")?;
        let overrides = text(api, l, 2).unwrap_or_default();
        let params = params::effective(&json, &overrides)?;
        let clean = params::clean(&json, &overrides)?;
        audio::set_tape(params.audio.enabled.then(|| (params.audio.clone(), params.audio_env())));
        shared().set_tape(params, clean);
        succeed(api, l)
    })
}

fn give(api: &Api, l: State, text: &str) -> Result<c_int, String> {
    unsafe { (api.pushlstring)(l, text.as_ptr().cast(), text.len()) };
    Ok(1)
}

/// `recamcorder.GetParams(json, params)` → a flat JSON object of all parameters that
/// `SetKnobs` with the same arguments uses, and one of those `params` sets
/// | nil, message
unsafe extern "C" fn get_params(l: State) -> c_int {
    guarded(l, |api| {
        let json = text(api, l, 1).ok_or("GetParams expects a JSON string")?;
        let overrides = text(api, l, 2).unwrap_or_default();
        let all = params::flat(&params::effective(&json, &overrides)?)?;
        let own = params::flat_overrides(&overrides)?;
        Ok(give(api, l, &all)? + give(api, l, &own)?)
    })
}

/// `recamcorder.EditParams(params, path, value)` → the changed JSON | nil, message.
/// `value` is JSON; nil takes the parameter out.
unsafe extern "C" fn edit_params(l: State) -> c_int {
    guarded(l, |api| {
        let path = text(api, l, 2).ok_or("EditParams expects a path")?;
        let changed = params::edit(&text(api, l, 1).unwrap_or_default(), &path, text(api, l, 3).as_deref())?;
        give(api, l, &changed)
    })
}

/// `recamcorder.GetOsdText()` → the display and what is recorded of it, as
/// `Settings::osd` = 3 shows them until the user writes something else.
unsafe extern "C" fn get_osd_text(l: State) -> c_int {
    guarded(l, |api| Ok(give(api, l, OSD_TEXT)? + give(api, l, OSD_TAPE_TEXT)?))
}

/// The game clips its picture at white, unless the add-on makes room (`Step`).
const FEATURES: Features = Features(Features::ALL.0 & !Features::HDR);

static CAMERA: Mutex<Option<Camera>> = Mutex::new(None);

fn with_camera<T>(body: impl FnOnce(&mut Camera) -> T) -> T {
    let mut slot = lock(&CAMERA);
    body(slot.get_or_insert_with(|| {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        Camera::new(Settings::default(), FEATURES, now.map_or(1, |t| t.as_nanos() as u64))
    }))
}

/// `recamcorder.SetCamera(json)` → true | nil, message. `json` is an object
/// matching `recam_core::camera::Settings`.
unsafe extern "C" fn set_camera(l: State) -> c_int {
    guarded(l, |api| {
        let json = text(api, l, 1).ok_or("SetCamera expects a JSON string")?;
        let settings = Settings::from_json(&json)?;
        audio::set_mic(settings.mic(), settings.records_sound());
        with_camera(|c| c.set_settings(settings));
        succeed(api, l)
    })
}

/// `recamcorder.Step(dt, aim_pitch, aim_yaw, ground_speed, fall_speed,
/// on_ground, air_speed, facing, under_water, outdoors, zoom, recording,
/// tape_seconds, clock, impact, hdr, focus)` → table. `hdr` is 1 while the picture is
/// not clipped at white (`Features::HDR`). All are numbers, in the units and directions
/// of `recam_core::camera::Input`; the table has the fields of `Output`. Also
/// puts the camcorder's display on the picture.
unsafe extern "C" fn step(l: State) -> c_int {
    guarded(l, |api| {
        // Anything that is not a number reads as 0.
        let number = |index| unsafe { (api.tonumber)(l, index) };
        let input = Input {
            dt: number(1) as f32,
            aim_pitch: number(2) as f32,
            aim_yaw: number(3) as f32,
            ground_speed: number(4) as f32,
            fall_speed: number(5) as f32,
            on_ground: number(6) != 0.0,
            air_speed: number(7) as f32,
            facing: number(8) as f32,
            under_water: number(9) != 0.0,
            outdoors: number(10) != 0.0,
            zoom: number(11) as f32,
            recording: number(12) != 0.0,
            tape_seconds: Some(number(13)),
            clock: number(14),
            level: shared().level(with_camera(|c| c.settings().ae_whole)),
            impact: number(15) as f32,
            focus: number(17) as f32,
        };
        let (o, osd, view) = with_camera(|c| {
            c.set_hdr(number(16) != 0.0);
            (*c.step(&input), c.osd(shared().size()), c.settings().view())
        });
        shared().set_view(view);
        shared().set_osd(osd);
        shared().hit(o.shock, o.shock_time);
        let numbers = [
            (c"pitch", o.pitch),
            (c"yaw", o.yaw),
            (c"roll", o.roll),
            (c"down", o.down),
            (c"fov", o.fov),
            (c"digital", o.digital),
            (c"magnification", o.magnification),
            (c"focus", o.focus),
            (c"blur", o.blur),
            (c"gain", o.gain),
            (c"noise", o.noise),
            (c"shutter", o.shutter),
            (c"distortion", o.distortion),
            (c"vignette", o.vignette),
            (c"iris", o.iris),
            (c"iris_blades", o.iris_blades as f32),
            (c"af_reach", o.af_reach),
            (c"glare", o.glare),
            (c"glare_knee", o.glare_knee),
            (c"flare", o.flare),
            (c"dirt", o.dirt),
            (c"lens_x", o.lens_x),
            (c"lens_y", o.lens_y),
            (c"smear", o.smear),
            (c"smear_threshold", o.smear_threshold),
            (c"smear_length", o.smear_length),
            (c"infrared", o.infrared),
            (c"light", o.light),
        ];
        unsafe {
            (api.createtable)(l, 0, numbers.len() as c_int + 2);
            for (name, value) in numbers {
                (api.pushnumber)(l, value as f64);
                (api.setfield)(l, -2, name.as_ptr());
            }
            for (name, value) in [(c"searching", o.searching), (c"night", o.night)] {
                (api.pushboolean)(l, value as c_int);
                (api.setfield)(l, -2, name.as_ptr());
            }
        }
        Ok(1)
    })
}

/// `recamcorder.SetProbes(metres, light, ...)` with the nine points of the
/// autofocus frame; the sky is at 0 metres.
unsafe extern "C" fn set_probes(l: State) -> c_int {
    guarded(l, |api| {
        let number = |index: usize| unsafe { (api.tonumber)(l, index as c_int) } as f32;
        let probes: [Probe; PROBES.len()] =
            std::array::from_fn(|i| Probe { metres: number(i * 2 + 1), light: number(i * 2 + 2) });
        with_camera(|c| c.set_probes(&probes));
        succeed(api, l)
    })
}

/// `recamcorder.Refocus()`
unsafe extern "C" fn refocus(l: State) -> c_int {
    guarded(l, |api| {
        with_camera(Camera::refocus);
        succeed(api, l)
    })
}

/// `recamcorder.Rest()`: the camcorder is taken up or put away. Its display
/// goes until the next `Step`.
unsafe extern "C" fn rest(l: State) -> c_int {
    guarded(l, |api| {
        with_camera(Camera::rest);
        shared().set_osd(None);
        // Without the camcorder only the tape is left.
        shared().set_view(View::Tape);
        succeed(api, l)
    })
}

/// `recamcorder.StartSound()` → true | nil, message. Needed before `SetSound`; calling
/// it again picks up a changed output device.
unsafe extern "C" fn start_sound(l: State) -> c_int {
    guarded(l, |api| {
        audio::install()?;
        succeed(api, l)
    })
}

/// `recamcorder.SetSound(volume)`: master volume (0..1) of the game. The sound
/// is processed while this is called every frame, with what the microphone felt
/// in `Step`; `recamcorder.SetSound(nil)` ends it.
unsafe extern "C" fn set_sound(l: State) -> c_int {
    guarded(l, |api| {
        const NUMBER: c_int = 3;
        let on = unsafe { (api.kind)(l, 1) } == NUMBER;
        let volume = unsafe { (api.tonumber)(l, 1) } as f32;
        audio::set_input(on.then(|| (volume, with_camera(Camera::take_mic))));
        succeed(api, l)
    })
}

/// `recamcorder.GetSize()` → input width, input height, output width, output height.
/// The add-on must create render targets of exactly these sizes.
unsafe extern "C" fn get_size(l: State) -> c_int {
    guarded(l, |api| {
        let (w, h) = shared().size();
        for v in [w, h, w + OUTPUT_MARGIN, h + OUTPUT_MARGIN] {
            unsafe { (api.pushnumber)(l, v as f64) };
        }
        Ok(4)
    })
}

/// `recamcorder.GetStats()` → table
unsafe extern "C" fn get_stats(l: State) -> c_int {
    guarded(l, |api| {
        let shared = shared();
        let s = &shared.stats;
        let error = shared.error();
        unsafe {
            let (sounds, unknown_sounds) = audio::streams();
            (api.createtable)(l, 0, 13);
            for (name, value) in [
                (c"captures", s.captures.load(Relaxed) as f64),
                (c"uploads", s.uploads.load(Relaxed) as f64),
                (c"fields", s.fields.load(Relaxed) as f64),
                (c"dropped", s.dropped_fields.load(Relaxed) as f64),
                (c"field_ms", s.field_us.load(Relaxed) as f64 / 1e3),
                (c"capture_ms", s.capture_us.load(Relaxed) as f64 / 1e3),
                (c"upload_ms", s.upload_us.load(Relaxed) as f64 / 1e3),
                (c"sounds", sounds as f64),
                (c"unknown_sounds", unknown_sounds as f64),
                (c"sound_ms", audio::BLOCK_US.load(Relaxed) as f64 / 1e3),
            ] {
                (api.pushnumber)(l, value);
                (api.setfield)(l, -2, name.as_ptr());
            }
            (api.pushboolean)(l, shared.enabled.load(Relaxed) as c_int);
            (api.setfield)(l, -2, c"running".as_ptr());
            if !error.is_empty() {
                (api.pushlstring)(l, error.as_ptr().cast(), error.len());
                (api.setfield)(l, -2, c"error".as_ptr());
            }
        }
        Ok(1)
    })
}

/// `recamcorder.SaveTap(folder)`: write and forget the captured sound (tests only).
#[cfg(feature = "tap")]
unsafe extern "C" fn save_tap(l: State) -> c_int {
    guarded(l, |api| {
        let folder = text(api, l, 1).ok_or("SaveTap expects a folder")?;
        let (dry, tape) = std::mem::take(&mut *lock(&audio::TAP));
        let (others_dry, others_tape) = std::mem::take(&mut *lock(&audio::TAP_OTHERS));
        for (name, data) in [
            ("dry.f32", dry),
            ("tape.f32", tape),
            ("others_dry.f32", others_dry),
            ("others_tape.f32", others_tape),
        ] {
            let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
            std::fs::write(std::path::Path::new(&folder).join(name), bytes).map_err(|e| e.to_string())?;
        }
        succeed(api, l)
    })
}

/// The hook and the simulation thread stay in this module, so it must never be
/// unloaded (the game unloads modules when the Lua state closes).
fn pin() {
    let mut module = HMODULE::default();
    let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN;
    let _ = unsafe { GetModuleHandleExA(flags, PCSTR(pin as *const () as *const u8), &mut module) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn gmod13_open(l: State) -> c_int {
    pin();
    if API.get().is_none() {
        let Some(api) = load_api() else { return 0 };
        let _ = API.set(api);
    }
    guarded(l, |api| {
        let functions: [(&CStr, Function); 15] = [
            (c"Start", start),
            (c"Stop", stop),
            (c"SetKnobs", set_knobs),
            (c"GetParams", get_params),
            (c"EditParams", edit_params),
            (c"GetOsdText", get_osd_text),
            (c"SetCamera", set_camera),
            (c"Step", step),
            (c"SetProbes", set_probes),
            (c"Refocus", refocus),
            (c"Rest", rest),
            (c"StartSound", start_sound),
            (c"SetSound", set_sound),
            (c"GetSize", get_size),
            (c"GetStats", get_stats),
        ];
        unsafe {
            (api.createtable)(l, 0, functions.len() as c_int);
            for (name, function) in functions {
                (api.pushcclosure)(l, function, 0);
                (api.setfield)(l, -2, name.as_ptr());
            }
            #[cfg(feature = "tap")]
            {
                (api.pushcclosure)(l, save_tap, 0);
                (api.setfield)(l, -2, c"SaveTap".as_ptr());
            }
            (api.setfield)(l, GLOBALS, c"recamcorder".as_ptr());
        }
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn gmod13_close(_: State) -> c_int {
    let _ = catch_unwind(|| shared().stop());
    0
}
