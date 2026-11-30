//! 静止画を W-VHS (HD モード) で記録・再生した画像を書き出す。
//!
//! ```text
//! cargo run -p rarvs-wvhs --release --example wvhs_render -- [input.png|--pattern] out.png [noise] [frames] [rough|nosub|notbc]
//! ```
//! 出力は 768 × 1032 (16:9 で表示する)。`frames` だけ同じ画を流してテンポラル・エンファシスを効かせる。
//! `rough` はジッタ・ドロップアウト・トラック間の差を入れる。`nosub` は Sub トラックを読めなくする。
//! `notbc` は `rough` で TBC を切る。`blanking` は垂直ブランキングの DATA ラインを画面の上端に出す。

use rarvs_wvhs::format::*;
use rarvs_wvhs::*;

fn pattern() -> Picture {
    // 上: カラーバー、中: マルチバースト (HD の 5〜25 MHz 相当)、下: グレーのランプ
    let bars: [[f32; 3]; 7] = [
        [0.75, 0.75, 0.75],
        [0.75, 0.75, 0.0],
        [0.0, 0.75, 0.75],
        [0.0, 0.75, 0.0],
        [0.75, 0.0, 0.75],
        [0.75, 0.0, 0.0],
        [0.0, 0.0, 0.75],
    ];
    let (w, h) = (1920, 1080);
    Picture::from_fn(w, h, |x, y| {
        if y < h / 3 {
            bars[x * 7 / w]
        } else if y < 2 * h / 3 {
            // 1920 画素 = 74.25 MHz 標本化での周波数
            let band = x * 6 / w;
            let f_mhz = [2.0, 5.0, 10.0, 15.0, 20.0, 25.0][band];
            let v = 0.5 + 0.4 * (std::f32::consts::TAU * f_mhz / 74.25 * x as f32).sin();
            [v; 3]
        } else {
            [x as f32 / w as f32; 3]
        }
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let input = args.first().map(String::as_str).unwrap_or("--pattern");
    let output = args.get(1).map(String::as_str).unwrap_or("wvhs.png");
    let noise: f32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(TapeConfig::default().noise);
    let frames: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(4);

    let pic = if input == "--pattern" {
        pattern()
    } else {
        let img = image::open(input).expect("input").to_rgb8();
        let (w, h) = img.dimensions();
        Picture {
            width: w as usize,
            height: h as usize,
            data: img.pixels().map(|p| p.0.map(|v| v as f32 / 255.0)).collect(),
        }
    };

    let mut enc = Encoder::new(EncoderConfig::default());
    let mode = args.get(4).map(String::as_str).unwrap_or("");
    let rough = TapeConfig {
        noise,
        wow_ns: 800.0,
        jitter_ns: 3.0,
        head_jitter_ns: 20.0,
        skew_ns: 150.0,
        gain: [1.0, 1.06],
        dropouts_per_field: 15.0,
        dropout_us: 20.0,
        ..Default::default()
    };
    let tape_cfg = match mode {
        "rough" | "notbc" => rough,
        "nosub" => TapeConfig { noise, rf_level: [0.0, 1.0], ..Default::default() },
        _ => TapeConfig { noise, ..Default::default() },
    };
    let mut tape = Tape::new(tape_cfg);
    let mut dec = Decoder::new(DecoderConfig {
        tbc: mode != "notbc",
        show_blanking: mode == "blanking",
        ..Default::default()
    });
    let t0 = std::time::Instant::now();
    let mut out = None;
    for f in 0..frames {
        let fields = enc.encode_frame(&pic);
        let fields = [0, 1].map(|i| tape.process(&fields[i], 1, (2 * f + i) as u64));
        out = Some(dec.decode_frame(&fields));
    }
    let out = out.unwrap();
    eprintln!("{frames} frames in {:.2?} ({:.0} ms/frame)", t0.elapsed(), t0.elapsed().as_secs_f32() * 1e3 / frames as f32);

    let mut img = image::RgbImage::new(DECODED_WIDTH as u32, DECODED_HEIGHT as u32);
    for (p, v) in img.pixels_mut().zip(&out.data) {
        p.0 = v.map(|c| (c * 255.0 + 0.5) as u8);
    }
    img.save(output).expect("save");
}
