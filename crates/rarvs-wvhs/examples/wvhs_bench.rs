//! W-VHS の各段の処理時間を測る。`rgba` は GUI の出力 (768 → 1122 の横補間と 8 bit 化) を含む。
//!
//! ```text
//! cargo run -p rarvs-wvhs --release --example wvhs_bench -- [frames]
//! ```

use rarvs_wvhs::format::DECODED_WIDTH;
use rarvs_wvhs::signal::Resampler;
use rarvs_wvhs::*;
use std::time::Instant;

/// GUI の出力幅 (MUSE と同じ 1122)
const OUT_W: usize = 1122;

fn to_rgba(p: &Picture, widen: &Resampler, out: &mut [u8]) {
    use rayon::prelude::*;
    out.par_chunks_mut(OUT_W * 4).enumerate().for_each_init(
        || (vec![0f32; p.width], vec![0f32; OUT_W]),
        |(ch, wide), (y, row)| {
            let src = &p.data[y * p.width..(y + 1) * p.width];
            for c in 0..3 {
                for (d, s) in ch.iter_mut().zip(src) {
                    *d = s[c];
                }
                widen.apply(ch, 1, wide);
                for (x, v) in wide.iter().enumerate() {
                    row[x * 4 + c] = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                }
            }
        },
    );
}

fn main() {
    let frames: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(20);
    let (w, h) = (1122, 1032);
    let pic = Picture::from_fn(w, h, |x, y| [x as f32 / w as f32, y as f32 / h as f32, ((x ^ y) & 255) as f32 / 255.0]);
    let mut enc = Encoder::new(EncoderConfig::default());
    let mut tape = Tape::new(TapeConfig {
        jitter_ns: 3.0,
        head_jitter_ns: 2.0,
        dropouts_per_field: 20.0,
        ..TapeConfig::default()
    });
    let mut dec = Decoder::new(DecoderConfig::default());
    let widen = Resampler::new(DECODED_WIDTH, OUT_W);
    let mut rgba = vec![0u8; OUT_W * h * 4];
    let (mut te, mut tt, mut td, mut tr) = (0.0, 0.0, 0.0, 0.0);
    let mut sum = 0f64;
    // 実際の経路 (src-tauri の WvhsChain) と同じく、バッファはフレーム間で使い回す
    let mut rec = [TciField::blank(0), TciField::blank(1)];
    let mut play = [TciField::blank(0), TciField::blank(1)];
    let mut out = Picture { width: 0, height: 0, data: Vec::new() };
    for f in 0..frames + 2 {
        let t0 = Instant::now();
        enc.encode_frame_into(&pic, &mut rec);
        let t1 = Instant::now();
        tape.process_frame_into(&rec, 1, 2 * f as u64, &mut play);
        let t2 = Instant::now();
        dec.decode_frame_into(&play, &mut out);
        let t3 = Instant::now();
        to_rgba(&out, &widen, &mut rgba);
        let t4 = Instant::now();
        sum += rgba.iter().step_by(97).map(|&v| v as f64).sum::<f64>();
        if f >= 2 {
            te += (t1 - t0).as_secs_f64();
            tt += (t2 - t1).as_secs_f64();
            td += (t3 - t2).as_secs_f64();
            tr += (t4 - t3).as_secs_f64();
        }
    }
    let n = frames as f64 * 1e-3;
    println!("checksum {sum:.6}");
    println!(
        "encode {:6.2} ms  tape {:6.2} ms  decode {:6.2} ms  rgba {:6.2} ms  total {:6.2} ms / frame",
        te / n,
        tt / n,
        td / n,
        tr / n,
        (te + tt + td + tr) / n
    );
}
