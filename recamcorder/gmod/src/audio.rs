//! Puts the game's sound through the camcorder microphone and the tape.
//!
//! The engine plays through DirectSound and Lua (`sound.PlayFile`) through
//! BASS; inside the process both end in WASAPI. This module hooks the two
//! methods that surround every write there, `IAudioRenderClient::GetBuffer` and
//! `ReleaseBuffer`, and changes the samples in place just before they leave.
//! That happens on the sound threads of Windows and BASS, not on the game's.
//!
//! Streams opened before the hook do not tell their format. Shared-mode
//! streams normally use the mix format of the device; that assumption is
//! checked against the samples, and a stream that does not fit is left alone.

use crate::hook::patch;
use recam_core::engine::{lock, shared, smooth};
use recam_core::mic::{Link, Mic, MicInput, MicParams};
use rarvs_fx::audio::{AudioEnvironment, AudioProcessor};
use rarvs_fx::params::AudioParams;
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicPtr, AtomicU32, AtomicU64, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, IAudioClient, IAudioRenderClient, IMMDeviceEnumerator,
    MMDeviceEnumerator, WAVEFORMATEX, WAVEFORMATEXTENSIBLE, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
use windows::core::{HRESULT, Interface};

const GET_BUFFER: usize = 3;
const RELEASE_BUFFER: usize = 4;
/// A stream that has been quiet for this long no longer counts.
const STREAM_TIMEOUT: Duration = Duration::from_millis(500);
/// Without news from the game (paused, loading) the plain sound comes back.
const INPUT_TIMEOUT: u64 = 400;
/// Buffers in a row that must agree before a stream is trusted or given up.
const TRUST: i8 = 3;
const DISTRUST: i8 = -20;
/// Time to fade between the plain and the processed sound [s].
const FADE: f32 = 0.04;
/// Below this volume the game's sound is too coarse to be scaled back up.
const MIN_VOLUME: f32 = 0.02;

type GetBufferFn = unsafe extern "system" fn(*mut c_void, u32, *mut *mut u8) -> HRESULT;
type ReleaseBufferFn = unsafe extern "system" fn(*mut c_void, u32, u32) -> HRESULT;

static GET_ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static RELEASE_ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

/// Mix format of the output device: rate << 32 | channels; 0 = unknown.
static FORMAT: AtomicU64 = AtomicU64::new(0);

/// When the game last reported [ms since `epoch`]; 0 = switched off.
static HEARD: AtomicU64 = AtomicU64::new(0);
static VOLUME: AtomicU32 = AtomicU32::new(0);
static WIND: AtomicU32 = AtomicU32::new(0);
static MOTOR: AtomicU32 = AtomicU32::new(0);
static BUMP: AtomicU32 = AtomicU32::new(0);
/// Gain of the main stream and level of the others, see `mic::Link`.
static GAIN: AtomicU32 = AtomicU32::new(0);
static OTHERS: AtomicU32 = AtomicU32::new(0);

pub static BLOCK_US: AtomicU32 = AtomicU32::new(0);
pub static BLOCKS: AtomicU64 = AtomicU64::new(0);

struct Settings {
    mic: MicParams,
    tape: Option<(AudioParams, AudioEnvironment)>,
    /// Whether to use `tape`.
    record: bool,
    version: u32,
}

static SETTINGS: Mutex<Settings> =
    Mutex::new(Settings { mic: MicParams { wind: 1.0, clip: 1.0, handling: 1.0, hiss: 1.0 }, tape: None, record: true, version: 0 });

/// Sound before (left) and after the processing of the main stream.
#[cfg(feature = "tap")]
pub static TAP: Mutex<(Vec<f32>, Vec<f32>)> = Mutex::new((Vec::new(), Vec::new()));
/// The same for the other streams.
#[cfg(feature = "tap")]
pub static TAP_OTHERS: Mutex<(Vec<f32>, Vec<f32>)> = Mutex::new((Vec::new(), Vec::new()));

struct Chain {
    fs: f32,
    mic: Mic,
    tape: Option<AudioProcessor>,
    main: bool,
    version: u32,
    /// 0 = plain sound, 1 = processed.
    wet: f32,
    work: Vec<f32>,
}

struct Stream {
    client: usize,
    buffer: (usize, u32),
    /// Counts buffers that hold the expected format, down for those that do not.
    fit: i8,
    seen: Instant,
    chain: Option<Chain>,
}

static STREAMS: Mutex<Vec<Stream>> = Mutex::new(Vec::new());

fn load(value: &AtomicU32) -> f32 {
    f32::from_bits(value.load(Relaxed))
}

fn now_ms() -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

pub fn enabled() -> bool {
    let heard = HEARD.load(Relaxed);
    heard != 0 && now_ms().saturating_sub(heard) < INPUT_TIMEOUT
}

