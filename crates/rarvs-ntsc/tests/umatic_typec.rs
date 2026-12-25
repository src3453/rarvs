//! U マチックと 1 インチ Type C をパイプライン全体 (記録 → 再生 → 受像機) に通す。
//! 設定の元は `src/lib/params.ts` の formatSpecs。

use rarvs_ntsc::params::{Connection, LumaModel, TapeFormat, TvStandard};
use rarvs_ntsc::{Params, Pipeline, RgbFrame};

fn params(standard: TvStandard, format: TapeFormat) -> Params {
    let pal = standard == TvStandard::Pal;
    let mut p = Params { standard, ..Params::default() };
    p.encoder.luma_bw_mhz = if pal { 5.0 } else { 4.2 };
    let t = &mut p.tape;
    (t.format, t.luma_model) = (format, LumaModel::Fm);
    (t.dropout_rate, t.crease_rate, t.head_clog_rate) = (0.0, 0.0, 0.0);
    match format {
        TapeFormat::Umatic => {
            [t.fm_sync_mhz, t.fm_white_mhz] = [3.8, 5.4];
            t.color_under_khz = if pal { 686.0 } else { 688.0 };
            (t.luma_bw_mhz, t.fm_channel_mhz, t.fm_noise) = (3.1, 8.0, 0.01);
        }
        TapeFormat::UmaticSp => {
            [t.fm_sync_mhz, t.fm_white_mhz] = if pal { [5.6, 7.2] } else { [5.4, 7.0] };
            t.color_under_khz = if pal { 984.0 } else { 688.0 };
            (t.luma_bw_mhz, t.fm_channel_mhz, t.fm_noise) = (4.1, 11.0, 0.009);
            t.rf_saturation = 3.0;
        }
        _ => {
            [t.fm_sync_mhz, t.fm_white_mhz] = if pal { [7.16, 8.9] } else { [7.06, 10.0] };
            (t.luma_bw_mhz, t.fm_channel_mhz, t.fm_noise) = (5.5, 16.0, 0.007);
            (t.emphasis_db, t.emphasis_mhz, t.white_clip_ire) = (8.0, 0.42, 250.0);
        }
    }
    if format != TapeFormat::TypeC {
        (t.chroma_noise_ire, t.chroma_phase_noise_deg) = (0.4, 1.0);
    }
    t.writing_speed_mps = match (format == TapeFormat::TypeC, pal) {
        (true, false) => 25.59,
        (true, true) => 21.39,
        (false, false) => 10.26,
        (false, true) => 8.54,
    };
    p
}

const FORMATS: [TapeFormat; 3] = [TapeFormat::Umatic, TapeFormat::UmaticSp, TapeFormat::TypeC];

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

fn bar_colors(out: &[u8], w: usize, h: usize) -> Vec<[f32; 3]> {
    (0..8)
        .map(|k| {
            let cx = (2 * k + 1) * w / 16;
            let mut sum = [0f32; 3];
            for y in h / 4..h * 3 / 4 {
                for x in cx - 8..cx + 8 {
                    (0..3).for_each(|c| sum[c] += out[(y * w + x) * 4 + c] as f32);
                }
            }
            sum.map(|v| v / (16 * (h * 3 / 4 - h / 4)) as f32)
        })
        .collect()
}

/// どの方式・フォーマットでもカラーバーの色が保たれる
#[test]
fn colors_survive() {
    for standard in [TvStandard::Ntsc, TvStandard::Pal] {
        for format in FORMATS {
            let p = params(standard, format);
            let mut clean = p.clone();
            clean.tape.enabled = false;
            let (a, w, h) = run(clean, bars, 6);
            let (b, ..) = run(p, bars, 6);
            let (a, b) = (bar_colors(&a, w, h), bar_colors(&b, w, h));
            let worst = a.iter().zip(&b).flat_map(|(a, b)| (0..3).map(move |c| (a[c] - b[c]).abs())).fold(0.0, f32::max);
            println!("{standard:?} {format:?}: {worst:.1}");
            // 低域変換では、家庭用と同じく飽和した色が 1 割ほど薄くなる (磁気飽和)
            let limit = if format == TapeFormat::TypeC { 8.0 } else { 26.0 };
            assert!(worst < limit, "{standard:?} {format:?}: {worst}\n{a:.0?}\n{b:.0?}");
        }
    }
}

fn gray(w: usize, h: usize) -> RgbFrame {
    let mut f = RgbFrame::new(w, h);
    f.data.fill(128);
    f
}

