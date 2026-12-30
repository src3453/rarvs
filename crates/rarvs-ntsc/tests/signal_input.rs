//! 取り込んだ信号を入力にした経路

use rarvs_composite::encoder::encode_field_yc;
use rarvs_composite::frame::{Field, RgbaFrame, VideoFrame};
use rarvs_composite::params::EncoderParams;
use rarvs_ntsc::params::Connection;
use rarvs_ntsc::timing::TvStandard;
use rarvs_ntsc::{Params, Pipeline};

const RGB: [f32; 3] = [0.7, 0.3, 0.2];

/// 一色の Y/C 信号。`shift` フレームぶん、副搬送波の並びをずらす
fn signals(std: TvStandard, count: u64, shift: u64, separate: bool) -> Vec<Field> {
    let s = std.spec();
    let (w, h) = s.image_size();
    let mut frame = VideoFrame::new(w, h);
    frame.data.chunks_exact_mut(3).for_each(|px| px.copy_from_slice(&RGB));
    (0..count)
        .map(|i| {
            let mut f = Field::new(s);
            f.set_index(i + 2 * shift);
            f.set_separate(true);
            encode_field_yc(&frame, &mut f, &EncoderParams::default());
            if !separate {
                f.data.iter_mut().zip(&f.chroma).for_each(|(y, c)| *y += c);
                f.set_separate(false);
            }
            f
        })
        .collect()
}

fn center(out: &RgbaFrame) -> [f32; 3] {
    let mut sum = [0.0; 3];
    let (x0, y0) = (out.width / 2, out.height / 2);
    for y in y0..y0 + 32 {
        for x in x0..x0 + 64 {
            (0..3).for_each(|c| sum[c] += out.data[(y * out.width + x) * 4 + c] as f32 / (32.0 * 64.0 * 255.0));
        }
    }
    sum
}

#[test]
fn captured_signal_reaches_the_screen_on_every_connection() {
    for std in [TvStandard::Ntsc, TvStandard::Pal] {
        for separate in [false, true] {
            for connection in [Connection::Composite, Connection::SVideo, Connection::Component, Connection::Direct] {
                for tape in [false, true] {
                    for shift in [0, 1] {
                        let mut base = Params::default();
                        // どれも、信号を入力にするときは使わない
                        (base.camera.enabled, base.ld.enabled, base.encoder.enabled) = (true, true, false);
                        base.tape.enabled = true;
                        base.output.connection = connection;
                        let p = base.for_signal(std, tape);
                        assert!(!p.camera.enabled && !p.ld.enabled && p.tape.enabled == tape);
                        let mut pipeline = Pipeline::new(p);
                        for f in signals(std, 24, shift, separate) {
                            pipeline.process_signal(&f);
                        }
                        let got = center(pipeline.output());
                        let limit = if tape { 0.12 } else { 0.03 };
                        assert!(
                            got.iter().zip(RGB).all(|(a, b)| (a - b).abs() < limit),
                            "{std:?} separate {separate} {connection:?} tape {tape} shift {shift}: {got:?}"
                        );
                    }
                }
            }
        }
    }
}
