//! The simulation thread and the picture slots it shares with the render thread.

use crate::machine::Machine;
use rarvs_core::video::RgbFrame;
use rarvs_ntsc::params::{OsdAnchor, OsdContent, OsdElement, OsdMode, OsdText};
use rarvs_ntsc::Params;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// The output render target is this much larger than the picture in both
/// directions, so that the two targets can be told apart by their size.
pub const OUTPUT_MARGIN: u32 = 4;
/// The tape stops when no picture has arrived for this long (menu, loading).
const INPUT_TIMEOUT: Duration = Duration::from_millis(500);
/// When the simulation falls this far behind, the missed fields are dropped.
const MAX_LAG_FIELDS: u32 = 4;

/// A tightly packed BGRA picture.
#[derive(Default)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    /// Increases with every new picture; 0 means none yet.
    pub seq: u64,
    pub at: Option<Instant>,
}

#[derive(Default)]
pub struct Stats {
    pub captures: AtomicU64,
    pub uploads: AtomicU64,
    pub fields: AtomicU64,
    pub dropped_fields: AtomicU64,
    /// Smoothed times in microseconds.
    pub field_us: AtomicU32,
    pub capture_us: AtomicU32,
    pub upload_us: AtomicU32,
}

/// Exponential average; good enough for a status display.
pub fn smooth(slot: &AtomicU32, elapsed: Duration) {
    let new = elapsed.as_micros().min(u32::MAX as u128) as i64;
    let old = slot.load(Relaxed) as i64;
    slot.store(if old == 0 { new } else { old + (new - old) / 16 } as u32, Relaxed);
}

/// Where the recorded text stands: left edge and bottom, in percent.
const STAMP_AT: (f32, f32) = (7.4, 92.0);

/// Text the add-on puts on the picture (the camcorder's display). It replaces
/// the OSD of the parameters while it is set.
#[derive(Clone, Default, PartialEq)]
pub struct Osd {
    /// Added to the composite signal after the tape, so the tape does not wear it.
    pub display: String,
    /// The date stamp in the lower left, recorded on the tape with the picture.
    pub stamp: String,
}

/// Where the picture is looked at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    /// Played back from the tape (or disc).
    #[default]
    Tape,
    /// In the viewfinder of the camera, before any signal is made of it.
    Finder,
    /// On a TV at the composite video output of the camera.
    Output,
}

/// What the simulation should use from the next field on.
#[derive(Default)]
struct Settings {
    params: Params,
    /// The same without the wear of the sliders, for the views without a tape.
    clean: Params,
    view: View,
    osd: Option<Osd>,
    changed: bool,
}

impl Settings {
    fn effective(&self) -> Params {
        let mut params = match self.view {
            View::Tape => self.params.clone(),
            View::Finder => {
                let p = self.clean.clone();
                let mut params = Params {
                    standard: p.standard,
                    ntsc_228: p.ntsc_228,
                    input: p.input,
                    camera: p.camera,
                    output: p.output,
                    osd: p.osd,
                    seed: p.seed,
                    ..Params::default()
                };
                params.encoder.enabled = false;
                params.tape.enabled = false;
                params
            }
            View::Output => {
                let mut params = self.clean.clone();
                params.tape.enabled = false;
                params.ld.enabled = false;
                params.ced.enabled = false;
                params.dvd.enabled = false;
                params.vcd.enabled = false;
                params.rf.enabled = false;
                params
            }
        };
        if let Some(osd) = &self.osd {
            params.osd.enabled = true;
            params.osd.markup = osd.display.clone();
            params.osd.mode = OsdMode::Composite;
            params.osd.elements = vec![OsdElement {
                enabled: !osd.stamp.is_empty(),
                stage: OsdMode::Tape,
                x: STAMP_AT.0,
                y: STAMP_AT.1,
                valign: OsdAnchor::End,
                content: OsdContent::Text(OsdText { text: osd.stamp.clone() }),
                ..OsdElement::default()
            }];
        }
        params
    }
}

#[derive(Default)]
pub struct Shared {
    pub enabled: AtomicBool,
    /// Picture size of the current TV standard, width << 32 | height.
    size: AtomicU64,
    pub input: Mutex<Picture>,
    pub output: Mutex<Picture>,
    settings: Mutex<Settings>,
    /// Hardest hit since the last field, and how long it lasts.
    hit: Mutex<(f32, f32)>,
    error: Mutex<String>,
    pub stats: Stats,
    /// Mean linear brightness of the newest picture and of the spot in its middle;
    /// negative = none yet.
    level: AtomicU32,
    spot: AtomicU32,
    wake: Condvar,
    closed: AtomicBool,
}

