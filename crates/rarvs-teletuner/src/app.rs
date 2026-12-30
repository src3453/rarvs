//! ウィンドウと音声出力。音の溜まり具合に合わせてフィールドを進めるので、画面と音がずれない。

use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use minifb::{Key as K, KeyRepeat, Scale, ScaleMode, Window, WindowOptions};
use rarvs_composite::frame::RgbaFrame;
use rarvs_teletuner::source::Received;
use rarvs_teletuner::tuner::FIELD_RATE;
use rarvs_teletuner::{Key, Profile, Tuner};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::SIZE;

/// 溜めておく音の長さ [ミリ秒]
const BUFFER_MS: usize = 80;

struct Audio {
    tx: Producer<f32>,
    rate: u32,
    _stream: cpal::Stream,
}

fn open_audio() -> Result<Audio, String> {
    let device = cpal::default_host().default_output_device().ok_or("出力デバイスがありません")?;
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    let rate = config.sample_rate();
    let (tx, rx) = RingBuffer::new(rate as usize * BUFFER_MS / 1000);
    let stream = match config.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, config.config(), rx),
        SampleFormat::I16 => build::<i16>(&device, config.config(), rx),
        SampleFormat::I32 => build::<i32>(&device, config.config(), rx),
        f => return Err(format!("未対応のサンプル形式 {f}")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(Audio { tx, rate, _stream: stream })
}

fn build<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut rx: Consumer<f32>,
) -> Result<cpal::Stream, cpal::Error> {
    let channels = config.channels.max(1) as usize;
    device.build_output_stream(
        config,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            for frame in data.chunks_mut(channels) {
                let v = rx.pop().unwrap_or(0.0);
                // 3 ch 目からは鳴らさない
                for (i, s) in frame.iter_mut().enumerate() {
                    *s = T::from_sample(if i < 2 { v } else { 0.0 });
                }
            }
        },
        |e| eprintln!("音声出力: {e}"),
        None,
    )
}

const DIGITS: [(K, K); 10] = [
    (K::Key0, K::NumPad0),
    (K::Key1, K::NumPad1),
    (K::Key2, K::NumPad2),
    (K::Key3, K::NumPad3),
    (K::Key4, K::NumPad4),
    (K::Key5, K::NumPad5),
    (K::Key6, K::NumPad6),
    (K::Key7, K::NumPad7),
    (K::Key8, K::NumPad8),
    (K::Key9, K::NumPad9),
];

const KEYS: [(K, Key); 7] = [
    (K::Right, Key::NextPage),
    (K::Left, Key::PreviousPage),
    (K::Home, Key::Index),
    (K::R, Key::Reveal),
    (K::Space, Key::Replay),
    (K::S, Key::Silence),
    (K::PageDown, Key::NextPage),
];

pub fn run(fields: &[Received], profile: Profile, page: Option<(u16, u8)>, font: &str) -> Result<(), String> {
    let mut audio = open_audio().map_err(|e| eprintln!("音なしで動かします: {e}")).ok();
    let mut tuner = Tuner::new(profile, audio.as_ref().map_or(48_000, |a| a.rate));
    tuner.set_font(font);
    if let Some((program, page)) = page {
        tuner.select(program, page);
    }
    let options = WindowOptions { resize: true, scale: Scale::X1, scale_mode: ScaleMode::AspectRatioStretch, ..Default::default() };
    let mut window = Window::new("rarvs-teletuner", SIZE.0, SIZE.1, options).map_err(|e| e.to_string())?;
    window.set_target_fps(60);
    println!("0〜9: 番組番号 (3 けた)  ←→: ページ  Home: 総目次  R: 隠し文字  Space: 付加音をもう一度  S: 付加音を止める  Esc: 終了");

    let mut signal = fields.iter().cycle();
    let mut frame = RgbaFrame::new(SIZE.0, SIZE.1);
    let mut pixels = vec![0u32; SIZE.0 * SIZE.1];
    let (started, mut done) = (Instant::now(), 0u64);
    while window.is_open() && !window.is_key_down(K::Escape) {
        for k in window.get_keys_pressed(KeyRepeat::No) {
            if let Some(d) = DIGITS.iter().position(|&(a, b)| k == a || k == b) {
                tuner.key(Key::Digit(d as u8));
            } else if let Some((_, key)) = KEYS.iter().find(|(a, _)| *a == k) {
                tuner.key(*key);
            }
        }
        match &mut audio {
            Some(a) => {
                let per_field = (u64::from(a.rate) * u64::from(FIELD_RATE.1)).div_ceil(u64::from(FIELD_RATE.0)) as usize;
                while a.tx.slots() >= per_field {
                    for v in tuner.field(signal.next().cloned()) {
                        // 空きは確かめてある
                        let _ = a.tx.push(v);
                    }
                }
            }
            None => {
                let due = started.elapsed() * FIELD_RATE.0 / FIELD_RATE.1;
                while Duration::from_secs(done) < due {
                    tuner.field(signal.next().cloned());
                    done += 1;
                }
            }
        }
        tuner.render(&mut frame);
        for (p, c) in pixels.iter_mut().zip(frame.data.chunks_exact(4)) {
            *p = u32::from_be_bytes([0, c[0], c[1], c[2]]);
        }
        window.set_title(&format!("rarvs-teletuner — {}", tuner.status()));
        window.update_with_buffer(&pixels, SIZE.0, SIZE.1).map_err(|e| e.to_string())?;
    }
    Ok(())
}
