//! Phase 1: 伝送路劣化なしの静止画往復。

use rarvs_muse::decoder::{find_frame_start, Decoder, DecoderConfig};
use rarvs_muse::encoder::{Encoder, EncoderConfig};
use rarvs_muse::format::{CLOCKS_PER_LINE, LINES_PER_FRAME};
use rarvs_muse::signal::{MuseFrame, Picture, U16Format};

fn test_picture() -> Picture {
    Picture::from_fn(|x, y| {
        let u = x as f32 / 1121.0;
        let v = y as f32 / 1031.0;
        // なだらかな色の傾斜 + 輝度の細かい正弦波（帯域内）
        let detail = 0.08 * ((x as f32) * 0.35).sin() * ((y as f32) * 0.2).cos();
        [
            (0.2 + 0.6 * u + detail).clamp(0.0, 1.0),
            (0.3 + 0.5 * v + detail).clamp(0.0, 1.0),
            (0.7 - 0.4 * u * v + detail).clamp(0.0, 1.0),
        ]
    })
}

/// 画像の端（補間フィルタの裾）を除いた PSNR [dB]。
fn psnr(a: &Picture, b: &Picture, margin: usize) -> f64 {
    let mut se = 0.0f64;
    let mut n = 0usize;
    for y in margin..a.height - margin {
        for x in margin..a.width - margin {
            for c in 0..3 {
                let d = (a.at(x, y)[c] - b.at(x, y)[c]) as f64;
                se += d * d;
                n += 1;
            }
        }
    }
    10.0 * (1.0 / (se / n as f64)).log10()
}

fn round_trip(enc_cfg: EncoderConfig, dec_cfg: DecoderConfig, pic: &Picture) -> (Picture, Decoder) {
    let mut enc = Encoder::new(enc_cfg);
    let mut dec = Decoder::new(dec_cfg);
    let mut out = None;
    for _ in 0..3 {
        out = dec.decode(&enc.encode(pic)).or(out);
    }
    (out.expect("decoded picture"), dec)
}

#[test]
fn still_picture_round_trip_with_emphasis() {
    let pic = test_picture();
    let (out, dec) = round_trip(EncoderConfig::default(), DecoderConfig::default(), &pic);
    let p = psnr(&pic, &out, 16);
    assert!(p > 35.0, "PSNR {p:.1} dB");
    let info = dec.last_info().unwrap();
    assert!((info.levels.0 - 1.0).abs() < 1e-3 && info.levels.1.abs() < 0.2, "levels {:?}", info.levels);
    assert!(!info.first_field_phase_inferred);
    assert_eq!(info.control[0].corrected + info.control[0].uncorrectable, 0);
}

#[test]
fn still_picture_round_trip_without_emphasis() {
    let pic = test_picture();
    let enc = EncoderConfig { emphasis: false, ..Default::default() };
    let dec = DecoderConfig { emphasis: false, ..Default::default() };
    let (out, _) = round_trip(enc, dec, &pic);
    let p = psnr(&pic, &out, 16);
    assert!(p > 35.0, "PSNR {p:.1} dB");
}

/// 制御信号の位相ビットが、エンコーダの系列どおり 1 フィールド遅れで適用される。
#[test]
fn phases_follow_encoder_sequence() {
    let pic = Picture::filled(1122, 1032, [0.5; 3]);
    let mut enc = Encoder::new(EncoderConfig::default());
    let mut dec = Decoder::new(DecoderConfig::default());
    for f in 0..4u64 {
        let expected = [enc.phases(2 * f), enc.phases(2 * f + 1)];
        dec.decode(&enc.encode(&pic));
        assert_eq!(dec.last_info().unwrap().phases, expected, "frame {f}");
    }
}

/// 静止部では 12.15 MHz を超える輝度も 4 フィールドで再構成できる（フィールド内だけでは折り返す帯域）。
#[test]
fn still_luminance_above_12_mhz_is_resolved() {
    // 48.6 MHz 格子で 0.36 サイクル/標本 ≈ 17.5 MHz
    let f = 0.36f32;
    let pic = Picture::from_fn(|x, _| {
        let v = 0.5 + 0.2 * (2.0 * std::f32::consts::PI * f * x as f32).sin();
        [v; 3]
    });
    let (out, _) = round_trip(EncoderConfig::default(), DecoderConfig::default(), &pic);
    // 中央の行で、元の正弦波との相関から振幅を測る
    let y = 516;
    let (mut s, mut c) = (0.0f32, 0.0f32);
    for x in 100..1000 {
        let ph = 2.0 * std::f32::consts::PI * f * x as f32;
        s += (out.at(x, y)[1] - 0.5) * ph.sin();
        c += (out.at(x, y)[1] - 0.5) * ph.cos();
    }
    let amp = 2.0 * (s * s + c * c).sqrt() / 900.0;
    assert!(amp > 0.15, "amplitude {amp} (input 0.2)");
}

#[test]
fn frame_start_is_found_in_shifted_stream() {
    let pic = test_picture();
    let mut enc = Encoder::new(EncoderConfig::default());
    let mut stream = vec![128.0f32; 123_457];
    for _ in 0..2 {
        stream.extend_from_slice(&enc.encode(&pic).data);
    }
    // 先頭の詰め物の分だけずれた位置がフレームの先頭
    let found = find_frame_start(&stream).unwrap();
    let frame = CLOCKS_PER_LINE as usize * LINES_PER_FRAME as usize;
    assert_eq!(found % frame, 123_457 % frame);
}

#[test]
fn u16_file_format_round_trips() {
    let pic = test_picture();
    let frame = Encoder::new(EncoderConfig::default()).encode(&pic);
    let fmt = U16Format::default();
    let mut buf = Vec::new();
    fmt.write_frame(&frame, &mut buf).unwrap();
    let back: MuseFrame = fmt.read_frame(&mut buf.as_slice()).unwrap().unwrap();
    for (a, b) in frame.data.iter().zip(&back.data) {
        assert!((a - b).abs() <= 0.125 + 1e-4);
    }
}

/// C 区間が灰色で平らだと、ヘッダの右端と C の組み合わせもヘッダに似る。それに引っかからない。
#[test]
fn frame_start_is_not_confused_by_flat_chroma() {
    let pic = Picture::filled(1122, 1032, [0.5; 3]);
    let mut enc = Encoder::new(EncoderConfig::default());
    let mut stream = Vec::new();
    for _ in 0..3 {
        stream.extend_from_slice(&enc.encode(&pic).data);
    }
    assert_eq!(find_frame_start(&stream), Some(0));
}
