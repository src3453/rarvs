//! `rarvs_composite::rawout` の回帰テスト。パイプライン (rarvs-ntsc) と組み合わせて検証する。

use crate::{Params, Pipeline};
use rarvs_composite::pattern;
use rarvs_composite::rawout::{RawChannel, RawOptions, RawWriter, SampleFormat, UPSAMPLE_TAPS};
use rarvs_composite::timing::Standard;



fn clean_params() -> Params {
    let mut p = Params::default();
    p.tape.enabled = false;
    p.rf.enabled = false;
    p.capture.enabled = false;
    p.camera.enabled = false;
    p.encoder.enabled = true;
    p
}

fn render(fields: usize, opts: impl Fn(&'static Standard) -> RawOptions) -> (Vec<u8>, &'static Standard, RawOptions) {
    let params = clean_params();
    let std = params.tv();
    let input = pattern::color_bars(std);
    let mut pipe = Pipeline::new(params);
    let o = opts(std);
    let mut w = RawWriter::new(Vec::new(), std, o, RawChannel::Composite);
    for _ in 0..fields {
        pipe.process_field(&input);
        w.write_field(pipe.composite()).unwrap();
    }
    (w.into_inner(), std, o)
}

fn decode_s16(b: &[u8], o: &RawOptions) -> Vec<f32> {
    b.chunks_exact(2)
        .map(|c| {
            let s = i16::from_le_bytes([c[0], c[1]]) as f32 + 32768.0;
            o.ire_lo + s / 65535.0 * (o.ire_hi - o.ire_lo)
        })
        .collect()
}

/// 4 フィールド (2 フレーム) をつなげると 1050 ライン ちょうどになり、全ラインの先頭に同期パルスがある
#[test]
fn stream_is_continuous_with_sync_every_line() {
    let (b, std, o) = render(4, |s| RawOptions::new(s, SampleFormat::S16Le, 1));
    let v = decode_s16(&b, &o);
    let ls = std.line_samples;
    assert_eq!(v.len(), 2 * std.frame_total_lines * ls);
    for (k, line) in v.chunks_exact(ls).enumerate() {
        // ライン先頭 (水平同期・等化パルス・幅広パルスはどれもここで下がっている)
        assert!((line[8] - std.ire.sync).abs() < 2.0, "line {k}: {}", line[8]);
    }
}

/// アップサンプルしても直流のレベル (sync 先端) と長さが保たれる
#[test]
fn upsample_keeps_levels() {
    let (b, std, o) = render(2, |s| RawOptions::new(s, SampleFormat::S16Le, 4));
    let v = decode_s16(&b, &o);
    let ls = std.line_samples * 4;
    assert_eq!(v.len(), std.frame_total_lines * ls);
    let lat = 4 * (UPSAMPLE_TAPS / 2 - 1);
    for k in 1..std.frame_total_lines - 1 {
        let x = v[k * ls + lat + 8 * 4];
        assert!((x - std.ire.sync).abs() < 2.0, "line {k}: {x}");
    }
}

#[test]
fn u8_and_s8_mapping() {
    let (u, std, o) = render(1, |s| RawOptions::new(s, SampleFormat::U8, 1));
    let (s, _, _) = render(1, |s| RawOptions::new(s, SampleFormat::S8, 1));
    assert_eq!(u.len(), s.len());
    assert!(u.iter().zip(&s).all(|(&u, &s)| (s as i8) as i16 == u as i16 - 128));
    let expect = ((std.ire.sync - o.ire_lo) / (o.ire_hi - o.ire_lo) * 255.0).round() as i32;
    assert!((u[8] as i32 - expect).abs() <= 2, "{} vs {expect}", u[8]);
}

#[test]
fn full_scale_volts_gives_1vpp() {
    let std = Params::default().tv();
    let o = RawOptions::new(std, SampleFormat::U8, 1).with_full_scale_volts(std, 1.4);
    let span = (std.ire.white - std.ire.sync) / (o.ire_hi - o.ire_lo) * 1.4;
    assert!((span - 1.0).abs() < 1e-4);
    assert!(!o.clips_white(std));
    assert!(RawOptions::new(std, SampleFormat::U8, 1).with_full_scale_volts(std, 0.7).clips_white(std));
}
