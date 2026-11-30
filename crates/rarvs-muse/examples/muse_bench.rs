//! エンコード → デコードの処理時間を測る（合成した横パンの画像）。
//!
//! ```text
//! cargo run -p rarvs-muse --release --example muse_bench -- [フレーム数] [--save <file>] [--compare <file>]
//! ```
//! `--save` で MUSE 信号と復号結果を保存し、`--compare` で保存した結果との差を表示する（高速化の前後比較用）。

use rarvs_muse::decoder::{Decoder, DecoderConfig};
use rarvs_muse::encoder::{Encoder, EncoderConfig};
use rarvs_muse::format::{DECODED_HEIGHT, DECODED_WIDTH};
use rarvs_muse::signal::Picture;
use std::time::Instant;

fn picture(t: usize) -> Picture {
    let (w, h) = (DECODED_WIDTH, DECODED_HEIGHT);
    let mut data = Vec::with_capacity(w * h);
    // 左半分は静止、右半分は 1 フレームに 3 列ずつ右へ動く
    for y in 0..h {
        for x in 0..w {
            let xs = if x < w / 2 { x as f32 } else { x as f32 - 3.0 * t as f32 };
            let ys = y as f32;
            let a = 0.5 + 0.3 * (xs * 0.05).sin() * (ys * 0.031).cos();
            let b = 0.5 + 0.4 * ((xs * xs + ys * ys).sqrt() * 0.09).sin();
            let c = if ((xs as i32).div_euclid(40) + (y as i32 / 40)) % 2 == 0 { 0.85 } else { 0.15 };
            data.push([a, 0.5 * (b + c), c]);
        }
    }
    Picture { width: w, height: h, data }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let frames: usize = args.first().and_then(|s| s.parse().ok()).unwrap_or(6);
    let opt = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let pics: Vec<Picture> = (0..frames).map(picture).collect();

    let mut enc = Encoder::new(EncoderConfig::default());
    let mut dec = Decoder::new(DecoderConfig::default());
    let mut out: Vec<f32> = Vec::new();
    let (mut te, mut td, mut n) = (0.0f64, 0.0f64, 0usize);
    for pic in &pics {
        let t = Instant::now();
        let Some(f) = enc.push(pic) else { continue };
        let e = t.elapsed().as_secs_f64();
        let t = Instant::now();
        let p = dec.decode(&f).expect("decode");
        let d = t.elapsed().as_secs_f64();
        eprintln!("encode {:7.1} ms  decode {:7.1} ms", e * 1e3, d * 1e3);
        te += e;
        td += d;
        n += 1;
        out.extend(&f.data);
        out.extend(p.data.iter().flatten());
    }
    eprintln!("mean: encode {:.1} ms  decode {:.1} ms", te / n as f64 * 1e3, td / n as f64 * 1e3);

    let bytes = |v: &[f32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    if let Some(path) = opt("--save") {
        std::fs::write(path, bytes(&out)).expect("save");
    }
    if let Some(path) = opt("--compare") {
        let raw = std::fs::read(path).expect("read reference");
        let refv: Vec<f32> = raw.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect();
        assert_eq!(refv.len(), out.len(), "length differs");
        let max = refv.iter().zip(&out).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        let mean = refv.iter().zip(&out).map(|(a, b)| (a - b).abs() as f64).sum::<f64>() / out.len() as f64;
        eprintln!("vs reference: max |diff| = {max:e}, mean |diff| = {mean:e}");
    }
}
