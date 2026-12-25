//! Renders the microphone model with typical scenes to 16-bit WAV files
//! (dry and wet), to listen to and to plot.
//!
//!   cargo run -p recam-core --example mic_wav --profile gmod -- <output folder>

use rarvs_core::rng::Rng;
use rarvs_fx::audio::{AudioEnvironment, AudioProcessor};
use rarvs_fx::params::AudioParams;
use recam_core::mic::{Mic, MicInput, MicParams};
use std::f32::consts::TAU;

const FS: u32 = 48000;

fn save(path: &std::path::Path, samples: &[f32]) {
    let data: Vec<u8> = samples.iter().flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    out.extend_from_slice(&FS.to_le_bytes());
    out.extend_from_slice(&(FS * 2).to_le_bytes());
    out.extend_from_slice(b"\x02\0\x10\0data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    std::fs::write(path, out).unwrap();
}

/// 0-3 s voice-like buzz, 3-6 s three gunshots, 6-9 s quiet, 9-12 s running,
/// 12-15 s falling, 15-17 s zoom, 17 s landing, 17-19 s quiet.
fn main() {
    let folder = std::path::PathBuf::from(std::env::args().nth(1).expect("output folder"));
    let mut rng = Rng::new(3);
    let mut mic = Mic::new(MicParams::default(), FS as f32, 7);
    let mut tape = AudioProcessor::new(&AudioParams { mono: true, ..AudioParams::default() }, &AudioEnvironment::default(), FS);
    let (mut dry, mut wet, mut taped) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..19 * FS {
        let t = i as f32 / FS as f32;
        let syllable = (TAU * 2.2 * t).sin().max(0.0);
        let voice = |level: f32| level * syllable * (1..12).map(|h| (TAU * 140.0 * h as f32 * t).sin() / h as f32).sum::<f32>();
        let x = match t {
            t if t < 3.0 => voice(0.12),
            t if t < 6.0 => rng.normal() * 0.8 * (-(t % 1.0) * 14.0).exp(),
            t if t < 9.0 => 0.001 * rng.normal(),
            t if t < 15.0 => voice(0.1),
            _ => 0.001 * rng.normal(),
        };
        let input = MicInput {
            wind_mps: match t {
                t if (9.0..12.0).contains(&t) => 7.6,
                t if (12.0..15.0).contains(&t) => 18.0,
                t if t < 6.0 => 1.5,
                _ => 0.0,
            },
            motor: if (15.2..16.8).contains(&t) { 1.0 } else { 0.0 },
            bump: if i == 17 * FS { 0.6 } else { 0.0 },
        };
        let x = x.clamp(-1.0, 1.0);
        dry.push(x);
        let v = mic.process(x, &input);
        wet.push(v);
        taped.extend([v, v]);
    }
    let started = std::time::Instant::now();
    for block in taped.chunks_mut(960) {
        tape.process(block);
    }
    println!("tape audio: {:.1} ms per second of sound", started.elapsed().as_secs_f64() * 1e3 / 19.0);
    save(&folder.join("dry.wav"), &dry);
    save(&folder.join("mic.wav"), &wet);
    save(&folder.join("tape.wav"), &taped.iter().step_by(2).copied().collect::<Vec<_>>());
}
