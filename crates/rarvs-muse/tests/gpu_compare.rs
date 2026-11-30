//! GPU 版 MUSE デコーダと CPU 版 (`rarvs-muse`) の比較。GPU アダプタが無ければ飛ばす。

use rarvs_muse::decoder::{Decoder, DecoderConfig, DecoderMode};
use rarvs_muse::encoder::{Encoder, EncoderConfig};
use rarvs_muse::format::{DECODED_HEIGHT, DECODED_WIDTH};
use rarvs_muse::signal::{MuseFrame, Picture};
use rarvs_muse::{GpuContext, GpuMuseDecoder};

/// 左半分は静止、右半分は 1 フレームに `speed` 列ずつ右へ動く絵 (細かい模様・色・格子を含む)
fn picture(t: usize, speed: f32) -> Picture {
    picture_with(t, speed, false, 0)
}

/// `whole` なら画面全体が横に `speed` 列、縦に `vspeed` 行ずつ動く (全体動きベクトルが出る)
fn picture_with(t: usize, speed: f32, whole: bool, vspeed: i32) -> Picture {
    let (w, h) = (DECODED_WIDTH, DECODED_HEIGHT);
    let mut data = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let xs = if x < w / 2 && !whole { x as f32 } else { x as f32 - speed * t as f32 };
            let ys = y as f32 - if whole { (vspeed * t as i32) as f32 } else { 0.0 };
            let a = 0.5 + 0.3 * (xs * 0.05).sin() * (ys * 0.031).cos();
            let b = 0.5 + 0.4 * ((xs * xs + ys * ys).sqrt() * 0.09).sin();
            let c = if ((xs as i32).div_euclid(40) + (ys as i32).div_euclid(40)) % 2 == 0 { 0.85 } else { 0.15 };
            data.push([a, 0.5 * (b + c), c]);
        }
    }
    Picture { width: w, height: h, data }
}

/// CPU のエンコーダで信号を作る (1 フレーム先読み)
fn signals(frames: usize, speed: f32, noise: f32) -> Vec<MuseFrame> {
    let mut enc = Encoder::new(EncoderConfig::default());
    let mut out: Vec<MuseFrame> = (0..frames + 1).filter_map(|t| enc.push(&picture(t, speed))).collect();
    // 再現性のある簡単な雑音 (一様分布、±noise)
    let mut s = 0x1234_5678u32;
    for f in &mut out {
        for v in f.data.iter_mut() {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            *v += noise * (2.0 * (s as f32 / u32::MAX as f32) - 1.0);
        }
    }
    out
}

struct Stats {
    max: f32,
    mean: f64,
    /// 1/255 を超えて違う画素の割合
    over_lsb: f64,
}

fn compare(cpu: &Picture, gpu: &[[f32; 3]]) -> Stats {
    let (mut max, mut sum, mut over) = (0.0f32, 0.0f64, 0usize);
    for (a, b) in cpu.data.iter().zip(gpu) {
        for c in 0..3 {
            let d = (a[c].clamp(0.0, 1.0) - b[c].clamp(0.0, 1.0)).abs();
            max = max.max(d);
            sum += d as f64;
            if d > 1.0 / 255.0 {
                over += 1;
            }
        }
    }
    let n = (cpu.data.len() * 3) as f64;
    Stats { max, mean: sum / n, over_lsb: over as f64 / n }
}

fn run(label: &str, cfg: DecoderConfig, input: &[MuseFrame]) {
    let Ok(gpu) = GpuContext::new() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let mut cpu = Decoder::new(cfg);
    let mut dec = GpuMuseDecoder::new(&gpu, cfg);
    for (i, f) in input.iter().enumerate() {
        let want = cpu.decode(f).expect("cpu decode");
        dec.decode(&gpu, f);
        let got = dec.read_rgb(&gpu);
        let info = dec.read_info(&gpu);
        let cpu_info = cpu.last_info().unwrap();
        assert_eq!(info.control, cpu_info.control, "{label} frame {i}: control");
        assert_eq!(info.first_field_phase_inferred, cpu_info.first_field_phase_inferred);
        assert!((info.levels.0 - cpu_info.levels.0).abs() < 1e-4 && (info.levels.1 - cpu_info.levels.1).abs() < 1e-2);
        let s = compare(&want, &got);
        eprintln!(
            "{label} frame {i}: max {:.5} ({:.2} LSB), mean {:.2e}, >1 LSB {:.4}%",
            s.max,
            s.max * 255.0,
            s.mean,
            s.over_lsb * 100.0
        );
        assert!(s.max * 255.0 < 3.0, "{label} frame {i}: max diff {} LSB", s.max * 255.0);
        assert!(s.over_lsb < 1e-3, "{label} frame {i}: {}% of samples differ by more than 1 LSB", s.over_lsb * 100.0);
    }
}

