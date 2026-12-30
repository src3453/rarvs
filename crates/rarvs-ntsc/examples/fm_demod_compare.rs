//! FM の検波方式を同じ記録・同じ雑音で比べる。数値は VHS (NTSC, SP) の輝度で、ディエンファシス後の値。
//!
//! cargo run -p rarvs-ntsc --release --example fm_demod_compare                          数値の表
//! cargo run -p rarvs-ntsc --release --example fm_demod_compare -- in.png out_dir [params.json]
//!   画像も書き出す: 条件ごとに、左上 ゼロ交差・右上 遅延線・左下 ヒルベルト変換・右下 PLL を並べた PNG

use rarvs_core::filter::Biquad;
use rarvs_core::rng::Rng;
use rarvs_core::timing::NTSC;
use rarvs_magnetic_core::MagneticModel;
use rarvs_ntsc::params::{FmDemod, LumaModel};
use rarvs_ntsc::{Params, Pipeline, RgbFrame};
use rarvs_fm_core::magnetic::MagneticTransfer;
use rarvs_fm_core::{FmChannel, FmConfig};
use std::time::Instant;

const N: usize = 910;
const LUMA_BW: f32 = 3.0e6;
/// 測る範囲 (ラインの端の過渡を除く)
const BODY: std::ops::Range<usize> = 100..800;

fn channel(demod: FmDemod, noise: f32, channel_mhz: f32) -> FmChannel {
    FmChannel::new(&FmConfig {
        fs: NTSC.fs,
        f_sync_hz: 3.4e6,
        f_white_hz: 4.4e6,
        levels: NTSC.ire,
        channel_bw_hz: channel_mhz * 1e6,
        luma_bw_hz: LUMA_BW,
        noise,
        color_under_hz: 629e3,
        color_under_level: 0.0,
        mag: MagneticTransfer::new(MagneticModel::Linear, 1.0),
        writing_speed: 5.8,
        extra_spacing: 0.0,
        head_loss: 0.27e-6,
        ja_oversample: 2,
        demod,
    })
}

/// 1 ラインの記録・再生 (エンファシス 10 dB / 0.6 MHz、ホワイトクリップ 150 IRE)
fn play(ch: &FmChannel, luma: &[f32], amp: f32, seed: u64) -> Vec<f32> {
    let mut pre = Biquad::high_shelf_at(0.6e6, 10.0, NTSC.fs);
    let mut de = Biquad::high_shelf_at(0.6e6, -10.0, NTSC.fs);
    let rec: Vec<f32> = luma.iter().map(|&v| pre.process(v).clamp(-60.0, 150.0)).collect();
    let mut out = vec![0f32; N];
    ch.process_line(&rec, &[], &[], amp, 0.0, &[], &mut Rng::new(seed), &mut out);
    out.iter().map(|&v| de.process(v)).collect()
}

/// 平坦な画の (平均, 標準偏差, |誤差| が 30 IRE を超えた割合 [%])
fn flat(ch: &FmChannel, level: f32, amp: f32, lines: u64) -> (f64, f64, f64) {
    let (mut s, mut s2, mut big, mut n) = (0f64, 0f64, 0u32, 0u32);
    for seed in 0..lines {
        for v in &play(ch, &[level; N], amp, seed)[BODY] {
            let e = (v - level) as f64;
            (s, s2, n) = (s + e, s2 + e * e, n + 1);
            big += (e.abs() > 30.0) as u32;
        }
    }
    let n = n as f64;
    (level as f64 + s / n, (s2 / n - (s / n).powi(2)).sqrt(), 100.0 * big as f64 / n)
}

/// 正弦波 (50 ± 5 IRE) の応答の (振幅 [dB], 遅れ [ns])。搬送波の位相を変えて平均する
fn response(ch: &FmChannel, mhz: f32) -> (f64, f64) {
    let w = std::f64::consts::TAU * mhz as f64 * 1e6 / NTSC.fs as f64;
    let luma: Vec<f32> = (0..N).map(|i| 50.0 + 5.0 * (w * i as f64).sin() as f32).collect();
    let (mut re, mut im, mut norm) = (0f64, 0f64, 0f64);
    for seed in 0..32 {
        let out = play(ch, &luma, 1.0, seed);
        for i in BODY {
            let hann = (std::f64::consts::PI * (i - BODY.start) as f64 / BODY.len() as f64).sin().powi(2);
            let v = (out[i] - 50.0) as f64 * hann;
            re += v * (w * i as f64).sin();
            im += v * (w * i as f64).cos();
            norm += hann * 2.5;
        }
    }
    (20.0 * (re.hypot(im) / norm).log10(), -im.atan2(re) / w / NTSC.fs as f64 * 1e9)
}

/// 黒 (7.5) から白 (100) へ上がった後の、白の部分の最低値の (平均, 最悪) [IRE]
fn bearding(ch: &FmChannel) -> (f64, f64) {
    let luma: Vec<f32> = (0..N).map(|i| if (300..600).contains(&i) { 100.0 } else { 7.5 }).collect();
    let mins: Vec<f64> = (0..200)
        .map(|seed| play(ch, &luma, 1.0, seed)[306..590].iter().fold(f32::MAX, |a, &b| a.min(b)) as f64)
        .collect();
    (mins.iter().sum::<f64>() / mins.len() as f64, mins.iter().copied().fold(f64::MAX, f64::min))
}

