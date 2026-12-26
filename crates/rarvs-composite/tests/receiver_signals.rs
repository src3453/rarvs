//! 波形表示用に取り出す受像機の中の信号 (Y・C・Pb・Pr) のレベル

use rarvs_composite::TvStandard;
use rarvs_composite::component::ComponentOut;
use rarvs_composite::decoder::{Decoder, ReceiverSignals};
use rarvs_composite::encoder::{encode_field, encode_field_yc};
use rarvs_composite::frame::{Field, RgbaFrame, VideoFrame};
use rarvs_composite::params::{ChromaDemod, DecoderParams, EncoderParams};

const RGB: [f32; 3] = [0.6, 0.3, 0.2];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Input {
    Composite,
    SVideo,
    Component,
}

fn receive(standard: TvStandard, input: Input, dec: &DecoderParams) -> ReceiverSignals {
    let std = standard.spec();
    let (w, h) = std.image_size();
    let mut frame = VideoFrame::new(w, h);
    frame.data.chunks_exact_mut(3).for_each(|px| px.copy_from_slice(&RGB));
    let (mut field, mut decoder, mut out) = (Field::new(std), Decoder::new(std), RgbaFrame::new(w, h));
    let mut component = ComponentOut::default();
    assert!(decoder.signals().is_none());
    for index in 0..4 {
        field.set_index(index);
        field.set_separate(input != Input::Composite);
        if input == Input::Composite {
            encode_field(&frame, &mut field, &EncoderParams::default());
        } else {
            encode_field_yc(&frame, &mut field, &EncoderParams::default());
        }
        if input == Input::Component {
            component.process(&mut field);
        }
        decoder.decode_field(&field, dec, false, &mut out);
    }
    decoder.signals().unwrap()
}

#[test]
fn levels_match_the_picture() {
    let [r, g, b] = RGB;
    let y = 0.299 * r + 0.587 * g + 0.114 * b;
    for standard in [TvStandard::Ntsc, TvStandard::Pal] {
        let std = standard.spec();
        let ls = std.line_samples;
        for demod in [ChromaDemod::Iq, ChromaDemod::RyBy] {
            for input in [Input::Composite, Input::SVideo, Input::Component] {
                let dec = DecoderParams { chroma_demod: demod, ..Default::default() };
                let s = receive(standard, input, &dec);
                let what = format!("{standard:?} {input:?} {demod:?}");
                assert_eq!(s.y.len(), s.lines * ls, "{what}");
                assert_eq!(s.c.is_some(), input != Input::Component, "{what}");
                // 画面の中央のライン・中央の 64 サンプル (副搬送波 16 周期) の平均
                let at = (s.lines / 2) * ls + std.active_start + std.active_width / 2;
                let mean = |v: &[f32]| v[at..at + 64].iter().sum::<f32>() / 64.0;
                let span = std.ire.span();
                assert!((mean(&s.y) - std.ire.black - y * span).abs() < 1.5, "{what} Y {}", mean(&s.y));
                let (pb, pr) = (0.564 * (b - y) * span, 0.713 * (r - y) * span);
                assert!((mean(&s.pb) - pb).abs() < 1.5, "{what} Pb {} {pb}", mean(&s.pb));
                assert!((mean(&s.pr) - pr).abs() < 1.5, "{what} Pr {} {pr}", mean(&s.pr));
                // 同期は Y に、バーストは C にある
                let line = (s.lines / 2) * ls;
                assert!(s.y[line + 30] < 0.8 * std.ire.sync, "{what}");
                if let Some(c) = &s.c {
                    // 色の帯域フィルタで立ち上がりがなまるので、受像機と同じく後ろへ広めに見る
                    let gate = &c[line + std.burst_start..line + std.burst_end + 16];
                    let peak = gate.iter().fold(0f32, |m, v| m.max(v.abs()));
                    assert!((0.65..1.15).contains(&(peak / std.ire.burst)), "{what} バースト {peak}");
                }
            }
        }
    }
}
