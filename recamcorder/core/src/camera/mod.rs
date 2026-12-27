//! The camcorder itself. Call [`Camera::step`] once per frame.
//!
//! Units are metres, seconds and degrees. Angles are positive up (pitch), to
//! the right (yaw) and clockwise (roll), seen from behind the camcorder.

mod display;
pub use display::{TAPE_TEXT as OSD_TAPE_TEXT, TEXT as OSD_TEXT};
mod exposure;
mod focus;
mod impact;
mod shake;
mod steady;
mod zoom;

pub use focus::{PROBES, Probe};

use crate::engine::View;
use crate::mic::{MicInput, MicParams};
use rarvs_core::rng::Rng;
use serde::Deserialize;

/// What the user can set. Fields left out of the JSON keep their defaults;
/// strengths are in percent, 100 = as designed.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub hand_shake: f32,
    /// How much a hit on the camcorder disturbs the tape.
    pub shock: f32,
    /// How long that lasts.
    pub shock_time: f32,
    pub steady: bool,
    /// Optical zoom at the long end, and the digital zoom after it (1 = none).
    pub zoom_max: f32,
    pub digital_zoom: f32,
    /// Horizontal angle of view of the 4:3 picture at the wide end [degrees].
    pub fov_wide: f32,

    pub autofocus: bool,
    /// It looks at the whole picture instead of a frame in the middle.
    pub af_whole: bool,
    /// How fast the autofocus works.
    pub focus_speed: f32,
    /// The lens stays where the ring has put it (`Input::focus`); `Camera::refocus`
    /// lets the autofocus work once. Needs `autofocus`, without which all is sharp.
    pub manual_focus: bool,
    pub blur: f32,
    /// How easily the autofocus loses its subject.
    pub hunt: f32,
    /// How much the angle of view changes with the focus.
    pub breathing: f32,
    pub distortion: f32,
    pub vignette: f32,
    /// Light around bright spots, in the shape of the iris.
    pub glare: f32,
    /// How gradually the glare, the flare and the light on the dirt set in below white:
    /// 0 = all at once, 100 = from black on.
    pub glare_knee: f32,
    /// Images of bright spots that the surfaces of the lens throw back.
    pub flare: f32,
    /// Dust and grease on the front of the lens.
    pub dirt: f32,
    /// Vertical streaks of the CCD through bright spots.
    pub smear: f32,
    /// Light from which they start, in percent of white (linear). Above 100, only a
    /// picture that has light above white gives any.
    pub smear_threshold: f32,
    /// How far they reach up and down, in percent of the picture height.
    pub smear_length: f32,
    /// Blur of what moves, in percent of that of the real shutter time.
    pub motion_blur: f32,
    pub auto_exposure: bool,
    /// It measures the whole picture instead of a spot in the middle.
    pub ae_whole: bool,
    /// f-number of an iris set by hand, 1.6 (open) to 22; 0 = automatic. Closing it
    /// makes more of the scene sharp.
    pub iris: f32,
    /// Blades of the iris, which give the blur and the glare their shape. 2 = the
    /// diamond of a camcorder, 3 to 12 = a regular polygon with as many corners.
    pub iris_blades: u8,

    pub light: bool,
    pub light_power: f32,
    pub night: bool,
    pub night_lamp: f32,
    pub night_gain: f32,
    pub night_noise: f32,

    /// What the picture and the sound have been through:
    /// 0 = recorded on the tape and played back,
    /// 1 = the viewfinder: straight from the camera,
    /// 2 = a TV on the camera's video output: the composite signal, no tape.
    /// With 1 and 2 nothing is recorded; REC and the counter only show.
    pub picture: u8,
    /// 0 = nothing, 1 = the items below, 2 = only the date and time,
    /// 3 = the texts `osd_text` and `osd_tape_text`
    pub osd: u8,
    /// The words of the display are Japanese instead of English.
    pub osd_japanese: bool,
    pub osd_battery: bool,
    pub osd_counter: bool,
    pub osd_tape: bool,
    pub osd_steady: bool,
    pub osd_af: bool,
    pub osd_modes: bool,
    pub osd_iris: bool,
    pub osd_zoom: bool,
    pub osd_date: bool,
    /// What `osd` = 3 shows, and what of it is recorded on the tape. The markup and
    /// the words in braces are described in `display.rs`; None = like `osd` = 1.
    pub osd_text: Option<String>,
    pub osd_tape_text: Option<String>,
    pub tape_minutes: f32,
    pub battery_minutes: f32,
    /// 0 = the clock of the host, 1 = runs from the set date, 2 = stands at it
    pub clock: u8,
    pub year: i32,
    pub month: i32,
    pub day: i32,
    pub hour: i32,
    pub minute: i32,
    /// 0 = time and date, 1 = only the date, 2 = only the time
    pub stamp: u8,
    /// 0 = OCT. 31 1998 (1998年10月31日 with `osd_japanese`), 1 = 1998.10.31, 2 = 31.10.1998,
    /// 3 = 1998.10.31 21:34 on one line, 4 = the same on two; both always with 24 hours
    pub date_format: u8,
    pub clock_24h: bool,
    pub seconds: bool,

    pub mic_wind: f32,
    pub mic_clip: f32,
    pub mic_handling: f32,
    pub mic_hiss: f32,
    /// Record the sound on the tape too.
    pub mic_tape: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hand_shake: 100.0,
            shock: 100.0,
            shock_time: 100.0,
            steady: true,
            zoom_max: 12.0,
            digital_zoom: 1.0,
            fov_wide: 60.0,
            autofocus: true,
            af_whole: false,
            focus_speed: 100.0,
            manual_focus: false,
            blur: 100.0,
            hunt: 100.0,
            breathing: 100.0,
            distortion: 100.0,
            vignette: 100.0,
            glare: 100.0,
            glare_knee: 70.0,
            flare: 100.0,
            dirt: 100.0,
            smear: 100.0,
            smear_threshold: 90.0,
            smear_length: 20.0,
            motion_blur: 100.0,
            auto_exposure: true,
            ae_whole: true,
            iris: 0.0,
            iris_blades: 2,
            light: false,
            light_power: 100.0,
            night: false,
            night_lamp: 100.0,
            night_gain: 100.0,
            night_noise: 100.0,
            picture: 0,
            osd: 1,
            osd_japanese: false,
            osd_battery: true,
            osd_counter: true,
            osd_tape: true,
            osd_steady: true,
            osd_af: true,
            osd_modes: true,
            osd_iris: true,
            osd_zoom: true,
            osd_date: true,
            osd_text: None,
            osd_tape_text: None,
            tape_minutes: 120.0,
            battery_minutes: 110.0,
            clock: 0,
            year: 1998,
            month: 10,
            day: 31,
            hour: 21,
            minute: 34,
            stamp: 0,
            date_format: 0,
            clock_24h: false,
            seconds: false,
            mic_wind: 100.0,
            mic_clip: 100.0,
            mic_handling: 100.0,
            mic_hiss: 100.0,
            mic_tape: true,
        }
    }
}