/// 画面の中央の緑の (ばらつき)
fn noise(out: &[u8], w: usize, h: usize, rows: std::ops::Range<usize>) -> f32 {
    let v: Vec<f32> =
        rows.flat_map(|y| (w / 8..w * 7 / 8).map(move |x| out[(y * w + x) * 4 + 1] as f32)).collect();
    let _ = h;
    let m = v.iter().sum::<f32>() / v.len() as f32;
    (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len() as f32).sqrt()
}

/// コンポジットのまま直接記録する Type C は、U マチックより細部が残り雑音も少ない
#[test]
fn quality_order() {
    // 輝度の縦縞 (3.0 MHz は色と混ざらない) の振幅
    let stripes = |mhz: f32| {
        move |w: usize, h: usize| {
            let mut f = RgbFrame::new(w, h);
            for (i, px) in f.data.chunks_exact_mut(3).enumerate() {
                px.fill((128.0 + 50.0 * (std::f32::consts::TAU * mhz * (i % w) as f32 / 14.318).sin()) as u8);
            }
            f
        }
    };
    let mut detail = Vec::new();
    let mut grain = Vec::new();
    for format in FORMATS {
        // 受像機の Y/C 分離が細部を落とすので、U マチックは S 映像で比べる (Type C は常にコンポジット)
        let mut p = params(TvStandard::Ntsc, format);
        p.output.connection = Connection::SVideo;
        let (out, w, h) = run(p, stripes(2.9), 4);
        detail.push(noise(&out, w, h, h / 4..h * 3 / 4));
        let (out, w, h) = run(params(TvStandard::Ntsc, format), gray, 4);
        grain.push(noise(&out, w, h, h / 4..h * 3 / 4));
    }
    println!("detail {detail:.1?} grain {grain:.2?}");
    println!("S/N {:.1?} dB", grain.iter().map(|g| 20.0 * (255.0 / g).log10()).collect::<Vec<_>>());
    assert!(detail[1] > 1.1 * detail[0]);
    assert!(grain[2] < grain[1] && grain[2] < grain[0]);
}

/// Type C の出力はコンポジットだけなので、接続の設定によらず同じ画になる。ダビングは雑音を増やし、結果は再現する
#[test]
fn type_c_dubs_as_composite() {
    let go = |c: Connection, dubs: u32| {
        let mut p = params(TvStandard::Ntsc, TapeFormat::TypeC);
        (p.output.connection, p.dubs) = (c, dubs);
        let (out, w, h) = run(p, gray, 4);
        (noise(&out, w, h, h / 4..h * 3 / 4), out)
    };
    let a = go(Connection::Composite, 0);
    assert_eq!(a.1, go(Connection::SVideo, 0).1);
    assert_eq!(a.1, go(Connection::Direct, 0).1);
    let c = go(Connection::Composite, 4);
    println!("{} {}", a.0, c.0);
    assert!((1.6..3.2).contains(&(c.0 / a.0)));
}

/// 停止・再開、トラッキング、方式の切り替えをまたいでも動く。VITC はシンクヘッドがなくても読める
#[test]
fn type_c_deck_states() {
    let mut p = params(TvStandard::Ntsc, TapeFormat::TypeC);
    p.vbi.vitc = true;
    let mut pipe = Pipeline::new(p);
    let (w, h) = pipe.input_size();
    let img = gray(w, h);
    let lines = pipe.standard().raster_lines;
    pipe.set_tracking((0..lines).map(|l| if l > lines / 2 { 0.02 } else { 1.0 }).collect());
    pipe.set_timecode(Some(1234));
    for _ in 0..4 {
        pipe.process_field(&img);
    }
    let tc = rarvs_composite::vbi::read_vitc(pipe.composite());
    assert!(tc.is_some());
    let out = &pipe.output().data;
    assert!(noise(out, w, h, h * 7 / 10..h * 9 / 10) > 5.0 * noise(out, w, h, h / 10..h / 3));
    pipe.set_tracking(Vec::new());
    for _ in 0..4 {
        pipe.process_standby([16, 24, 192]);
    }
    let c = &pipe.output().data[(h / 2 * w + w / 2) * 4..][..3];
    assert!(c[2] > 120 && c[0] < 90, "{c:?}");
    pipe.set_params(params(TvStandard::Pal, TapeFormat::TypeC));
    let (w, h) = pipe.input_size();
    for _ in 0..3 {
        pipe.process_field(&gray(w, h));
    }
}
