//! ティザーを作るための道具。
//!
//! revhs-teaser2 program <名前> <始まり [秒]> <長さ [秒]>
//!     reVHS のデモ番組を 754×480 / 59.94p の rgb24 で標準出力へ流す
//! revhs-teaser2 tape <映像.rgb> <段取り.json> <位置.json>
//!     映像を VHS に録画したものとして再生し、754×480 / 59.94p の rgba を標準出力へ流す。
//! revhs-teaser2 spout <番組> <名前>
//!     デモ番組を Spout2 で送り続ける (壁の箱につなぐ、外部の映像)
//! revhs-teaser2 sound
//!     音声に、テープの音の劣化を掛ける
//!     段取りの `events` は [出力の秒, "play" | "cue" | "stop"] の並び。早送りは、ヘッドの軌跡から計算する

#[allow(dead_code)]
mod media {
    pub const WIDTH: usize = 754;
    pub const HEIGHT: usize = 480;
    pub const FIELD_RATE: f64 = 60_000.0 / 1001.0;
}
#[allow(dead_code, clippy::all)]
mod programs {
    include!(concat!(env!("OUT_DIR"), "/programs.rs"));
}

use media::{FIELD_RATE, HEIGHT, WIDTH};
use rarvs_ntsc::{Pipeline, RgbFrame};
use rarvs_osd::params::OsdTransport;
use rarvs_tape::deck::{Deck, TapeMode};
use rarvs_tape::tracking::{Tracking, rf_profile};
use rayon::prelude::*;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};

const STRIDE: usize = WIDTH * 3;
const SIZE: usize = STRIDE * HEIGHT;

fn program(args: &[String]) {
    let p = programs::by_name(&args[0]).expect("番組の名前");
    let first = (args[1].parse::<f64>().unwrap() * FIELD_RATE).round() as i64;
    let n = (args[2].parse::<f64>().unwrap() * FIELD_RATE).round() as i64;
    let mut out = std::io::stdout().lock();
    let mut frame = vec![0u8; SIZE];
    for t in first..first + n {
        let paint = p.painter(t);
        frame.par_chunks_exact_mut(STRIDE).enumerate().for_each(|(y, row)| paint(y, row));
        out.write_all(&frame).unwrap();
    }
}

struct Reel {
    file: File,
    tracks: i64,
    cache: HashMap<i64, Vec<u8>>,
}

impl Reel {
    fn load(&mut self, tracks: &[i64]) {
        self.cache.retain(|t, _| tracks.contains(t));
        for &t in tracks {
            if let std::collections::hash_map::Entry::Vacant(e) = self.cache.entry(t) {
                let mut b = vec![0u8; SIZE];
                self.file.seek(SeekFrom::Start(t.clamp(0, self.tracks - 1) as u64 * SIZE as u64)).unwrap();
                self.file.read_exact(&mut b).unwrap();
                e.insert(b);
            }
        }
    }
}

