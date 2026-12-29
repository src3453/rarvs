//! カラーキラー: 位相判定は雑音だけでは色を出さず、振幅判定は従来どおり閾値で決まる

use rarvs_composite::decoder::Decoder;
use rarvs_composite::encoder::encode_field;
use rarvs_composite::frame::{Field, RgbaFrame, VideoFrame};
use rarvs_composite::params::{ColorKillerMode, DecoderParams, EncoderParams};
use rarvs_composite::TvStandard;

const STANDARDS: [TvStandard; 2] = [TvStandard::Ntsc, TvStandard::Pal];

/// 再現できる白色雑音 (xorshift と Box-Muller 法)
struct Noise(u64);

impl Noise {
    fn uniform(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn normal(&mut self) -> f32 {
        let r = (-2.0 * (1.0 - self.uniform()).ln()).sqrt();
        (r * (std::f64::consts::TAU * self.uniform()).cos()) as f32
    }
}

fn red(standard: TvStandard) -> VideoFrame {
    let (w, h) = standard.spec().image_size();
    let mut frame = VideoFrame::new(w, h);
    for px in frame.data.chunks_exact_mut(3) {
        px.copy_from_slice(&[0.75, 0.0, 0.0]);
    }
    frame
}

/// 赤一色を通し、画面中央の R と B の差 (色が残っているか) を返す
fn redness(standard: TvStandard, burst_level_pct: f32, dec: &DecoderParams, fields: u64) -> i32 {
    let std = standard.spec();
    let (w, h) = std.image_size();
    let frame = red(standard);
    let enc = EncoderParams { burst_level_pct, ..Default::default() };
    let (mut field, mut decoder, mut out) = (Field::new(std), Decoder::new(std), RgbaFrame::new(w, h));
    for index in 0..fields {
        field.set_index(index);
        encode_field(&frame, &mut field, &enc);
        decoder.decode_field(&field, dec, false, &mut out);
    }
    let i = ((h / 2 + (fields as usize + 1) % 2) * w + w / 2) * 4;
    out.data[i] as i32 - out.data[i + 2] as i32
}

/// 雑音を足した信号で、色の付いた行の割合を返す
fn colored_rows(standard: TvStandard, burst_ire: f32, noise_ire: f32, mode: ColorKillerMode) -> f32 {
    let std = standard.spec();
    let (w, h) = std.image_size();
    let frame = red(standard);
    let enc = EncoderParams { burst_level_pct: burst_ire / std.ire.burst * 100.0, ..Default::default() };
    let dec = DecoderParams { color_killer_mode: mode, ..Default::default() };
    let (mut field, mut decoder, mut out) = (Field::new(std), Decoder::new(std), RgbaFrame::new(w, h));
    let mut noise = Noise(88172645463325252);
    for index in 0..8 {
        field.set_index(index);
        encode_field(&frame, &mut field, &enc);
        for l in 0..field.lines() {
            for v in field.line_mut(l) {
                *v += noise_ire * noise.normal();
            }
        }
        decoder.decode_field(&field, &dec, false, &mut out);
    }
    let rows = h / 4..h * 3 / 4;
    let colored = rows
        .clone()
        .filter(|y| {
            let row = &out.data[(y * w + w / 4) * 4..(y * w + w * 3 / 4) * 4];
            row.chunks_exact(4).any(|p| p[0].abs_diff(p[2]) > 3)
        })
        .count();
    colored as f32 / rows.len() as f32
}

fn amplitude(threshold: f32, killer: bool) -> DecoderParams {
    DecoderParams {
        color_killer: killer,
        color_killer_mode: ColorKillerMode::Amplitude,
        color_killer_threshold_ire: threshold,
        ..Default::default()
    }
}

#[test]
fn amplitude_threshold_decides_when_color_is_killed() {
    for standard in STANDARDS {
        // 50 % のバーストは約 10 IRE
        assert!(redness(standard, 50.0, &amplitude(3.0, true), 4) > 80);
        assert!(redness(standard, 50.0, &amplitude(8.0, true), 4) > 80);
        assert!(redness(standard, 50.0, &amplitude(13.0, true), 4).abs() < 8);
        // カラーキラーを切ると閾値は効かない
        assert!(redness(standard, 50.0, &amplitude(13.0, false), 4) > 80);
    }
}

/// 位相判定は最初のフィールドから色を出し、バーストがなければ消す。閾値 [IRE] は使わない
#[test]
fn phase_mode_follows_burst_presence() {
    let dec = DecoderParams { color_killer_threshold_ire: 30.0, ..Default::default() };
    for standard in STANDARDS {
        assert!(redness(standard, 100.0, &dec, 1) > 80);
        assert!(redness(standard, 100.0, &dec, 4) > 80);
        assert!(redness(standard, 0.0, &dec, 4).abs() < 8);
    }
}

/// 雑音だけでは色が出ず、雑音に埋もれかけたバーストでも色が残る
#[test]
fn phase_mode_is_not_fooled_by_noise() {
    for standard in STANDARDS {
        for noise in [3.0, 10.0, 20.0] {
            assert_eq!(colored_rows(standard, 0.0, noise, ColorKillerMode::Phase), 0.0);
        }
        assert_eq!(colored_rows(standard, 20.0, 20.0, ColorKillerMode::Phase), 1.0);
        assert_eq!(colored_rows(standard, 5.0, 10.0, ColorKillerMode::Phase), 1.0);
        // 振幅判定は雑音のピークで色が出る (従来の動作)
        assert!(colored_rows(standard, 0.0, 10.0, ColorKillerMode::Amplitude) > 0.9);
    }
}