/// A poisoned lock only means that a panic was caught elsewhere; every slot
/// stays valid, and panicking here would take the game down.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    pub fn size(&self) -> (u32, u32) {
        let v = self.size.load(Relaxed);
        ((v >> 32) as u32, v as u32)
    }

    pub fn error(&self) -> String {
        lock(&self.error).clone()
    }

    pub fn fail(&self, message: String) {
        *lock(&self.error) = message;
        self.enabled.store(false, Relaxed);
    }

    /// Use new parameters from the next field on; the tape keeps running.
    pub fn set_params(&self, params: Params) {
        self.set_tape(params.clone(), params);
    }

    /// `clean` is for the views that show no tape, see `params::clean`.
    pub fn set_tape(&self, params: Params, clean: Params) {
        let (w, h) = params.tv().image_size();
        let mut settings = lock(&self.settings);
        settings.params = params;
        settings.clean = clean;
        settings.changed = true;
        self.size.store((w as u64) << 32 | h as u64, Relaxed);
    }

    pub fn set_view(&self, view: View) {
        let mut settings = lock(&self.settings);
        if settings.view != view {
            settings.view = view;
            settings.changed = true;
        }
    }

    /// Show `osd` from the next field on; None returns to the parameters' own.
    pub fn set_osd(&self, osd: Option<Osd>) {
        let mut settings = lock(&self.settings);
        if settings.osd != osd {
            settings.osd = osd;
            settings.changed = true;
        }
    }

    /// The camcorder was hit, 0..1 (`camera::Output::shock`): the tape shows it
    /// from the next field on, for a time that `time` stretches (`shock_time`).
    pub fn hit(&self, strength: f32, time: f32) {
        if strength > 0.0 {
            let mut hit = lock(&self.hit);
            if strength > hit.0 {
                *hit = (strength, time);
            }
        }
    }

    pub fn start(&self) {
        *lock(&self.hit) = Default::default();
        lock(&self.error).clear();
        *lock(&self.input) = Picture::default();
        *lock(&self.output) = Picture::default();
        self.level.store((-1.0f32).to_bits(), Relaxed);
        self.spot.store((-1.0f32).to_bits(), Relaxed);
        self.enabled.store(true, Relaxed);
    }

    pub fn stop(&self) {
        self.enabled.store(false, Relaxed);
    }

    /// How bright the newest picture is, for the exposure of the camera.
    /// `whole` as in [`crate::camera::Settings::ae_whole`].
    pub fn level(&self, whole: bool) -> Option<f32> {
        let level = if whole { &self.level } else { &self.spot };
        Some(f32::from_bits(level.load(Relaxed))).filter(|v| *v >= 0.0)
    }

    /// Hand over a captured picture (render thread).
    pub fn push_input(&self, width: u32, height: u32, fill: impl FnOnce(&mut [u8])) {
        let mut slot = lock(&self.input);
        slot.width = width;
        slot.height = height;
        slot.bgra.resize((width * height * 4) as usize, 0);
        fill(&mut slot.bgra);
        slot.seq += 1;
        slot.at = Some(Instant::now());
        drop(slot);
        self.stats.captures.fetch_add(1, Relaxed);
        self.wake.notify_one();
    }
}

/// A tape deck with a simulation thread of its own, which ends with it.
pub struct Recorder(Arc<Shared>);

impl Recorder {
    pub fn new() -> Self {
        let shared = Arc::new(Shared::default());
        shared.set_params(Params::default());
        let worker = shared.clone();
        let spawned = std::thread::Builder::new().name("recam-tape".into()).spawn(move || run(&worker));
        if let Err(e) = spawned {
            shared.fail(format!("cannot start the simulation thread: {e}"));
        }
        Self(shared)
    }
}

impl Default for Recorder {
    fn default() -> Self {
        Self::new()
    }
}

impl std::ops::Deref for Recorder {
    type Target = Shared;
    fn deref(&self) -> &Shared {
        &self.0
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.0.closed.store(true, Relaxed);
        self.0.wake.notify_one();
    }
}

/// The process-wide engine, for a module that lives inside a game. The
/// simulation thread starts on first use and sleeps while the effect is off.
pub fn shared() -> &'static Shared {
    static SHARED: OnceLock<Recorder> = OnceLock::new();
    SHARED.get_or_init(Recorder::new)
}

