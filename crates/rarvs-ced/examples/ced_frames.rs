//! 画像を CED に通して PPM に書き出し、数値と 1 フィールドの処理時間を表示する。
//!
//! `cargo run -p rarvs-ced --release --example ced_frames -- 入力.ppm 出力先 [フィールド数] [JSON の設定]`
//! 入力を `bars` にするとカラーバー、`gray` にすると 50 % の灰色を使う。

use rarvs_ced::{CedFormat, CedParams, CedSim};
use rarvs_core::video::VideoFrame;
use std::time::Instant;

fn read_ppm(path: &str, w: usize, h: usize) -> VideoFrame {
    let b = std::fs::read(path).unwrap();
    let mut at = 0;
    let mut token = || {
        while b[at].is_ascii_whitespace() {
            at += 1;
        }
        let start = at;
        while !b[at].is_ascii_whitespace() {
            at += 1;
        }
        std::str::from_utf8(&b[start..at]).unwrap().to_owned()
    };
    assert_eq!(token(), "P6");
    let (iw, ih): (usize, usize) = (token().parse().unwrap(), token().parse().unwrap());
    token();
    let px = &b[at + 1..];
    let mut f = VideoFrame::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let i = (y * ih / h * iw + x * iw / w) * 3;
            for c in 0..3 {
                f.data[(y * w + x) * 3 + c] = px[i + c] as f32 / 255.0;
            }
        }
    }
    f
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let pal = std::env::var("CED_PAL").is_ok();
    let format = if pal { CedFormat::pal() } else { CedFormat::ntsc() };
    let (w, h) = format.image_size();
    let input = match a[0].as_str() {
        "bars" => {
            let mut f = VideoFrame::new(w, h);
            for (i, px) in f.data.chunks_exact_mut(3).enumerate() {
                let bar = (i % w) * 8 / w;
                let on = 0.75;
                px.copy_from_slice(&[
                    if bar & 2 == 0 { on } else { 0.0 },
                    if bar & 4 == 0 { on } else { 0.0 },
                    if bar & 1 == 0 { on } else { 0.0 },
                ]);
            }
            f
        }
        "gray" => {
            let mut f = VideoFrame::new(w, h);
            f.data.fill(0.5);
            f
        }
        path => read_ppm(path, w, h),
    };
    let fields: u64 = a.get(2).map_or(16, |v| v.parse().unwrap());
    let mut p: CedParams = a.get(3).map_or_else(CedParams::default, |v| serde_json::from_str(v).unwrap());
    p.enabled = true;
    let mut sim = CedSim::new(format);
    let mut spent = 0.0;
    for i in 0..fields {
        let t = Instant::now();
        let out = sim.process(&input, (i & 1) as u8, 1000 + i / 2, &p, 1);
        if i >= 4 {
            spent += t.elapsed().as_secs_f64();
        }
        if i + 1 == fields {
            let mut b = format!("P6\n{w} {h}\n255\n").into_bytes();
            b.extend(out.data.iter().map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8));
            std::fs::write(&a[1], b).unwrap();
        }
    }
    println!("{:.2} ms/field  {:?}", 1e3 * spent / (fields - 4).max(1) as f64, sim.stats());
}