#[test]
fn full_decoder_matches_cpu_on_pan() {
    run("full", DecoderConfig::default(), &signals(5, 3.0, 0.0));
}

#[test]
fn full_decoder_matches_cpu_with_global_motion() {
    let mut enc = Encoder::new(EncoderConfig::default());
    let input: Vec<MuseFrame> = (0..6).filter_map(|t| enc.push(&picture_with(t, 4.5, true, 2))).collect();
    let mut cpu = Decoder::new(DecoderConfig::default());
    let vectors: Vec<_> = input.iter().map(|f| { cpu.decode(f); cpu.last_info().unwrap().vectors }).collect();
    eprintln!("vectors: {vectors:?}");
    assert!(vectors.iter().any(|v| v[0] != Default::default()), "test needs non-zero vectors");
    run("global", DecoderConfig::default(), &input);
}

#[test]
fn full_decoder_matches_cpu_with_noise() {
    run("noise", DecoderConfig::default(), &signals(4, 1.5, 1.0));
}

#[test]
fn intra_and_inter_modes_match_cpu() {
    let input = signals(3, 3.0, 0.0);
    run("intra", DecoderConfig { mode: DecoderMode::IntraField, ..Default::default() }, &input);
    run("inter", DecoderConfig { mode: DecoderMode::InterFrame, ..Default::default() }, &input);
}

#[test]
fn no_emphasis_matches_cpu() {
    let mut enc = Encoder::new(EncoderConfig { emphasis: false, ..Default::default() });
    let input: Vec<MuseFrame> = (0..4).filter_map(|t| enc.push(&picture(t, 2.0))).collect();
    run("no-emphasis", DecoderConfig { emphasis: false, ..Default::default() }, &input);
}

// ---------------------------------------------------------------------------
// エンコーダ・エンコード → デコードの経路
// ---------------------------------------------------------------------------

use rarvs_muse::{GpuMuseChain, MuseInput, Transmission};

/// 画像を 8 ビット RGB に量子化して、GPU には RGB8、CPU には同じ値の Picture を渡す
fn quantized(pic: &Picture) -> (Vec<u8>, Picture) {
    let bytes: Vec<u8> = pic.data.iter().flat_map(|p| p.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)).collect();
    let data = bytes.chunks_exact(3).map(|c| [c[0], c[1], c[2]].map(|v| v as f32 / 255.0)).collect();
    (bytes, Picture { width: pic.width, height: pic.height, data })
}

fn run_chain(label: &str, enc_cfg: EncoderConfig, pics: &[Picture]) {
    let Ok(gpu) = GpuContext::new() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let mut enc = Encoder::new(enc_cfg);
    let mut dec = Decoder::new(DecoderConfig::default());
    let mut chain = GpuMuseChain::new(&gpu, enc_cfg, DecoderConfig::default());
    for (i, pic) in pics.iter().enumerate() {
        let (bytes, q) = quantized(pic);
        let cpu_frame = enc.push(&q);
        let input = MuseInput::Rgb8 { data: &bytes, width: q.width as u32, height: q.height as u32 };
        let produced = chain.push(&gpu, input, Transmission::default());
        assert_eq!(produced, cpu_frame.is_some());
        let Some(cpu_frame) = cpu_frame else { continue };
        let gpu_frame = chain.enc.read_frame(&gpu);
        let (mut max, mut at) = (0.0f32, 0usize);
        for (k, (a, b)) in cpu_frame.data.iter().zip(&gpu_frame.data).enumerate() {
            let d = (a - b).abs();
            if d > max {
                max = d;
                at = k;
            }
        }
        let want = dec.decode(&cpu_frame).unwrap();
        let ci = dec.last_info().unwrap();
        let gi = chain.dec.read_info(&gpu);
        let s = compare(&want, &chain.dec.read_rgb(&gpu));
        eprintln!(
            "{label} frame {i}: signal max {max:.4} codes (line {}, clock {}); vectors {:?}; image max {:.2} LSB, >1 LSB {:.4}%",
            at / 480 + 1,
            at % 480 + 1,
            ci.vectors,
            s.max * 255.0,
            s.over_lsb * 100.0
        );
        assert_eq!(gi.control, ci.control, "{label} frame {i}: control words");
        assert!(max < 0.05, "{label} frame {i}: signal differs by {max} codes");
        assert!(s.max * 255.0 < 3.0 && s.over_lsb < 1e-3, "{label} frame {i}: image differs");
    }
}