/// Streams being processed and streams left alone because of their format.
pub fn streams() -> (usize, usize) {
    let streams = lock(&STREAMS);
    let live = streams.iter().filter(|s| s.seen.elapsed() < STREAM_TIMEOUT);
    (live.clone().filter(|s| s.chain.is_some()).count(), live.filter(|s| s.fit <= DISTRUST).count())
}

/// `record`: put the sound on the tape as well.
pub fn set_mic(mic: MicParams, record: bool) {
    let mut s = lock(&SETTINGS);
    (s.mic, s.record) = (mic, record);
    s.version += 1;
}

/// The tape's sound track; None leaves the microphone alone.
pub fn set_tape(tape: Option<(AudioParams, AudioEnvironment)>) {
    // Rebuilding the tape for nothing would be heard as a small gap.
    let describe = |tape: &Option<(AudioParams, AudioEnvironment)>| format!("{tape:?}");
    let mut s = lock(&SETTINGS);
    if describe(&s.tape) != describe(&tape) {
        s.tape = tape;
        s.version += 1;
    }
}

/// What happens around the microphone now; call it at least every 0.4 s to
/// keep the processing on. `volume` is the game's master volume, which is
/// already in the sound but must not reach the automatic level control.
/// None switches the processing off. Knocks add up until heard.
pub fn set_input(input: Option<(f32, MicInput)>) {
    let Some((volume, input)) = input else {
        HEARD.store(0, Relaxed);
        return;
    };
    let clean = |v: f32| if v.is_finite() { v } else { 0.0 };
    VOLUME.store(clean(volume).clamp(0.0, 1.0).to_bits(), Relaxed);
    WIND.store(clean(input.wind_mps).to_bits(), Relaxed);
    MOTOR.store(clean(input.motor).to_bits(), Relaxed);
    let bump = clean(input.bump).clamp(0.0, 1.0);
    if bump > 0.0 {
        let _ = BUMP.fetch_update(Relaxed, Relaxed, |old| Some((f32::from_bits(old) + bump).min(1.0).to_bits()));
    }
    HEARD.store(now_ms(), Relaxed);
}

impl Chain {
    fn new(fs: f32, main: bool) -> Self {
        let mut chain =
            Self { fs, mic: Mic::new(MicParams::default(), fs, 0x7a9e), tape: None, main, version: u32::MAX, wet: 0.0, work: Vec::new() };
        chain.refresh();
        chain
    }

    fn refresh(&mut self) {
        // The audio thread must not wait for the game.
        let Ok(s) = SETTINGS.try_lock() else { return };
        if s.version == self.version {
            return;
        }
        self.version = s.version;
        // Noise is added once, by the main stream.
        let mic = if self.main { s.mic } else { MicParams { wind: 0.0, handling: 0.0, hiss: 0.0, ..s.mic } };
        self.mic.set_params(mic);
        self.tape = s.tape.as_ref().filter(|_| s.record).map(|(params, env)| {
            // Faults of the tape hit sound and picture at the same time.
            let mut env = *env;
            if let Some(video) = &mut env.video {
                video.start_field = shared().stats.fields.load(Relaxed);
            }
            let mut params = AudioParams { mono: true, ..params.clone() };
            if !self.main {
                params.hiss_db = -120.0;
                params.hum_db = -120.0;
                params.hifi_rf_noise_db = -120.0;
                params.hifi_buzz = 0.0;
            }
            AudioProcessor::new(&params, &env, self.fs as u32)
        });
    }

