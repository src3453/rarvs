//! ベータカムをパイプライン全体 (記録 → 再生 → 接続 → 受像機) に通す。

use rarvs_ntsc::params::{Connection, TapeFormat, TvStandard};
use rarvs_ntsc::{Params, Pipeline, RgbFrame};

fn params(standard: TvStandard, sp: bool, connection: Connection) -> Params {
    let mut p = Params { standard, ..Params::default() };
    p.encoder.luma_bw_mhz = if standard == TvStandard::Pal { 5.0 } else { 4.2 };
    let t = &mut p.tape;
    t.format = if sp { TapeFormat::BetacamSp } else { TapeFormat::Betacam };
    [t.fm_sync_mhz, t.fm_white_mhz] = if sp { [6.8, 8.8] } else { [4.4, 6.4] };
    (t.luma_bw_mhz, t.chroma_bw_khz) = if sp { (5.5, 2000.0) } else { (4.1, 1500.0) };
    (t.fm_channel_mhz, t.fm_noise) = if sp { (14.0, 0.0045) } else { (10.5, 0.0075) };
    t.writing_speed_mps = if standard == TvStandard::Pal { 5.75 } else { 6.9 };
    (t.dropout_rate, t.crease_rate, t.head_clog_rate) = (0.0, 0.0, 0.0);
    (p.betacam.c_fm_low_mhz, p.betacam.c_fm_high_mhz) = if sp { (5.6, 7.3) } else { (4.0, 5.7) };
    p.output.connection = connection;
    p
}

fn bars(w: usize, h: usize) -> RgbFrame {
    let mut f = RgbFrame::new(w, h);
    for (i, px) in f.data.chunks_exact_mut(3).enumerate() {
        let k = 7 - (i % w) * 8 / w;
        px.copy_from_slice(&[(k >> 1) & 1, (k >> 2) & 1, k & 1].map(|v| 191 * v as u8));
    }
    f
}

fn run(p: Params, input: impl Fn(usize, usize) -> RgbFrame, fields: usize) -> (Vec<u8>, usize, usize) {
    let mut pipe = Pipeline::new(p);
    let (w, h) = pipe.input_size();
    let img = input(w, h);
    for _ in 0..fields {
        pipe.process_field(&img);
    }
    (pipe.output().data.clone(), w, h)
}

/// バーの中央の平均の色
fn bar_colors(out: &[u8], w: usize, h: usize) -> Vec<[f32; 3]> {
    (0..8)
        .map(|k| {
            let cx = (2 * k + 1) * w / 16;
            let mut sum = [0f32; 3];
            let mut n = 0.0;
            for y in h / 4..h * 3 / 4 {
                for x in cx - 8..cx + 8 {
                    (0..3).for_each(|c| sum[c] += out[(y * w + x) * 4 + c] as f32);
                    n += 1.0;
                }
            }
            sum.map(|v| v / n)
        })
        .collect()
}

/// テープを通さないときと、どの接続でも同じ色になる
#[test]
fn colors_survive_every_connection() {
    for standard in [TvStandard::Ntsc, TvStandard::Pal] {
        for connection in [Connection::Composite, Connection::SVideo, Connection::Component, Connection::Direct] {
            for sp in [false, true] {
                let p = params(standard, sp, connection);
                let mut clean = p.clone();
                clean.tape.enabled = false;
                // テープなしは常にコンポジット。ダイレクトは入力そのもの
                clean.encoder.enabled = connection != Connection::Direct;
                let (a, w, h) = run(clean, bars, 6);
                let (b, ..) = run(p, bars, 6);
                let (a, b) = (bar_colors(&a, w, h), bar_colors(&b, w, h));
                let worst = a.iter().zip(&b).flat_map(|(a, b)| (0..3).map(move |c| (a[c] - b[c]).abs())).fold(0.0, f32::max);
                println!("{standard:?} {connection:?} sp={sp}: {worst:.1}");
                assert!(worst < 8.0, "{standard:?} {connection:?} sp={sp}: {worst}\n{a:.0?}\n{b:.0?}");
            }
        }
    }
}

