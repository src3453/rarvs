//! W-VHS の各段の処理時間を測る。
//!
//! ```text
//! cargo run -p rarvs-wvhs --release --example wvhs_bench -- [frames]
//! ```

use std::time::Instant;
use rarvs_wvhs::*;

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
    let (mut te, mut tt, mut td) = (0.0, 0.0, 0.0);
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
        sum += out.data.iter().map(|p| (p[0] + 2.0 * p[1] + 3.0 * p[2]) as f64).sum::<f64>();
        if f >= 2 {
            te += (t1 - t0).as_secs_f64();
            tt += (t2 - t1).as_secs_f64();
            td += (t3 - t2).as_secs_f64();
        }
    }
    let n = frames as f64 * 1e-3;
    println!("checksum {sum:.6}");
    println!(
        "encode {:6.2} ms  tape {:6.2} ms  decode {:6.2} ms  total {:6.2} ms / frame",
        te / n,
        tt / n,
        td / n,
        (te + tt + td) / n
    );
}
