//! カラーキラーの検出閾値: バースト振幅が閾値より小さいときだけ色が消える

use rarvs_composite::decoder::Decoder;
use rarvs_composite::encoder::encode_field;
use rarvs_composite::frame::{Field, RgbaFrame, VideoFrame};
use rarvs_composite::params::{DecoderParams, EncoderParams};
use rarvs_composite::TvStandard;

/// 赤一色を通し、画面中央の R と B の差 (色が残っているか) を返す
fn redness(standard: TvStandard, burst_level_pct: f32, killer: bool, threshold: f32) -> i32 {
    let std = standard.spec();
    let (w, h) = std.image_size();
    let mut frame = VideoFrame::new(w, h);
    for px in frame.data.chunks_exact_mut(3) {
        px.copy_from_slice(&[0.75, 0.0, 0.0]);
    }
    let enc = EncoderParams { burst_level_pct, ..Default::default() };
    let dec = DecoderParams { color_killer: killer, color_killer_threshold_ire: threshold, ..Default::default() };
    let (mut field, mut decoder, mut out) = (Field::new(std), Decoder::new(std), RgbaFrame::new(w, h));
    for index in 0..4 {
        field.set_index(index);
        encode_field(&frame, &mut field, &enc);
        decoder.decode_field(&field, &dec, false, &mut out);
    }
    let i = (h / 2 * w + w / 2) * 4;
    out.data[i] as i32 - out.data[i + 2] as i32
}

#[test]
fn threshold_decides_when_color_is_killed() {
    for standard in [TvStandard::Ntsc, TvStandard::Pal] {
        // 50 % のバーストは約 10 IRE
        assert!(redness(standard, 50.0, true, 3.0) > 80);
        assert!(redness(standard, 50.0, true, 8.0) > 80);
        assert!(redness(standard, 50.0, true, 13.0).abs() < 8);
        // カラーキラーを切ると閾値は効かない
        assert!(redness(standard, 50.0, false, 13.0) > 80);
    }
}

/// 設定のない古いプリセットは従来の 3 IRE で動く
#[test]
fn default_threshold_is_unchanged() {
    assert_eq!(DecoderParams::default().color_killer_threshold_ire, 3.0);
}