/// 色の細かい縦縞がコンポーネントでは残り、コンポジットでは消える
#[test]
fn component_keeps_the_chroma_bandwidth() {
    let stripes = |w: usize, h: usize| {
        let mut f = RgbFrame::new(w, h);
        for (i, px) in f.data.chunks_exact_mut(3).enumerate() {
            // 1.4 MHz: 輝度は一定で R-Y だけが変わる
            let v = 45.0 * (std::f32::consts::TAU * 1.4 * (i % w) as f32 / 14.318).sin();
            px.copy_from_slice(&[128.0 + v, 128.0 - v * 0.299 / 0.587, 128.0].map(|v| v as u8));
        }
        f
    };
    let swing = |c: Connection| {
        let (out, w, h) = run(params(TvStandard::Ntsc, true, c), stripes, 6);
        let row = &out[(h / 2 * w) * 4..][..w * 4];
        let v: Vec<f32> = row.chunks_exact(4).skip(60).take(w - 120).map(|p| p[0] as f32 - p[1] as f32).collect();
        let m = v.iter().sum::<f32>() / v.len() as f32;
        (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len() as f32).sqrt()
    };
    let (component, composite) = (swing(Connection::Component), swing(Connection::Composite));
    println!("component {component} composite {composite}");
    // 入力の振れは 45 × (1 + 0.299/0.587) / √2 = 48
    assert!(component > 36.0, "{component}");
    assert!(composite < 0.75 * component, "{composite} {component}");
}

fn noise(out: &[u8], w: usize, h: usize, rows: std::ops::Range<usize>) -> f32 {
    assert!(rows.end <= h);
    let v: Vec<f32> = out[rows.start * w * 4..rows.end * w * 4].chunks_exact(4).map(|p| p[1] as f32).collect();
    let m = v.iter().sum::<f32>() / v.len() as f32;
    (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len() as f32).sqrt()
}

fn gray(w: usize, h: usize) -> RgbFrame {
    let mut f = RgbFrame::new(w, h);
    f.data.fill(128);
    f
}

/// ダビングを重ねるほど雑音が増える (同じ設定なら同じ結果)。磁性体のモデルを変えても破綻しない
#[test]
fn dubbing_adds_noise() {
    let level = |dubs: u32, edit: fn(&mut Params)| {
        let mut p = params(TvStandard::Ntsc, true, Connection::Direct);
        p.dubs = dubs;
        edit(&mut p);
        let (out, w, h) = run(p, gray, 2);
        noise(&out, w, h, h / 4..h * 3 / 4)
    };
    let (a, b, c) = (level(0, |_| {}), level(0, |_| {}), level(4, |_| {}));
    println!("{a} {c}");
    assert_eq!(a, b);
    // 独立な雑音が 5 世代ぶん: √5 倍
    assert!((1.7..3.2).contains(&(c / a)), "{a} {c}");
    use rarvs_ntsc::params::MagneticModel;
    for (i, edit) in [(|p| p.tape.magnetic_model = MagneticModel::Linear) as fn(&mut Params), |p| p.tape.magnetic_model = MagneticModel::JilesAtherton].into_iter().enumerate() {
        let n = level(0, edit);
        println!("model {i}: {n}");
        assert!((0.5..2.0).contains(&(n / a)), "model {i}: {n} vs {a}");
    }
}

/// トラッキングのずれは最後のデッキの RF を落とし、外れた側に雑音を出す
#[test]
fn tracking_shift_adds_noise_at_one_edge() {
    let mut pipe = Pipeline::new(params(TvStandard::Ntsc, true, Connection::Component));
    let (w, h) = pipe.input_size();
    let lines = pipe.standard().raster_lines;
    pipe.set_tracking((0..lines).map(|l| if l > lines / 2 { 0.02 } else { 1.0 }).collect());
    let img = gray(w, h);
    for _ in 0..4 {
        pipe.process_field(&img);
    }
    let out = &pipe.output().data;
    let (top, bottom) = (noise(out, w, h, h / 10..h / 3), noise(out, w, h, h * 7 / 10..h * 9 / 10));
    assert!(bottom > 5.0 * top, "{top} {bottom}");
}

/// 停止中の画面・YIQ のテスト信号・VITC のタイムコードも通る
#[test]
fn other_inputs_work() {
    for connection in [Connection::Composite, Connection::Component, Connection::Direct] {
        let mut p = params(TvStandard::Ntsc, true, connection);
        p.decoder.saturation = 1.0;
        let mut pipe = Pipeline::new(p);
        let (w, h) = pipe.input_size();
        let yiq = rarvs_composite::frame::YiqFrame { width: w, height: h, data: vec![[0.6, 0.0, 0.0]; w * h] };
        for _ in 0..4 {
            pipe.process_field_yiq(&yiq);
        }
        let at = |pipe: &Pipeline| pipe.output().data[(h / 2 * w + w / 2) * 4..][..3].to_vec();
        assert!(at(&pipe).iter().all(|v| (135..172).contains(v)), "{connection:?} yiq {:?}", at(&pipe));
        for _ in 0..4 {
            pipe.process_standby([16, 24, 192]);
        }
        let c = at(&pipe);
        assert!(c[2] > 120 && c[0] < 90 && c[1] < 90, "{connection:?} standby {c:?}");
    }
}
