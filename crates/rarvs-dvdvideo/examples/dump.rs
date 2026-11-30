//! MPEG-2 ストリームを書き出し、自前デコーダで往復を確認する開発用ツール。
//!
//! ```text
//! cargo run -p rarvs-dvdvideo --example dump -- .tmp/dvd_test.m2v [B 枚数] [field 0/1]
//! ffmpeg -f mpegvideo -i .tmp/dvd_test.m2v -f null -
//! ```

use rarvs_dvdvideo::DvdVideoParams;
use rarvs_dvdvideo::mpeg2::{CodecFormat, Decoder, Encoder, Yuv420};

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| "dvd_test.m2v".into());
    let b_frames: u32 = args.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let field_motion = args.next().map(|v| v != "0").unwrap_or(b_frames > 0);
    let f = CodecFormat {
        width: 720,
        height: 480,
        frame_rate: 30,
        frame_rate_num: 30000,
        frame_rate_den: 1001,
        pal: false,
    };
    let mut enc = Encoder::new(f);
    let mut dec = Decoder::new(f);
    let p = DvdVideoParams {
        bitrate_kbps: 8000.0,
        gop_frames: 9,
        motion_search: 12,
        b_frames,
        field_motion,
        ..DvdVideoParams::default()
    };
    eprintln!("b_frames={b_frames} field_motion={field_motion}");
    let mut stream = Vec::new();
    let mut sources: Vec<Yuv420> = Vec::new();
    let mut mse = 0.0;
    let mut n = 0.0;
    for i in 0..12 {
        let src = frame(i);
        sources.push(src.clone());
        for e in enc.push(&src, &p) {
            let i = e.temporal as usize % sources.len();
            let src = &sources[i];
            if stream.is_empty() {
                let codes = rarvs_dvdvideo::mpeg2::bits::find_start_codes(&e.data);
                eprintln!(
                    "  start codes: {:?}",
                    codes
                        .iter()
                        .take(60)
                        .map(|(p, c)| (*p, *c))
                        .collect::<Vec<_>>()
                );
            }
            let d = dec.decode(&e.data, true).unwrap();
            std::fs::write(format!(".tmp/y_src_{i}.raw"), &src.y).unwrap();
            std::fs::write(format!(".tmp/y_rec_{i}.raw"), &e.recon.y).unwrap();
            std::fs::write(format!(".tmp/y_dec_{i}.raw"), &d.yuv.y).unwrap();
            std::fs::write(format!(".tmp/cb_rec_{i}.raw"), &e.recon.cb).unwrap();
            stream.extend_from_slice(&e.data);
            let mut se = 0.0f64;
            let mut sd = 0.0f64;
            for (a, b) in src.y.iter().zip(&e.recon.y) {
                let v = *a as f64 - *b as f64;
                se += v * v;
            }
            for (a, b) in e.recon.y.iter().zip(&d.yuv.y) {
                let v = *a as f64 - *b as f64;
                sd += v * v;
            }
            eprintln!(
                "frame {i:2} {:?} temporal={} bytes={} q={} stats={:?} recon-vs-src {:.2} dB, recon-vs-dec {:.2} dB",
                e.kind,
                e.temporal,
                e.data.len(),
                e.q,
                d.stats,
                10.0 * (255.0 * 255.0 / (se / (src.y.len() as f64))).log10(),
                10.0 * (255.0 * 255.0 / (sd / (src.y.len() as f64))).log10()
            );
            for (a, b) in src.y.iter().zip(&d.yuv.y) {
                let d = *a as f32 - *b as f32;
                mse += d * d;
                n += 1.0;
            }
        }
    }
    std::fs::write(&path, &stream).unwrap();
    eprintln!(
        "PSNR(Y) = {:.2} dB",
        10.0 * (255.0 * 255.0 / (mse / n)).log10()
    );
    eprintln!("wrote {} ({} bytes)", path, stream.len());
}

fn frame(i: usize) -> Yuv420 {
    let mut f = Yuv420::new(720, 480);
    for y in 0..480 {
        for x in 0..720 {
            let cx = (x as i32 - 80 - i as i32 * 24).rem_euclid(560);
            let cy = (y as i32 - 40 - i as i32 * 8).rem_euclid(400);
            let boxed = cx < 120 && cy < 100;
            f.y[y * 720 + x] = if boxed {
                210
            } else {
                35 + ((x * 7 + y * 3) % 24) as u8
            };
        }
    }
    for y in 0..240 {
        for x in 0..360 {
            f.cb[y * 360 + x] = if (x + y + i) % 40 < 20 { 90 } else { 160 };
            f.cr[y * 360 + x] = if (x + i) % 30 < 15 { 180 } else { 100 };
        }
    }
    f
}