impl Settings {
    pub fn from_json(text: &str) -> Result<Self, String> {
        let mut s: Self = serde_json::from_str(text).map_err(|e| format!("invalid camera settings: {e}"))?;
        s.limit();
        Ok(s)
    }

    /// Bring everything into the range the simulation is made for.
    fn limit(&mut self) {
        for (value, low, high) in [
            (&mut self.hand_shake, 0.0, 200.0),
            (&mut self.shock, 0.0, 200.0),
            (&mut self.shock_time, 10.0, 1000.0),
            (&mut self.zoom_max, 1.0, 40.0),
            (&mut self.digital_zoom, 1.0, 20.0),
            (&mut self.fov_wide, 30.0, 100.0),
            (&mut self.blur, 0.0, 200.0),
            (&mut self.hunt, 0.0, 300.0),
            (&mut self.focus_speed, 10.0, 500.0),
            (&mut self.breathing, 0.0, 300.0),
            (&mut self.distortion, 0.0, 300.0),
            (&mut self.vignette, 0.0, 200.0),
            (&mut self.glare, 0.0, 300.0),
            (&mut self.glare_knee, 0.0, 100.0),
            (&mut self.flare, 0.0, 300.0),
            (&mut self.dirt, 0.0, 300.0),
            (&mut self.smear, 0.0, 300.0),
            (&mut self.smear_threshold, 0.0, 800.0),
            (&mut self.smear_length, 1.0, 100.0),
            (&mut self.motion_blur, 0.0, 400.0),
            (&mut self.iris, 0.0, 22.0),
            (&mut self.light_power, 0.0, 200.0),
            (&mut self.night_lamp, 0.0, 200.0),
            (&mut self.night_gain, 10.0, 300.0),
            (&mut self.night_noise, 0.0, 200.0),
            (&mut self.tape_minutes, 1.0, 1440.0),
            (&mut self.battery_minutes, 1.0, 1440.0),
            (&mut self.mic_wind, 0.0, 200.0),
            (&mut self.mic_clip, 0.0, 200.0),
            (&mut self.mic_handling, 0.0, 200.0),
            (&mut self.mic_hiss, 0.0, 200.0),
        ] {
            *value = value.clamp(low, high);
        }
        for text in [&mut self.osd_text, &mut self.osd_tape_text].into_iter().flatten() {
            if let Some((end, _)) = text.char_indices().nth(display::LONGEST) {
                text.truncate(end);
            }
        }
        self.iris_blades = self.iris_blades.clamp(2, 12);
        self.year = self.year.clamp(1, 9999);
        self.month = self.month.clamp(1, 12);
        self.day = self.day.clamp(1, 31);
        self.hour = self.hour.clamp(0, 23);
        self.minute = self.minute.clamp(0, 59);
    }

