//! テープを通さないときの受像機への接続と、AV ケーブルのノイズ。

use rarvs_ntsc::params::{Connection, RfPlacement, TapeFormat, TvStandard};
use rarvs_ntsc::{Params, Pipeline, RgbFrame, YiqFrame};

const ALL: [Connection; 4] = [Connection::Composite, Connection::SVideo, Connection::Component, Connection::Direct];

fn params(connection: Connection) -> Params {
    let mut p = Params::default();
    p.tape.enabled = false;
    p.output.connection = connection;
    p
}

fn run(p: Params, input: impl Fn(usize, usize) -> [u8; 3]) -> (Vec<u8>, usize, usize) {
    let mut pipe = Pipeline::new(p);
    let (w, h) = pipe.input_size();
    let mut img = RgbFrame::new(w, h);
    img.data.chunks_exact_mut(3).enumerate().for_each(|(i, px)| px.copy_from_slice(&input(i % w, i / w)));
    for _ in 0..8 {
        pipe.process_field(&img);
    }
    (pipe.output().data.clone(), w, h)
}

fn mean(out: &(Vec<u8>, usize, usize), xs: std::ops::Range<usize>) -> [f32; 3] {
    let (d, w, h) = out;
    let mut s = [0f32; 3];
    let rows = h / 3..2 * h / 3;
    let n = (rows.len() * xs.len()) as f32;
    for y in rows {
        for x in xs.clone() {
            for c in 0..3 {
                s[c] += d[(y * w + x) * 4 + c] as f32 / n;
            }
        }
    }
    s
}

/// 中央の領域の G の標準偏差
fn spread(out: &(Vec<u8>, usize, usize)) -> f32 {
    let (d, w, h) = out;
    let v: Vec<f32> = (h / 4..3 * h / 4).flat_map(|y| (w / 4..3 * w / 4).map(move |x| d[(y * w + x) * 4 + 1] as f32)).collect();
    let m = v.iter().sum::<f32>() / v.len() as f32;
    (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len() as f32).sqrt()
}

#[test]
fn colors_survive_every_connection_without_a_tape() {
    for standard in [TvStandard::Ntsc, TvStandard::Pal] {
        for c in ALL {
            for color in [[170, 110, 70], [60, 90, 180]] {
                let mut p = params(c);
                p.standard = standard;
                let out = run(p, |_, _| color);
                let m = mean(&out, out.1 / 4..3 * out.1 / 4);
                assert!(m.iter().zip(color).all(|(a, b)| (a - b as f32).abs() < 8.0), "{standard:?} {c:?} {color:?} → {m:?}");
            }
        }
    }
}

/// 細かい白黒の縦縞は、コンポジットでは色に化け (クロスカラー)、Y/C を分けて送れば化けない
#[test]
fn separate_wires_avoid_cross_color() {
    let chroma = |c| {
        // 4fsc の標本 4 つで 1 周期 = 副搬送波の周波数の縞
        let (d, w, h) = run(params(c), |x, _| if x % 4 < 2 { [200; 3] } else { [60; 3] });
        let px = |y: usize, x: usize| &d[(y * w + x) * 4..][..3];
        let mut s = 0f32;
        for y in h / 3..2 * h / 3 {
            for x in w / 4..3 * w / 4 {
                s += (px(y, x)[0] as f32 - px(y, x)[2] as f32).abs();
            }
        }
        s / ((2 * h / 3 - h / 3) * (3 * w / 4 - w / 4)) as f32
    };
    let v = ALL.map(chroma);
    assert!(v[0] > 20.0 && v[1..].iter().all(|x| *x < 3.0), "{v:?}");
}

/// コンポーネントは色差をコンポジットの帯域まで狭めないので、色の境目が S 映像より鋭い
#[test]
fn component_keeps_wide_chroma() {
    let width = |c| {
        let out = run(params(c), |x, _| if x < 380 { [60, 90, 180] } else { [190, 80, 40] });
        let at = |x: usize| {
            let m = mean(&out, x..x + 1);
            m[0] - m[2]
        };
        let (a, b) = (at(200), at(560));
        (300..460).filter(|&x| ((at(x) - a) / (b - a) - 0.5).abs() < 0.4).count()
    };
    let (s, c) = (width(Connection::SVideo), width(Connection::Component));
    assert!(c * 2 <= s, "s-video {s} component {c}");
}

#[test]
fn test_signals_and_standby_reach_every_connection() {
    for c in ALL {
        let mut pipe = Pipeline::new(params(c));
        let (w, h) = pipe.input_size();
        for _ in 0..6 {
            pipe.process_field_yiq(&YiqFrame { width: w, height: h, data: vec![[0.6, 0.0, 0.0]; w * h] });
        }
        let at = (h / 2 * w + w / 2) * 4;
        assert!(pipe.output().data[at..at + 3].iter().all(|v| (135..172).contains(v)), "{c:?}");
        for _ in 0..6 {
            pipe.process_standby([16, 24, 192]);
        }
        let px = &pipe.output().data[at..at + 3];
        assert!(px[2] > 120 && px[0] < 90 && px[1] < 90, "{c:?} {px:?}");
    }
}

#[test]
fn the_tuner_and_type_c_are_composite() {
    let mut p = params(Connection::Component);
    assert_eq!((p.connection(), p.av_cable()), (Connection::Component, true));
    p.rf.enabled = true;
    for placement in [RfPlacement::BeforeTape, RfPlacement::AfterTape, RfPlacement::Both] {
        p.rf.placement = placement;
        assert_eq!((p.connection(), p.av_cable()), (Connection::Composite, false));
    }
    p.tape.enabled = true;
    p.rf.placement = RfPlacement::BeforeTape;
    assert_eq!((p.connection(), p.av_cable()), (Connection::Component, true));
    p.tape.format = TapeFormat::TypeC;
    assert_eq!((p.connection(), p.av_cable()), (Connection::Composite, true));
}

/// ノイズはアナログの接続のどれにも乗り、ダイレクトと RF 接続には乗らない。テープの有無によらない
#[test]
fn noise_enters_analog_cables_only() {
    let gray = |_: usize, _: usize| [128u8; 3];
    for c in ALL {
        for tape in [false, true] {
            let mut p = params(c);
            p.tape.enabled = tape;
            let clean = run(p.clone(), gray);
            p.cable.enabled = true;
            (p.cable.noise_ire, p.cable.impulse_ire) = (6.0, 40.0);
            let noisy = run(p.clone(), gray);
            if c == Connection::Direct {
                assert_eq!(clean.0, noisy.0, "tape={tape}");
            } else {
                assert!(spread(&noisy) > spread(&clean) + 5.0, "{c:?} tape={tape}: {} {}", spread(&clean), spread(&noisy));
            }
            p.rf.enabled = true;
            p.rf.placement = RfPlacement::AfterTape;
            let rf = run(p.clone(), gray);
            p.cable.enabled = false;
            assert_eq!(rf.0, run(p, gray).0, "rf {c:?} tape={tape}");
        }
    }
}
