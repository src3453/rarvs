//! museld の `muse-16` 形式の MUSE 信号を復号し、指定フレームを PNG に書き出す。
//!
//! ```text
//! cargo run -p musers --release --example muse_decode -- <入力.u16> <出力.png> [フレーム番号] [--no-emphasis]
//! ```
//! 入力の先頭がフレームの先頭でなくてもよい（HD の極性から探す）。フレーム番号は見つけた先頭から数える。

use musers::decoder::{find_frame_start, Decoder, DecoderConfig};
use musers::format::{CLOCKS_PER_LINE, LINES_PER_FRAME};
use musers::signal::{MuseFrame, U16Format};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let pos: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    if pos.len() < 2 {
        eprintln!("usage: muse_decode <input.u16> <output.png> [frame] [--no-emphasis]");
        std::process::exit(2);
    }
    let target: usize = pos.get(2).map(|s| s.parse().expect("frame")).unwrap_or(2);
    let emphasis = !args.iter().any(|a| a == "--no-emphasis");

    let bytes = std::fs::read(pos[0]).expect("read input");
    let fmt = U16Format::default();
    let samples: Vec<f32> =
        bytes.chunks_exact(2).map(|b| (u16::from_le_bytes([b[0], b[1]]) as f32 - fmt.offset) / fmt.scale).collect();
    let frame_len = CLOCKS_PER_LINE as usize * LINES_PER_FRAME as usize;
    let probe = &samples[..samples.len().min(3 * frame_len)];
    let start = find_frame_start(probe).expect("no frame start found");
    eprintln!("frame start at sample {start} (line {}, clock {})", start / 480 + 1, start % 480 + 1);

    let mut dec = Decoder::new(DecoderConfig { emphasis, ..Default::default() });
    let mut n = 0;
    let mut at = start;
    while at + frame_len <= samples.len() {
        let frame = MuseFrame { data: samples[at..at + frame_len].to_vec() };
        at += frame_len;
        let pic = dec.decode(&frame);
        let info = dec.last_info().unwrap();
        let c = &info.control;
        let p = |ph: &musers::lattice::Phases| format!("{}{}{}", ph.b1 as u8, ph.b9 as u8, ph.b10 as u8);
        eprintln!(
            "frame {n:3}: levels a={:.3} b={:.1}, phases {} {}, ctl corrected {}/{} uncorrectable {}/{} lost {}/{}, motion_info {} {}",
            info.levels.0,
            info.levels.1,
            p(&info.phases[0]),
            p(&info.phases[1]),
            c[0].corrected,
            c[1].corrected,
            c[0].uncorrectable,
            c[1].uncorrectable,
            c[0].lost_groups,
            c[1].lost_groups,
            c[0].word.motion_info,
            c[1].word.motion_info,
        );
        if n == target {
            let pic = pic.expect("need at least two frames");
            let mut img = image::RgbImage::new(pic.width as u32, pic.height as u32);
            for (px, v) in img.pixels_mut().zip(&pic.data) {
                *px = image::Rgb(v.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8));
            }
            img.save(pos[1]).expect("save");
            eprintln!("saved frame {n} to {}", pos[1]);
            return;
        }
        n += 1;
    }
    eprintln!("input ended before frame {target}");
}