    fn process(&mut self, samples: &mut [f32], channels: usize) {
        self.refresh();
        let (volume, on) = (load(&VOLUME), enabled());
        self.mic.set_link(if self.main {
            // Fades out by itself when the other streams end.
            let others = load(&OTHERS);
            OTHERS.store((others * (-(samples.len() as f32) / (channels as f32 * self.fs * 0.2)).exp()).to_bits(), Relaxed);
            Link { others, gain: None }
        } else {
            let gain = load(&GAIN);
            Link { others: 0.0, gain: (gain > 0.0).then_some(gain) }
        });
        let mut input = MicInput::default();
        if self.main {
            input = MicInput { wind_mps: load(&WIND), motor: load(&MOTOR), bump: f32::from_bits(BUMP.swap(0, Relaxed)) };
        }
        // Left and right are averaged; centre and surround join at half level.
        self.work.clear();
        for frame in samples.chunks_exact(channels) {
            let mono = match frame {
                [m] => *m,
                [l, r, rest @ ..] => 0.5 * (l + r + rest.iter().sum::<f32>()),
                [] => 0.0,
            };
            let mono = if mono.is_finite() { mono / volume.max(MIN_VOLUME) } else { 0.0 };
            let v = self.mic.process(mono.clamp(-4.0, 4.0), &input);
            input.bump = 0.0;
            self.work.extend([v, v]);
        }
        let (level, gain) = self.mic.level();
        if self.main {
            GAIN.store(gain.to_bits(), Relaxed);
        } else {
            OTHERS.store(load(&OTHERS).max(level).to_bits(), Relaxed);
        }
        if let Some(tape) = &mut self.tape {
            tape.process(&mut self.work);
        }
        #[cfg(feature = "tap")]
        {
            let mut tap = lock(if self.main { &TAP } else { &TAP_OTHERS });
            tap.0.extend(samples.chunks_exact(channels).map(|f| f[0]));
            tap.1.extend(self.work.iter().step_by(2));
        }
        let (target, step) = (if on { 1.0 } else { 0.0 }, 1.0 / (FADE * self.fs));
        for (frame, wet) in samples.chunks_exact_mut(channels).zip(self.work.chunks_exact(2)) {
            self.wet += (target - self.wet).clamp(-step, step);
            for (c, v) in frame.iter_mut().enumerate() {
                // The picture has one loudspeaker's worth of sound: front only.
                let new = wet.get(c).copied().unwrap_or(0.0) * volume;
                *v += (new - *v) * self.wet;
            }
        }
    }
}

/// Whether the samples can be floats; None if they are all zero. Game sound is
/// far below 8, and 16-bit samples read as floats are nearly all denormal or
/// huge. A sound that dies away has a few tiny values too.
fn plausible(samples: &[f32]) -> Option<bool> {
    let (mut fine, mut tiny) = (0, 0);
    for v in samples.iter().filter(|v| **v != 0.0) {
        if v.is_nan() || v.abs() >= 8.0 {
            return Some(false);
        }
        if v.abs() > 1e-20 { fine += 1 } else { tiny += 1 }
    }
    (fine + tiny > 0).then_some(fine > tiny)
}

/// Whether `bytes` from `at` lie in one piece of accessible memory.
fn mapped(at: usize, bytes: usize) -> bool {
    let mut info = MEMORY_BASIC_INFORMATION::default();
    let size = std::mem::size_of::<MEMORY_BASIC_INFORMATION>();
    let found = unsafe { VirtualQuery(Some(at as *const c_void), &mut info, size) } != 0;
    found && at + bytes <= info.BaseAddress as usize + info.RegionSize
}

unsafe extern "system" fn get_buffer(this: *mut c_void, frames: u32, data: *mut *mut u8) -> HRESULT {
    let original: GetBufferFn = unsafe { std::mem::transmute(GET_ORIGINAL.load(Relaxed)) };
    let result = unsafe { original(this, frames, data) };
    if result.is_ok() && !data.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let mut streams = lock(&STREAMS);
            let now = Instant::now();
            streams.retain(|s| now - s.seen < STREAM_TIMEOUT * 4);
            let index = streams.iter().position(|s| s.client == this as usize).unwrap_or_else(|| {
                streams.push(Stream { client: this as usize, buffer: (0, 0), fit: 0, seen: now, chain: None });
                streams.len() - 1
            });
            streams[index].buffer = (unsafe { *data } as usize, frames);
        }));
    }
    result
}

unsafe extern "system" fn release_buffer(this: *mut c_void, written: u32, flags: u32) -> HRESULT {
    let original: ReleaseBufferFn = unsafe { std::mem::transmute(RELEASE_ORIGINAL.load(Relaxed)) };
    let flags = catch_unwind(AssertUnwindSafe(|| unsafe { change(this as usize, written, flags) })).unwrap_or(flags);
    unsafe { original(this, written, flags) }
}