fn tape(args: &[String]) {
    let file = File::open(&args[0]).expect("映像");
    let tracks = file.metadata().unwrap().len() as i64 / SIZE as i64;
    let mut reel = Reel { file, tracks, cache: HashMap::new() };
    let plan: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&args[1]).unwrap()).unwrap();
    let num = |k: &str| plan[k].as_f64().unwrap_or(0.0);
    let total = (num("seconds") * FIELD_RATE).round() as u64;
    let events: Vec<(u64, String)> =
        plan["events"].as_array().unwrap().iter().map(|e| ((e[0].as_f64().unwrap() * FIELD_RATE).round() as u64, e[1].as_str().unwrap().to_owned())).collect();
    // 位置合わせ: [出力の秒, テープの秒] に置き直す (早送りの行き過ぎを、頭出しする)
    let seeks: Vec<(u64, f64)> = plan["seeks"].as_array().into_iter().flatten().map(|e| ((e[0].as_f64().unwrap() * FIELD_RATE).round() as u64, e[1].as_f64().unwrap() * FIELD_RATE)).collect();

    let knobs = rarvs_ffi::knobs::Knobs { wear: num("wear"), noise: num("noise"), shake: num("shake"), fade: num("fade"), seed: 1987, overrides: plan["overrides"].to_string(), ..Default::default() };
    let mut p = rarvs_ffi::knobs::build(&knobs).unwrap();
    p.deck.tracking_shift = num("tracking") as f32;
    p.deck.auto_tracking_s = 1.6;
    p.deck.search_speed = num("search") as f32;
    let mut pipeline = Pipeline::new(p);
    let mut deck = Deck::new(0.0, false);
    deck.set_mode(TapeMode::Stop);
    let mut tracking = Tracking::default();
    let mut frame = RgbFrame::new(WIDTH, HEIGHT);
    let mut stopped = true;
    let mut cued = false;
    let mut positions = Vec::new();
    let mut out = std::io::stdout().lock();

    for n in 0..total {
        if let Some((_, to)) = seeks.iter().find(|s| s.0 == n) {
            deck.seek(*to);
        }
        for (_, what) in events.iter().filter(|e| e.0 == n) {
            let (mode, transport) = match what.as_str() {
                "play" => (TapeMode::Play, OsdTransport::Play),
                "cue" => (TapeMode::Cue, OsdTransport::Cue),
                _ => (TapeMode::Stop, OsdTransport::Stop),
            };
            // 頭の停止は、まだ何も押していないので、文字を出さない
            if n > 0 && !pipeline.params().osd.enabled {
                let mut p = pipeline.params().clone();
                p.osd.enabled = true;
                pipeline.set_params(p);
            }
            pipeline.director().lock().unwrap().signals.transport = transport;
            if mode == TapeMode::Play {
                if stopped {
                    deck = Deck::new(deck.position(), true);
                }
                let p = pipeline.params();
                tracking.disturb(&p.deck, p.seed);
            }
            stopped = mode == TapeMode::Stop;
            cued |= mode == TapeMode::Cue;
            deck.set_mode(mode);
        }
        pipeline.set_timecode(Some((deck.position() / 2.0) as u64));
        positions.push(deck.position() / FIELD_RATE);
        if stopped {
            pipeline.set_tape_scan(None);
            pipeline.process_standby([16, 24, 192]);
        } else {
            let p = pipeline.params();
            let (std, seed, play) = (pipeline.standard(), p.seed, deck.mode() == TapeMode::Play);
            let mut d = p.deck.clone();
            tracking.step(&d, seed, std.field_rate, play);
            // 早送りから戻ったときの調整は、終わりのテロップと重なるので出さない
            pipeline.director().lock().unwrap().signals.tracking = play && !cued && tracking.searching();
            let offset = tracking.offset();
            let rf = if play { rf_profile(&d, offset, std.raster_lines) } else { Vec::new() };
            // 早送りのノイズバーを、文字とテロップに掛からない高さへ動かす
            d.tracking = if play { 0.0 } else { offset + num("bars") as f32 };
            let parity = (pipeline.field_index() & 1) as u8;
            let scan = deck.step(&d, std, parity, p.transport.head_switch_lines, seed).tape;
            let mut need: Vec<i64> = scan.lines.iter().flatten().map(|l| l.track).collect();
            need.sort_unstable();
            need.dedup();
            reel.load(&need);
            frame.data.par_chunks_exact_mut(STRIDE).zip(&scan.lines).for_each(|(dst, l)| match l {
                Some(l) => dst.copy_from_slice(&reel.cache[&l.track][l.line * STRIDE..(l.line + 1) * STRIDE]),
                None => dst.fill(0),
            });
            pipeline.set_tracking(rf);
            pipeline.set_tape_scan(Some(scan));
            pipeline.process_field(&frame);
        }
        out.write_all(&pipeline.output().data).unwrap();
    }
    std::fs::write(&args[2], serde_json::to_string(&positions).unwrap()).unwrap();
}

/// デモ番組を Spout2 で送る。止められるまで続ける
fn spout(args: &[String]) {
    use rarvs_livein::{Sink, VideoInfo, spout::Sender};
    let p = programs::by_name(&args[0]).expect("番組の名前");
    let mut tx = Sender::create(&args[1]).expect("Spout2 の送り手");
    let info = VideoInfo { width: WIDTH as u32, height: HEIGHT as u32, aspect: (4, 3), rate: (60_000, 1001) };
    let mut frame = vec![0u8; SIZE];
    let mut rgba = vec![255u8; WIDTH * HEIGHT * 4];
    let began = std::time::Instant::now();
    loop {
        let t = began.elapsed().as_secs_f64();
        let paint = p.painter((t * FIELD_RATE) as i64);
        frame.par_chunks_exact_mut(STRIDE).enumerate().for_each(|(y, row)| paint(y, row));
        rgba.chunks_exact_mut(4).zip(frame.chunks_exact(3)).for_each(|(d, s)| d[..3].copy_from_slice(s));
        tx.video(&info, &rgba).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
}

/// テープの音声トラックの劣化。標準入力の f32le / 48 kHz / ステレオを、遅れを詰めて標準出力へ流す
fn sound() {
    let knobs = rarvs_ffi::knobs::Knobs { wear: 10.0, noise: 7.0, shake: 7.0, fade: 4.0, seed: 1987, ..Default::default() };
    let mut p = rarvs_ffi::knobs::build(&knobs).unwrap();
    p.audio.mode = rarvs_ntsc::params::AudioMode::Hifi;
    p.audio.hiss_db = -56.0;
    let mut proc = rarvs_fx::audio::AudioProcessor::new(&p.audio, &p.audio_env(), 48_000);
    let mut bytes = Vec::new();
    std::io::stdin().lock().read_to_end(&mut bytes).unwrap();
    let mut buf: Vec<f32> = bytes.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
    let skip = proc.latency() * 2;
    buf.resize(buf.len() + skip, 0.0);
    buf.chunks_mut(8192).for_each(|c| proc.process(c));
    let out: Vec<u8> = buf[skip..].iter().flat_map(|v| v.to_le_bytes()).collect();
    std::io::stdout().lock().write_all(&out).unwrap();
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("program") if args.len() == 4 => program(&args[1..]),
        Some("tape") if args.len() == 4 => tape(&args[1..]),
        Some("spout") if args.len() == 3 => spout(&args[1..]),
        Some("sound") => sound(),
        _ => eprintln!("使い方は src/main.rs の先頭にあります"),
    }
}
