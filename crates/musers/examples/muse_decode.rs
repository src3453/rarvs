//! museld の `muse-16` 形式の MUSE 信号を復号し、指定フレームを PNG に書き出す。
//!
//! ```text
//! cargo run -p musers --release --example muse_decode -- <入力.u16> <出力.png> [フレーム番号] [--no-emphasis]
//! ```

use musers::decoder::{Decoder, DecoderConfig};
use musers::signal::U16Format;
use std::io::BufReader;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let pos: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    if pos.len() < 2 {
        eprintln!("usage: muse_decode <input.u16> <output.png> [frame] [--no-emphasis]");
        std::process::exit(2);
    }
    let target: usize = pos.get(2).map(|s| s.parse().expect("frame")).unwrap_or(2);
    let emphasis = !args.iter().any(|a| a == "--no-emphasis");
    let mut r = BufReader::new(std::fs::File::open(pos[0]).expect("open input"));
    let fmt = U16Format::default();
    let mut dec = Decoder::new(DecoderConfig { emphasis, ..Default::default() });
    let mut n = 0;
    while let Some(frame) = fmt.read_frame(&mut r).expect("read") {
        let pic = dec.decode(&frame);
        let info = dec.last_info().unwrap();
        eprintln!("frame {n}: levels {:?}, phases {:?}", info.levels, info.phases);
        if n == target {
            let pic = pic.expect("need at least two frames");
            let mut img = image::RgbImage::new(pic.width as u32, pic.height as u32);
            for (p, v) in img.pixels_mut().zip(&pic.data) {
                *p = image::Rgb(v.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8));
            }
            img.save(pos[1]).expect("save");
            eprintln!("saved frame {n} to {}", pos[1]);
            return;
        }
        n += 1;
    }
    eprintln!("input ended before frame {target}");
}