    pub fn view(&self) -> View {
        match self.picture {
            1 => View::Finder,
            2 => View::Output,
            _ => View::Tape,
        }
    }

    /// Whether the sound goes through the tape.
    pub fn records_sound(&self) -> bool {
        self.mic_tape && self.view() == View::Tape
    }

    pub fn mic(&self) -> MicParams {
        MicParams {
            wind: self.mic_wind / 100.0,
            clip: self.mic_clip / 100.0,
            handling: self.mic_handling / 100.0,
            hiss: self.mic_hiss / 100.0,
        }
    }

    fn date(&self) -> impl PartialEq + use<> {
        (self.clock, self.year, self.month, self.day, self.hour, self.minute)
    }
}

/// What a host can draw, as bits. The camera leaves out what is missing, so a
/// limited host (Garry's Mod) does not hold back the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Features(pub u32);

impl Features {
    /// Blur by the depth of each pixel.
    pub const DEPTH_BLUR: u32 = 1;
    /// Distortion, dark corners, digital zoom, glare, flare and dirt.
    pub const LENS: u32 = 2;
    /// Gain and noise.
    pub const EXPOSURE: u32 = 4;
    pub const SMEAR: u32 = 8;
    /// Infrared lamp and video light.
    pub const LAMPS: u32 = 16;
    /// The picture is linear and not clipped at white, so that the iris can
    /// bring back what is brighter.
    pub const HDR: u32 = 32;
    /// Blur by the movement of each pixel during `Output::shutter`.
    pub const MOTION_BLUR: u32 = 64;

    pub const ALL: Self = Self(127);

    pub fn has(self, bits: u32) -> bool {
        self.0 & bits == bits
    }
}

/// What the player and the world do in this frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Input {
    pub dt: f32,
    /// Where the player looks.
    pub aim_pitch: f32,
    pub aim_yaw: f32,
    /// Speed over the ground, and downwards [m/s].
    pub ground_speed: f32,
    pub fall_speed: f32,
    pub on_ground: bool,
    /// Speed through the air [m/s], and how far that is forwards, -1..1.
    pub air_speed: f32,
    pub facing: f32,
    pub under_water: bool,
    /// Nothing but sky above.
    pub outdoors: bool,
    /// Zoom lever, -1 (wide) .. 1 (long). Between them the motor runs slower.
    pub zoom: f32,
    /// Steps by which the focus ring was turned since the last frame, positive =
    /// farther. Only counts with `Settings::manual_focus`.
    pub focus: f32,
    pub recording: bool,
    /// Seconds on the tape counter, if the host keeps count itself.
    pub tape_seconds: Option<f64>,
    /// Local time as seconds since 1970, for the clock on the display.
    pub clock: f64,
    /// Mean linear brightness (0..1) of the picture that was recorded last (of the
    /// middle fifth of its width and height without `Settings::ae_whole`),
    /// with the exposure of [`Output`] applied. None leaves the exposure alone.
    pub level: Option<f32>,
    /// A hit that the speeds do not show (damage, a blast), 0..1; 0 = none.
    /// Hard landings and crashes are found from the speeds.
    pub impact: f32,
}

