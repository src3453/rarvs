//! 画像をパンしながら DV のエラーを通し、最後のフレームを PPM に書き出す (見た目の確認用)。
//!
//! cargo run -p rarvs-dv --release --example errors -- in.ppm out.ppm '{"noise_rate":60,"ecc_miss":0.3}' [フレーム数] [パン px/フレーム]

use rarvs_core::video::VideoFrame;
use rarvs_dv::{DvFormat, DvParams, DvSim};

const NTSC: DvFormat =
    DvFormat { active_width: 754, frame_lines: 480, fs: 4.0 * (315.0e6 / 88.0), frame_rate: 30000.0 / 1001.0, pal: false };

/// コメントなしの P6 (8 bit) だけを読む
fn read_ppm(path: &str) -> (usize, usize, Vec<u8>) {
    let d = std::fs::read(path).expect("read ppm");
    let (mut pos, mut head) = (2, [0usize; 3]);
    for v in head.iter_mut() {
        while d[pos].is_ascii_whitespace() {
            pos += 1;
        }
        while d[pos].is_ascii_digit() {
            *v = *v * 10 + (d[pos] - b'0') as usize;
            pos += 1;
        }
    }
    (head[0], head[1], d[pos + 1..].to_vec())
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (iw, ih, img) = read_ppm(&a[1]);
    let p: DvParams = serde_json::from_str(a.get(3).map_or("{}", |s| s)).expect("params");
    let frames: u64 = a.get(4).map_or(30, |s| s.parse().unwrap());
    let pan: f32 = a.get(5).map_or(4.0, |s| s.parse().unwrap());
    let (w, h) = NTSC.image_size();
    let mut dv = DvSim::new(NTSC);
    let mut out = VideoFrame::new(w, h);
    for i in 0..frames * 2 {
        // 最後のフィールドで元の位置に着く
        let dx = (frames * 2 - 1 - i) as f32 * 0.5 * pan;
        let mut f = VideoFrame::new(w, h);
        for y in 0..h {
            let sy = y * ih / h;
            for x in 0..w {
                let sx = (x as f32 * iw as f32 / w as f32 + dx).rem_euclid(iw as f32) as usize % iw;
                for c in 0..3 {
                    f.data[(y * w + x) * 3 + c] = img[(sy * iw + sx) * 3 + c] as f32 / 255.0;
                }
            }
        }
        let r = dv.process(&f, (i & 1) as u8, i / 2, &p, 1);
        for y in ((i & 1) as usize..h).step_by(2) {
            let s = y * w * 3..(y + 1) * w * 3;
            out.data[s.clone()].copy_from_slice(&r.data[s]);
        }
    }
    println!("{:?}", dv.stats);
    let mut d = format!("P6\n{w} {h}\n255\n").into_bytes();
    d.extend(out.data.iter().map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
    std::fs::write(&a[2], d).expect("write ppm");
}