/// Process the buffer about to be released; returns the flags to pass on.
unsafe fn change(client: usize, written: u32, flags: u32) -> u32 {
    const SILENT: u32 = AUDCLNT_BUFFERFLAGS_SILENT.0 as u32;
    let format = FORMAT.load(Relaxed);
    let (rate, channels) = ((format >> 32) as f32, (format & 0xff) as usize);
    let on = enabled();
    let mut streams = lock(&STREAMS);
    let now = Instant::now();
    // Wind and hiss are added once, by the first trusted stream.
    let live = |s: &Stream| s.fit >= TRUST && now - s.seen < STREAM_TIMEOUT;
    let main = streams.iter().find(|s| live(s)).is_some_and(|s| s.client == client);
    let Some(stream) = streams.iter_mut().find(|s| s.client == client) else { return flags };
    let (data, room) = std::mem::take(&mut stream.buffer);
    if data == 0 || written == 0 || written > room || channels == 0 {
        return flags;
    }
    stream.seen = now;
    if !on && stream.chain.as_ref().is_none_or(|c| c.wet <= 0.0) {
        stream.chain = None;
        return flags;
    }

    let count = written as usize * channels;
    let silent = flags & SILENT != 0;
    if stream.fit < TRUST {
        if silent || stream.fit <= DISTRUST {
            return flags;
        }
        let fine = mapped(data, count * 4) && data % 4 == 0;
        match if fine { plausible(unsafe { std::slice::from_raw_parts(data as *const f32, count) }) } else { Some(false) } {
            Some(true) => stream.fit = stream.fit.max(0) + 1,
            Some(false) => stream.fit = stream.fit.min(0) - 1,
            None => {}
        }
        return flags;
    }

    let started = Instant::now();
    let samples = unsafe { std::slice::from_raw_parts_mut(data as *mut f32, count) };
    if silent {
        samples.fill(0.0);
    }
    if stream.chain.as_ref().is_none_or(|c| c.fs != rate || c.main != main) {
        let wet = stream.chain.as_ref().map_or(0.0, |c| c.wet);
        stream.chain = Some(Chain { wet, ..Chain::new(rate, main) });
    }
    if let Some(chain) = &mut stream.chain {
        chain.process(samples, channels);
    }
    BLOCKS.fetch_add(1, Relaxed);
    smooth(&BLOCK_US, started.elapsed());
    flags & !SILENT
}

/// Hook the sound output of this process. Later calls only read the format of
/// the output device again, in case it has changed.
pub fn install() -> Result<(), String> {
    // COM on the game's thread belongs to the game.
    let work = std::thread::spawn(|| unsafe { install_on_this_thread() });
    if !RELEASE_ORIGINAL.load(SeqCst).is_null() && !GET_ORIGINAL.load(SeqCst).is_null() {
        return Ok(());
    }
    work.join().unwrap_or_else(|_| Err("panic while opening the sound device".into()))
}

unsafe fn install_on_this_thread() -> Result<(), String> {
    let text = |e: windows::core::Error| format!("sound device: {e}");
    unsafe {
        // Not uninitialized again: the thread ends right after.
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().map_err(text)?;
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(text)?;
        let device = devices.GetDefaultAudioEndpoint(eRender, eConsole).map_err(text)?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None).map_err(text)?;
        let format = client.GetMixFormat().map_err(text)?;
        let WAVEFORMATEX { nSamplesPerSec: rate, nChannels: channels, wBitsPerSample: bits, wFormatTag: tag, .. } = *format;
        // 3 = IEEE float; the extensible form names it in the first field of its GUID.
        let float = match tag {
            3 => true,
            0xfffe => {
                let sub = (*format.cast::<WAVEFORMATEXTENSIBLE>()).SubFormat;
                sub.data1 == 3
            }
            _ => false,
        };
        let opened = client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 0, 0, format, None).map_err(text);
        CoTaskMemFree(Some(format.cast()));
        opened?;
        if !float || bits != 32 || !(1..=8).contains(&channels) {
            return Err(format!("sound device: unsupported mix format ({bits} bits, {channels} channels)"));
        }
        FORMAT.store((rate as u64) << 32 | channels as u64, Relaxed);

        let render: IAudioRenderClient = client.GetService().map_err(text)?;
        let vtable: *mut *mut c_void = *render.as_raw().cast();
        for (index, ours, original) in [
            // Release first: without a buffer from `get_buffer` it only passes through.
            (RELEASE_BUFFER, release_buffer as *const () as *mut c_void, &RELEASE_ORIGINAL),
            (GET_BUFFER, get_buffer as *const () as *mut c_void, &GET_ORIGINAL),
        ] {
            // Hooked once and for good, like the Direct3D side.
            if original.load(SeqCst).is_null() {
                original.store(*vtable.add(index), SeqCst);
                patch(vtable.add(index), ours)?;
            }
        }
        // One reference keeps the hooked code loaded.
        static KEPT: std::sync::Once = std::sync::Once::new();
        KEPT.call_once(|| std::mem::forget((render, client)));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_floats_from_integers() {
        let wave = |i: usize| (i as f32 * 0.05).sin();
        let floats: Vec<f32> = (0..960).map(|i| 0.003 * wave(i)).collect();
        assert_eq!(plausible(&floats), Some(true));
        assert_eq!(plausible(&[0.0; 960]), None);
        for level in [20.0, 300.0, 20000.0] {
            let pair = |i: usize| (level * wave(i)) as i16 as u16 as u32;
            let integers: Vec<f32> = (0..960).map(|i| f32::from_bits(pair(i) << 16 | pair(i))).collect();
            assert_eq!(plausible(&integers), Some(false), "{level}");
        }
    }
}