/// How to draw this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Output {
    /// To add to the aim of the player.
    pub pitch: f32,
    pub yaw: f32,
    pub roll: f32,
    /// How far the camera is below the eyes [m].
    pub down: f32,
    /// Horizontal angle of view of the 4:3 picture [degrees].
    pub fov: f32,
    /// Enlarge the middle of the finished picture by this (digital zoom).
    pub digital: f32,
    /// Whole magnification, and the lever's place: 0..1 optical, above 1 digital.
    pub magnification: f32,
    pub zoom_at: f32,

    /// Distance in focus [1/m].
    pub focus: f32,
    /// Diameter of the blur in widths of the 4:3 picture for each 1/m out of
    /// focus; 0 = everything is sharp.
    pub blur: f32,
    /// How far the iris is open, 0..1 (its diameter; `blur` has it already). The
    /// round lens cuts the corners of its shape when it is open.
    pub iris: f32,
    /// 2 = the shape is a diamond, more = a regular polygon with as many corners,
    /// which is a circle when it is open.
    pub iris_blades: u8,
    /// How far the points of the autofocus reach, of half the picture width.
    pub af_reach: f32,
    pub searching: bool,

    /// Factor for the linear picture, and rms of the noise to add after it.
    pub gain: f32,
    pub noise: f32,
    /// Time the sensor gathers light for each field [s]; 0 = no motion blur.
    pub shutter: f32,
    /// k of `r (1 + k r²) / (1 + k)`: where in the drawn picture to look for a
    /// point at r of the filmed one (1 = its corner). Positive is a barrel.
    pub distortion: f32,
    /// Part of the light missing in the corners; it grows with r².
    pub vignette: f32,
    pub glare: f32,
    /// Width of the range below white in which glare and flare set in, 0..1 of white.
    pub glare_knee: f32,
    /// Ghosts of bright spots, and dirt on the front of the lens.
    pub flare: f32,
    pub dirt: f32,
    /// Where the middle of the lens is in the drawn picture, in half picture heights
    /// to the right and down. The stabiliser cuts out another part of what the
    /// sensor sees, so the dirt and the ghosts, which stay with the lens, move.
    pub lens_x: f32,
    pub lens_y: f32,
    pub smear: f32,
    /// 0..1 of white, and 0..1 of the picture height to each side.
    pub smear_threshold: f32,
    pub smear_length: f32,

    /// Night vision: show one colour, with the gain and noise above.
    pub night: bool,
    /// Strength of the infrared lamp and of the video light, 0 = off.
    pub infrared: f32,
    pub light: f32,

    /// How hard the tape was hit in this frame, 0..1, and how long that lasts
    /// (1 = as designed); for `engine::Shared::hit`.
    pub shock: f32,
    pub shock_time: f32,
}

pub struct Camera {
    settings: Settings,
    features: Features,
    rng: Rng,
    zoom: zoom::Zoom,
    shake: shake::Shake,
    impact: impact::Impact,
    steady: steady::Steady,
    focus: focus::Focus,
    exposure: exposure::Exposure,
    display: display::Display,
    /// 0 = under a roof, 1 = in the open; follows slowly.
    open: f32,
    recording: Option<bool>,
    bump: f32,
    mic: MicInput,
    output: Output,
}

/// Wind out of doors when standing still [m/s].
const BREEZE: f32 = 1.2;
/// Longer frames than this are a pause, not a movement [s].
const LONGEST: f32 = 0.1;

fn approach(value: f32, target: f32, step: f32) -> f32 {
    value + (target - value).clamp(-step, step)
}

fn lerp(t: f32, a: f32, b: f32) -> f32 {
    a + (b - a) * t
}

/// b - a on the circle, -180..180
fn turn(from: f32, to: f32) -> f32 {
    (to - from + 180.0).rem_euclid(360.0) - 180.0
}

fn finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