fn table(title: &str, cell: impl Fn(FmDemod) -> String) {
    print!("{title:<34}");
    for d in FmDemod::ALL {
        print!("{:>18}", cell(d));
    }
    println!();
}

fn numbers() {
    table("", |d| format!("{d:?}"));
    println!("-- noiseless flat field: mean / ripple rms [IRE]");
    for level in [-40.0, 7.5, 50.0, 100.0] {
        table(&format!("{level} IRE"), |d| {
            let (m, sd, _) = flat(&channel(d, 0.0, 5.5), level, 1.0, 50);
            format!("{m:.2} / {sd:.3}")
        });
    }
    println!("-- frequency response: dB / delay [ns]");
    for mhz in [0.5, 1.0, 1.5, 2.0, 2.5, 3.0] {
        table(&format!("{mhz} MHz"), |d| {
            let (db, ns) = response(&channel(d, 0.0, 5.5), mhz);
            format!("{db:+.2} / {ns:+.0}")
        });
    }
    println!("-- noise at 50 IRE: rms [IRE] / samples off by > 30 IRE [%]");
    for noise in [0.022, 0.05, 0.1, 0.2, 0.3, 0.5] {
        table(&format!("RF noise {noise} (C/N {:.0} dB)", -20.0 * (noise * 2f32.sqrt()).log10()), |d| {
            let (_, sd, big) = flat(&channel(d, noise, 5.5), 50.0, 1.0, 150);
            format!("{sd:.2} / {big:.2}")
        });
    }
    println!("-- carrier lost (noise only): mean / rms [IRE]");
    table("", |d| {
        let (m, sd, _) = flat(&channel(d, 0.022, 5.5), 50.0, 0.0, 150);
        format!("{m:.1} / {sd:.1}")
    });
    println!("-- bearding, black to white: lowest white, mean / worst [IRE]");
    for mhz in [5.5, 4.5, 4.0, 3.5] {
        table(&format!("channel {mhz} MHz"), |d| {
            let (m, w) = bearding(&channel(d, 0.0, mhz));
            format!("{m:.1} / {w:.1}")
        });
    }
    println!("-- time per line, record + channel + demodulate [us, one thread]");
    table("", |d| {
        let ch = channel(d, 0.022, 5.5);
        let luma = [50f32; N];
        let mut out = [0f32; N];
        let best = (0..5).map(|_| {
            let t = Instant::now();
            for seed in 0..400 {
                ch.process_line(&luma, &[], &[], 1.0, 0.0, &[], &mut Rng::new(seed), &mut out);
            }
            t.elapsed().as_secs_f64() / 400.0 * 1e6
        });
        format!("{:.1}", best.fold(f64::MAX, f64::min))
    });
}

fn images(input: &str, dir: &str, base: Params) {
    std::fs::create_dir_all(dir).expect("create output directory");
    let (w, h) = base.tv().image_size();
    let img = image::open(input).expect("open image").to_rgb8();
    let img = image::imageops::resize(&img, w as u32, h as u32, image::imageops::FilterType::Triangle);
    let frame = RgbFrame::from_raw(w, h, img.into_raw()).unwrap();
    type Set = fn(&mut Params);
    let cases: [(&str, Set); 4] = [
        ("normal", |_| {}),
        ("worn_head", |p| p.tape.fm_channel_mhz *= 0.7),
        ("weak_rf", |p| p.tape.fm_noise = 0.25),
        ("tracking", |p| p.transport.tracking_error = 0.6),
    ];
    for (name, set) in cases {
        let mut sheet: Option<image::RgbaImage> = None;
        for (k, d) in FmDemod::ALL.into_iter().enumerate() {
            let mut p = base.clone();
            (p.tape.enabled, p.tape.luma_model, p.tape.fm_demod) = (true, LumaModel::Fm, d);
            set(&mut p);
            let mut pl = Pipeline::new(p);
            for _ in 0..30 {
                pl.process_field(&frame);
            }
            let out = pl.output();
            let (ow, oh) = (out.width as u32, out.height as u32);
            let tile = image::RgbaImage::from_raw(ow, oh, out.data.to_vec()).unwrap();
            let sheet = sheet.get_or_insert_with(|| image::RgbaImage::new(2 * ow, 2 * oh));
            image::imageops::replace(sheet, &tile, (k as u32 % 2 * ow) as i64, (k as u32 / 2 * oh) as i64);
        }
        let path = std::path::Path::new(dir).join(format!("{name}.png"));
        sheet.unwrap().save(&path).expect("save image");
        println!("{}", path.display());
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [] => numbers(),
        [input, dir, rest @ ..] => {
            let base = rest.first().map_or_else(Params::default, |p| {
                serde_json::from_str(&std::fs::read_to_string(p).expect("read params")).expect("parse params")
            });
            images(input, dir, base);
        }
        _ => eprintln!("usage: fm_demod_compare [in.png out_dir [params.json]]"),
    }
}
