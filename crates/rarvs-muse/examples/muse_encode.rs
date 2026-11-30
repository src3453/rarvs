//! 画像を MUSE 信号（museld の `muse-16` 形式）にエンコードする。
//!
//! ```text
//! cargo run -p rarvs-muse --release --example muse_encode -- <入力画像> <出力.u16> [フレーム数] [--no-emphasis] [--still]
//! ```
//! 入力は MUSE 処理格子（1122 × 1032）に双一次補間で合わせる。`--still` は制御信号の動き情報を「完全静止」にする。

use rarvs_muse::control::ControlWord;
use rarvs_muse::encoder::{Encoder, EncoderConfig};
use rarvs_muse::signal::{Picture, U16Format};
use std::io::BufWriter;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let pos: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    if pos.len() < 2 {
        eprintln!("usage: muse_encode <input image> <output.u16> [frames] [--no-emphasis] [--still]");
        std::process::exit(2);
    }
    let frames: usize = pos.get(2).map(|s| s.parse().expect("frames")).unwrap_or(30);
    let emphasis = !args.iter().any(|a| a == "--no-emphasis");
    let still = args.iter().any(|a| a == "--still");

    let img = image::open(pos[0]).expect("open input").to_rgb32f();
    let src = Picture {
        width: img.width() as usize,
        height: img.height() as usize,
        data: img.pixels().map(|p| p.0).collect(),
    };
    let pic = src.resize(rarvs_muse::format::DECODED_WIDTH, rarvs_muse::format::DECODED_HEIGHT);

    let control = ControlWord { motion_info: if still { 1 } else { 0 }, ..Default::default() };
    // --still のときは動き情報を固定（完全静止）、それ以外は前後のフレームの差から自動で決める
    let mut enc = Encoder::new(EncoderConfig { emphasis, control, auto_motion_info: !still, ..Default::default() });
    let mut out = BufWriter::new(std::fs::File::create(pos[1]).expect("create output"));
    let fmt = U16Format::default();
    // 1 フレーム先読み（動き情報・動きベクトルを該当フィールドに正しく載せる）
    for _ in 0..frames {
        if let Some(f) = enc.push(&pic) {
            fmt.write_frame(&f, &mut out).expect("write");
        }
    }
    if let Some(f) = enc.finish() {
        fmt.write_frame(&f, &mut out).expect("write");
    }
    eprintln!("wrote {frames} frames ({} MB)", frames * 1125 * 480 * 2 / 1_000_000);
}