impl Camera {
    pub fn new(settings: Settings, features: Features, seed: u64) -> Self {
        let mut rng = Rng::new(seed ^ 0xCA3C_0DE5);
        let mut camera = Self {
            shake: shake::Shake::new(&mut rng),
            rng,
            zoom: zoom::Zoom::default(),
            impact: impact::Impact::default(),
            steady: steady::Steady::default(),
            focus: focus::Focus::default(),
            exposure: exposure::Exposure::default(),
            display: display::Display::default(),
            open: 0.0,
            recording: None,
            bump: 0.0,
            mic: MicInput::default(),
            output: Output::default(),
            settings: Settings::default(),
            features,
        };
        camera.set_settings(settings);
        camera
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// For a host whose picture is not always `Features::HDR`.
    pub fn set_hdr(&mut self, on: bool) {
        self.features.0 = self.features.0 & !Features::HDR | if on { Features::HDR } else { 0 };
    }

    pub fn set_settings(&mut self, mut new: Settings) {
        new.limit();
        if !self.features.has(Features::DEPTH_BLUR) {
            new.autofocus = false;
        }
        if !self.features.has(Features::EXPOSURE) {
            (new.auto_exposure, new.night, new.iris) = (false, false, 0.0);
        }
        if !self.features.has(Features::LENS) {
            new.digital_zoom = 1.0;
        }
        if !self.features.has(Features::LAMPS) {
            new.light = false;
        }
        if new.date() != self.settings.date() {
            self.display.set_clock();
        }
        if new.night != self.settings.night || new.auto_exposure != self.settings.auto_exposure {
            self.exposure = Default::default();
        }
        if new.autofocus && !self.settings.autofocus {
            self.focus = Default::default();
        } else if (new.af_whole != self.settings.af_whole && !new.manual_focus) || (self.settings.manual_focus && !new.manual_focus) {
            self.focus.search_again(&mut self.rng);
        }
        self.settings = new;
        if self.output.fov == 0.0 {
            self.output.fov = self.settings.fov_wide;
        }
    }

    /// Taken up again: the aim may have changed meanwhile, and that is no movement.
    pub fn rest(&mut self) {
        self.shake.rest();
        self.steady.rest();
        self.impact = Default::default();
        self.focus.rest(self.settings.manual_focus);
        self.exposure = Default::default();
        self.recording = None;
    }

    /// Look for the subject again.
    pub fn refocus(&mut self) {
        self.focus.search_again(&mut self.rng);
    }

    /// What is in the autofocus frame, about 20 times a second. Point `i` is in
    /// the direction forward + (right * PROBES[i].0 + up * PROBES[i].1) * reach,
    /// reach = Output::af_reach * tan(fov / 2).
    pub fn set_probes(&mut self, probes: &[Probe; PROBES.len()]) {
        let (infrared, light) = (self.output.infrared, self.output.light);
        self.focus.look(probes, |metres| {
            exposure::INFRARED.at(metres) * infrared + exposure::LIGHT.at(metres) * light
        });
    }

    pub fn step(&mut self, input: &Input) -> &Output {
        let (s, features) = (&self.settings, self.features);
        let can = |bits| features.has(bits);
        let part = |bits, value: f32| if can(bits) { value } else { 0.0 };
        let dt = finite(input.dt).clamp(0.0, LONGEST);
        let input = Input {
            dt,
            aim_pitch: finite(input.aim_pitch),
            aim_yaw: finite(input.aim_yaw),
            ground_speed: finite(input.ground_speed),
            fall_speed: finite(input.fall_speed),
            air_speed: finite(input.air_speed),
            facing: finite(input.facing).clamp(-1.0, 1.0),
            zoom: finite(input.zoom).clamp(-1.0, 1.0),
            focus: finite(input.focus).clamp(-100.0, 100.0),
            impact: finite(input.impact),
            ..*input
        };

        self.zoom.step(s, input.zoom, dt);
        let magnification = self.zoom.optical(s) * self.zoom.digital(s);
        let moving = self.zoom.moving();

        let breath = 1.0 + 0.012 * self.focus.lens().min(3.0) * s.breathing / 100.0;
        let half = (s.fov_wide.to_radians() / 2.0).tan() / self.zoom.optical(s) / breath;
        let fov = 2.0 * half.atan().to_degrees();

        self.bump += self.shake.step(&input, &mut self.rng);
        let shock = (self.impact.step(&input) * s.shock / 100.0).min(1.0);
        let held = self.shake.offset(s.hand_shake / 100.0, magnification);
        let steady = self.steady.step(
            s.steady,
            input.aim_pitch + held.pitch,
            input.aim_yaw + held.yaw,
            fov / self.zoom.digital(s),
            dt,
        );

        self.exposure.step(s, can(Features::HDR), input.level, dt);
        if s.autofocus {
            self.focus.whole = s.af_whole;
            let aperture = self.exposure.iris();
            let drive = focus::Drive {
                zooming: moving,
                hunt: s.hunt / 100.0,
                speed: s.focus_speed / 100.0,
                ring: s.manual_focus.then_some(input.focus),
            };
            self.focus.step(dt, half, self.zoom.optical(s), aperture, &drive, &mut self.rng);
        }

        // The REC button is on the body.
        if self.recording.is_some_and(|before| before != input.recording) {
            self.bump += 0.12;
        }
        self.recording = Some(input.recording);
        self.open = approach(self.open, if input.outdoors { 1.0 } else { 0.0 }, dt * 1.5);
        // The microphone faces forward, so moving that way catches the most air.
        let air = if input.under_water { 0.0 } else { input.air_speed * (0.8 + 0.2 * input.facing) };
        self.mic = MicInput { wind_mps: air.hypot(self.open * BREEZE), motor: moving, bump: 0.0 };

        self.display.step(s, &input);

        // The errors of the lens are those of its wide end.
        let wide = 1.0 - self.zoom.at.min(1.0);
        self.output = Output {
            pitch: held.pitch + steady.0,
            yaw: held.yaw + steady.1,
            roll: held.roll,
            down: held.down,
            fov,
            digital: self.zoom.digital(s),
            magnification,
            zoom_at: self.zoom.at,
            focus: self.focus.lens(),
            blur: if s.autofocus { self.focus.blur() * s.blur / 100.0 } else { 0.0 },
            iris: self.exposure.iris(),
            iris_blades: s.iris_blades,
            af_reach: if s.af_whole { focus::WHOLE } else { focus::SPOT } / self.zoom.digital(s),
            searching: s.autofocus && self.focus.searching(),
            gain: self.exposure.gain(),
            noise: self.exposure.noise(s),
            shutter: part(Features::MOTION_BLUR, self.exposure.shutter() * s.motion_blur / 100.0),
            distortion: part(Features::LENS, s.distortion / 100.0 * lerp(wide * wide, -0.012, 0.07)),
            vignette: part(Features::LENS, (s.vignette / 100.0 * lerp(wide, 0.14, 0.3)).min(1.0)),
            glare: part(Features::LENS, s.glare / 100.0),
            glare_knee: part(Features::LENS, s.glare_knee / 100.0),
            flare: part(Features::LENS, s.flare / 100.0),
            dirt: part(Features::LENS, s.dirt / 100.0),
            lens_x: -(steady.1.to_radians() * (held.pitch + input.aim_pitch).to_radians().cos()).tan() / half * 4.0 / 3.0,
            lens_y: steady.0.to_radians().tan() / half * 4.0 / 3.0,
            smear: part(Features::SMEAR, s.smear / 100.0),
            smear_threshold: part(Features::SMEAR, s.smear_threshold / 100.0),
            smear_length: part(Features::SMEAR, s.smear_length / 100.0),
            night: s.night,
            infrared: if s.night && can(Features::LAMPS) { s.night_lamp / 100.0 } else { 0.0 },
            light: if s.light { s.light_power / 100.0 } else { 0.0 },
            shock,
            shock_time: s.shock_time / 100.0,
        };
        &self.output
    }

    pub fn output(&self) -> &Output {
        &self.output
    }

    /// What the microphone feels. Knocks are handed out once.
    pub fn take_mic(&mut self) -> MicInput {
        MicInput { bump: std::mem::take(&mut self.bump).min(1.0), ..self.mic }
    }

    /// The camcorder's display for a picture of this size. None when it is
    /// switched off.
    pub fn osd(&self, size: (u32, u32)) -> Option<crate::engine::Osd> {
        self.display.text(&self.settings, &self.zoom, &self.output, size)
    }
}

#[cfg(test)]
mod tests;
