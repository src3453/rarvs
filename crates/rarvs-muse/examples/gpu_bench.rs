//! GPU 版 MUSE の処理時間を測る。
//!
//! ```text
//! cargo run -p rarvs-muse --example gpu_bench --release
//! ```

use rarvs_muse::decoder::DecoderConfig;
use rarvs_muse::encoder::{Encoder, EncoderConfig};
use rarvs_muse::format::{DECODED_HEIGHT, DECODED_WIDTH};
use rarvs_muse::signal::{MuseFrame, Picture};
use std::time::Instant;
use rarvs_muse::{GpuContext, GpuMuseDecoder};

fn picture(t: usize) -> Picture {
    Picture::from_fn(|x, y| {
        let xs = x as f32 - 3.0 * t as f32;
        let ys = y as f32;
        [0.5 + 0.3 * (xs * 0.05).sin(), 0.5 + 0.3 * (ys * 0.031).cos(), if (xs as i32).div_euclid(40) % 2 == 0 { 0.8 } else { 0.2 }]
    })
}

fn main() {
    let gpu = GpuContext::new().expect("GPU");
    eprintln!("adapter: {}", gpu.adapter_name);
    let mut enc = Encoder::new(EncoderConfig::default());
    let frames: Vec<MuseFrame> = (0..9).filter_map(|t| enc.push(&picture(t))).collect();
    assert_eq!((DECODED_WIDTH, DECODED_HEIGHT), (1122, 1032));

    let mut dec = GpuMuseDecoder::new(&gpu, DecoderConfig::default());
    // 温める (GPU のクロックが上がるまで)
    for _ in 0..30 {
        for f in &frames {
            dec.decode(&gpu, f);
        }
        dec.wait(&gpu);
    }
    if let Some(p) = dec.decode_profiled(&gpu, &frames[0]) {
        let total: f64 = p.iter().map(|k| k.1).sum();
        for (name, ms) in &p {
            eprintln!("  {name:22} {ms:7.3} ms");
        }
        eprintln!("  GPU total              {total:7.3} ms");
    }

    let n = 60;
    let t = Instant::now();
    for i in 0..n {
        dec.decode(&gpu, &frames[i % frames.len()]);
    }
    dec.wait(&gpu);
    eprintln!("decode (upload + GPU, no readback): {:.2} ms/frame", t.elapsed().as_secs_f64() * 1e3 / n as f64);

    let t = Instant::now();
    for i in 0..n {
        dec.decode(&gpu, &frames[i % frames.len()]);
        let rgba = dec.read_rgba8(&gpu);
        std::hint::black_box(rgba);
    }
    eprintln!("decode + RGBA8 readback: {:.2} ms/frame", t.elapsed().as_secs_f64() * 1e3 / n as f64);
}