/// The same for the middle fifth of the width and height.
fn spot(bgra: &[u8], (w, h): (usize, usize)) -> f32 {
    let rows = bgra.chunks_exact(w * 4).skip(h * 2 / 5).take((h / 5).max(1));
    let middle: Vec<u8> = rows.flat_map(|row| &row[w * 2 / 5 * 4..][..(w / 5).max(1) * 4]).copied().collect();
    brightness(&middle)
}

/// Mean linear brightness of a BGRA picture, from every 7th pixel.
fn brightness(bgra: &[u8]) -> f32 {
    static LINEAR: OnceLock<[f32; 256]> = OnceLock::new();
    let linear = LINEAR.get_or_init(|| std::array::from_fn(|i| (i as f32 / 255.0).powf(2.2)));
    let (mut sum, mut count) = (0.0, 0);
    for p in bgra.chunks_exact(4).step_by(7) {
        let at = |i: usize| linear[p[i] as usize];
        sum += 0.0722 * at(0) + 0.7152 * at(1) + 0.2126 * at(2);
        count += 1;
    }
    sum / count.max(1) as f32
}

/// Some settings (screen shape, DVD) change the size of the picture; the
/// game's render target keeps the size of the TV standard.
fn to_bgra(w: usize, h: usize, rgba: &[u8], (to_w, to_h): (u32, u32), out: &mut Vec<u8>) {
    let (to_w, to_h) = (to_w as usize, to_h as usize);
    out.resize(to_w * to_h * 4, 0);
    let bgra = |s: &[u8]| [s[2], s[1], s[0], 255];
    for (y, line) in out.chunks_exact_mut(to_w * 4).enumerate() {
        let source = &rgba[(y * 2 + 1) * h / (to_h * 2) * w * 4..][..w * 4];
        if w == to_w {
            line.chunks_exact_mut(4).zip(source.chunks_exact(4)).for_each(|(d, s)| d.copy_from_slice(&bgra(s)));
        } else {
            for (x, d) in line.chunks_exact_mut(4).enumerate() {
                d.copy_from_slice(&bgra(&source[(x * 2 + 1) * w / (to_w * 2) * 4..][..4]));
            }
        }
    }
}

/// Leave most of the machine to the game.
fn thread_count() -> usize {
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    (cores / 3).clamp(2, 6)
}

