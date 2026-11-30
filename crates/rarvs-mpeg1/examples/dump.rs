//! MPEG-1 ストリームを書き出し、自前デコーダで往復を確認する開発用ツール。
//!
//! ```text
//! cargo run -p rarvs-mpeg1 --example dump -- .tmp/vcd_test.m1v [B 枚数] [pal 0/1]
//! ffmpeg -f mpegvideo -i .tmp/vcd_test.m1v -f null -
//! ```

use rarvs_mpeg1::{CodecFormat, Decoder, EncodeParams, Encoder, Yuv420};

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| "vcd_test.m1v".into());
    let b_frames: u32 = args.next().and_then(|v| v.parse().ok()).unwrap_or(2);
    let pal = args.next().is_some_and(|v| v == "1");
    let f = CodecFormat {
        width: 352,
        height: if pal { 288 } else { 240 },
        frame_rate: if pal { 25 } else { 30 },
        frame_rate_num: if pal { 25 } else { 30000 },
        frame_rate_den: if pal { 1 } else { 1001 },
        pal,
        aspect: (4, 3),
    };
    let mut enc = Encoder::new(f);
    let mut dec = Decoder::new(f);
    let p = EncodeParams {
        bitrate_kbps: 1152.0,
        gop_frames: 9,
        motion_search: 8,
        b_frames,
        ..Default::default()
    };
    eprintln!("b_frames={b_frames} pal={pal}");
    let mut stream = Vec::new();
    let mut sources: Vec<Yuv420> = Vec::new();
    let mut se = 0.0;
    let mut n = 0.0;
    for i in 0..12 {
        let src = frame(i, f.width, f.height);
        sources.push(src.clone());
        for e in enc.push(&src, &p) {
            let idx = e.temporal as usize % sources.len();
            let source = &sources[idx];
            let d = dec.decode(&e.data, true).expect("decode");
            if d.yuv != e.recon {
                let mut first = None;
                let mut max = 0i32;
                let mut count = 0usize;
                for (i, (a, b)) in d.yuv.y.iter().zip(&e.recon.y).enumerate() {
                    let diff = (*a as i32 - *b as i32).abs();
                    if diff != 0 {
                        count += 1;
                        max = max.max(diff);
                        if first.is_none() {
                            first = Some((i % d.yuv.width, i / d.yuv.width, *a, *b));
                        }
                    }
                }
                panic!(
                    "{:?} temporal {} recon mismatch: {:?} count={count} max={max}",
                    e.kind, e.temporal, first
                );
            }
            for (a, b) in source.y.iter().zip(&e.recon.y) {
                let diff = *a as f64 - *b as f64;
                se += diff * diff;
                n += 1.0;
            }
            eprintln!(
                "{:?} q={} bits={} temporal={}",
                e.kind, e.q, e.bits, e.temporal
            );
            stream.extend_from_slice(&e.data);
        }
    }
    let mse = se / n;
    let psnr = if mse <= 0.0 {
        f64::INFINITY
    } else {
        10.0 * (255.0 * 255.0 / mse).log10()
    };
    eprintln!("luma psnr = {psnr:.2} dB");
    std::fs::create_dir_all(".tmp").ok();
    std::fs::write(&path, &stream).unwrap();
    eprintln!("wrote {} bytes to {path}", stream.len());
}

fn frame(shift: usize, w: usize, h: usize) -> Yuv420 {
    let mut f = Yuv420::new(w, h);
    let cw = f.cw();
    for y in 0..h {
        for x in 0..w {
            let gradient = (x * 255 / w) as i32;
            let ramp = (y * 127 / h) as i32;
            let bx = (x + shift * 5) % (w + 80);
            let by = (y + shift * 3) % (h + 80);
            let boxed = bx < 90 && by < 70;
            let v = if boxed {
                230
            } else {
                (gradient + ramp + shift as i32 * 7).rem_euclid(256)
            };
            f.y[y * w + x] = v.clamp(1, 254) as u8;
        }
    }
    for y in 0..h / 2 {
        for x in 0..cw {
            let bx = (x * 2 + shift * 5) % (w + 80);
            let by = (y * 2 + shift * 3) % (h + 80);
            let boxed = bx < 90 && by < 70;
            f.cb[y * cw + x] = if boxed { 60 } else { 128 };
            f.cr[y * cw + x] = if boxed { 200 } else { 96 };
        }
    }
    f
}