#[test]
fn chain_matches_cpu_on_pan() {
    let pics: Vec<Picture> = (0..5).map(|t| picture_with(t, 4.5, true, 2)).collect();
    run_chain("chain", EncoderConfig::default(), &pics);
}

#[test]
fn chain_matches_cpu_on_still_and_scene_change() {
    let a = picture(0, 0.0);
    let b = picture_with(3, 30.0, true, 7);
    let pics = vec![a.clone(), a.clone(), a, b.clone(), b];
    run_chain("scene", EncoderConfig::default(), &pics);
}

/// 処理格子と違う大きさの入力 (縮小) と、エンファシスなし
#[test]
fn chain_matches_cpu_with_resize_and_no_emphasis() {
    let Ok(gpu) = GpuContext::new() else { return };
    let cfg = EncoderConfig { emphasis: false, ..Default::default() };
    let (w, h) = (1920usize, 1080usize);
    let big: Vec<u8> = (0..w * h).flat_map(|i| {
        let (x, y) = ((i % w) as f32, (i / w) as f32);
        [((x * 0.13).sin() * 120.0 + 128.0) as u8, ((y * 0.07).cos() * 100.0 + 128.0) as u8, (((x + y) as usize / 50 % 2) * 200 + 20) as u8]
    }).collect();
    let src = Picture { width: w, height: h, data: big.chunks_exact(3).map(|c| [c[0], c[1], c[2]].map(|v| v as f32 / 255.0)).collect() };
    let pic = src.resize(DECODED_WIDTH, DECODED_HEIGHT);
    let mut enc = Encoder::new(cfg);
    let mut chain = GpuMuseChain::new(&gpu, cfg, DecoderConfig { emphasis: false, ..Default::default() });
    for _ in 0..3 {
        let cpu = enc.push(&pic);
        chain.push(&gpu, MuseInput::Rgb8 { data: &big, width: w as u32, height: h as u32 }, Transmission::default());
        if let Some(cpu) = cpu {
            let g = chain.enc.read_frame(&gpu);
            let max = cpu.data.iter().zip(&g.data).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
            eprintln!("resize: signal max {max:.4} codes");
            assert!(max < 0.05);
        }
    }
}

/// 伝送路の雑音: 平均と標準偏差が指定どおり
#[test]
fn transmission_noise_statistics() {
    let Ok(gpu) = GpuContext::new() else { return };
    let mut chain = GpuMuseChain::new(&gpu, EncoderConfig::default(), DecoderConfig::default());
    let (bytes, q) = quantized(&picture(0, 0.0));
    let input = MuseInput::Rgb8 { data: &bytes, width: q.width as u32, height: q.height as u32 };
    chain.push(&gpu, input, Transmission::default());
    chain.push(&gpu, input, Transmission { gain: 1.0, noise: 2.0, channel_mhz: 0.0, seed: 7 });
    let clean = chain.enc.read_frame(&gpu);
    let noisy = chain.dec.read_signal(&gpu);
    let d: Vec<f64> = clean.data.iter().zip(&noisy.data).map(|(a, b)| (b - a) as f64).collect();
    let mean = d.iter().sum::<f64>() / d.len() as f64;
    let sd = (d.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / d.len() as f64).sqrt();
    eprintln!("noise mean {mean:.4}, sd {sd:.4}");
    assert!(mean.abs() < 0.02 && (sd - 2.0).abs() < 0.02);
}