fn run(shared: &Shared) {
    let pool = match rayon::ThreadPoolBuilder::new()
        .num_threads(thread_count())
        .thread_name(|i| format!("recam-{i}"))
        .build()
    {
        Ok(pool) => pool,
        Err(e) => return shared.fail(format!("cannot start the worker threads: {e}")),
    };
    let mut machine = Machine::new(Params::default());
    let mut rgb = RgbFrame::new(1, 1);
    let mut bgra = Vec::new();
    let mut seen = 0;
    let mut next = Instant::now();
    while !shared.closed.load(Relaxed) {
        // Wait for a picture, then convert it if it is a new one.
        {
            let input = lock(&shared.input);
            let live = input.at.is_some_and(|at| at.elapsed() < INPUT_TIMEOUT);
            if !live || !shared.enabled.load(Relaxed) {
                drop(shared.wake.wait_timeout(input, Duration::from_millis(100)));
                next = Instant::now();
                continue;
            }
            if input.seq != seen {
                seen = input.seq;
                let (w, h) = (input.width as usize, input.height as usize);
                if (rgb.width, rgb.height) != (w, h) {
                    rgb = RgbFrame::new(w, h);
                }
                for (d, s) in rgb.data.chunks_exact_mut(3).zip(input.bgra.chunks_exact(4)) {
                    d.copy_from_slice(&[s[2], s[1], s[0]]);
                }
                shared.level.store(brightness(&input.bgra).to_bits(), Relaxed);
                shared.spot.store(spot(&input.bgra, (w, h)).to_bits(), Relaxed);
            }
        }

        let started = Instant::now();
        let (new_params, picture) = {
            let mut settings = lock(&shared.settings);
            (std::mem::take(&mut settings.changed).then(|| settings.effective()), shared.size())
        };
        let hit = std::mem::take(&mut *lock(&shared.hit));
        let result = catch_unwind(AssertUnwindSafe(|| {
            pool.install(|| {
                if let Some(params) = new_params {
                    machine.set_params(params);
                }
                machine.hit(hit.0, hit.1);
                let out = machine.process_field(&rgb);
                to_bgra(out.width, out.height, &out.data, picture, &mut bgra);
                picture
            })
        }));
        let (width, height) = match result {
            Ok(size) => size,
            Err(_) => {
                shared.fail("the simulation panicked with these settings".into());
                machine = Machine::new(Params::default());
                lock(&shared.settings).changed = true;
                continue;
            }
        };
        {
            let mut output = lock(&shared.output);
            std::mem::swap(&mut output.bgra, &mut bgra);
            output.width = width;
            output.height = height;
            output.seq += 1;
        }
        smooth(&shared.stats.field_us, started.elapsed());
        shared.stats.fields.fetch_add(1, Relaxed);

        let period = Duration::from_secs_f64(1.0 / machine.field_rate() as f64);
        next += period;
        let now = Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        } else if now - next > period * MAX_LAG_FIELDS {
            let missed = (now - next).as_secs_f64() / period.as_secs_f64();
            shared.stats.dropped_fields.fetch_add(missed as u64, Relaxed);
            next = now;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params;

    #[test]
    fn the_spot_is_in_the_middle() {
        let (w, h) = (100, 50);
        let lit = |i: usize| (40..60).contains(&(i % w)) && (20..30).contains(&(i / w));
        let picture: Vec<u8> = (0..w * h).flat_map(|i| [if lit(i) { 255 } else { 0 }; 4]).collect();
        assert!((spot(&picture, (w, h)) - 1.0).abs() < 1e-4 && (brightness(&picture) - 0.04).abs() < 0.01);
        assert_eq!(spot(&[0; 4], (1, 1)), 0.0);
    }

    /// The worst tape there is, seen in each of the views.
    fn film(view: View, knobs: &str, overrides: &str, osd: Option<Osd>) -> (RgbFrame, Vec<u8>) {
        let settings = Settings {
            params: params::effective(knobs, overrides).unwrap(),
            clean: params::clean(knobs, overrides).unwrap(),
            view,
            osd,
            changed: false,
        };
        let params = settings.effective();
        let (w, h) = params.tv().image_size();
        let mut picture = RgbFrame::new(w, h);
        for (i, p) in picture.data.chunks_exact_mut(3).enumerate() {
            let (x, y) = (i % w, i / w);
            p.copy_from_slice(&[(x * 200 / w) as u8 + 20, (y * 200 / h) as u8 + 20, 90]);
        }
        let mut machine = Machine::new(params);
        for _ in 0..3 {
            machine.process_field(&picture);
        }
        let out = machine.process_field(&picture).data.clone();
        (picture, out)
    }

    fn difference((picture, out): &(RgbFrame, Vec<u8>)) -> f32 {
        let pairs = picture.data.chunks_exact(3).zip(out.chunks_exact(4));
        let sum: u64 = pairs.map(|(a, b)| (0..3).map(|c| a[c].abs_diff(b[c]) as u64).sum::<u64>()).sum();
        sum as f32 / picture.data.len() as f32
    }

    #[test]
    fn views_without_a_tape_show_no_wear() {
        for format in [0, 6, 8, 12] {
            let knobs = format!(r#"{{"format_index":{format},"wear":100,"noise":100,"shake":100,"fade":100}}"#);
            let all = r#"{"rf":{"enabled":true},"dubs":2,"tbc":{"enabled":true}}"#;
            let see = |view| difference(&film(view, &knobs, all, None));
            let (tape, finder, output) = (see(View::Tape), see(View::Finder), see(View::Output));
            assert!(finder < 0.01, "{format}: {finder}");
            assert!(output > 0.1 && output < 6.0 && output < tape * 0.6, "{format}: {output}, tape {tape}");
        }
        // A disc takes the place of the tape.
        let disc = |view| difference(&film(view, "{}", r#"{"vcd":{"enabled":true}}"#, None));
        assert!(disc(View::Finder) < 0.01 && disc(View::Output) < 6.0);
    }

    #[test]
    fn every_view_shows_the_display() {
        let osd = Osd { display: "<pos=300,200>■■■■".into(), stamp: "■■■■".into() };
        for view in [View::Finder, View::Output] {
            let (plain, shown) = (film(view, "{}", "", None).1, film(view, "{}", "", Some(osd.clone())).1);
            let changed = |rows: std::ops::Range<usize>| {
                let row = plain.len() / 480;
                plain[rows.start * row..rows.end * row].iter().zip(&shown[rows.start * row..]).filter(|(a, b)| a.abs_diff(**b) > 60).count()
            };
            assert!(changed(180..260) > 500 && changed(400..480) > 500, "{view:?}");
        }
    }
}
