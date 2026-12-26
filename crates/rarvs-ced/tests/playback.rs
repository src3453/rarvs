//! 記録から受像機までを通した確認。

use rarvs_ced::{CedAudioCarriers, CedFormat, CedParams, CedSim, CedStats};
use rarvs_core::video::VideoFrame;

const FIRST: u64 = 1000;

/// 欠陥・時間軸の揺れ・雑音がほとんどない状態。
fn quiet() -> CedParams {
    let mut p = CedParams { enabled: true, ..Default::default() };
    p.disc.eccentricity_um = 0.0;
    p.disc.warp_mm = 0.0;
    p.disc.waviness_um = 0.0;
    p.channel.cnr_db = 80.0;
    p.channel.audio = CedAudioCarriers::None;
    p.defects.dust = 0;
    p
}

fn flat(format: CedFormat, rgb: [f32; 3]) -> VideoFrame {
    let (w, h) = format.image_size();
    let mut f = VideoFrame::new(w, h);
    f.data.chunks_exact_mut(3).for_each(|p| p.copy_from_slice(&rgb));
    f
}

fn play(sim: &mut CedSim, input: &VideoFrame, p: &CedParams, fields: u64) -> VideoFrame {
    for i in 0..fields {
        sim.process(input, (i & 1) as u8, FIRST + i / 2, p, 1);
    }
    sim.process(input, (fields & 1) as u8, FIRST + fields / 2, p, 1).clone()
}

/// 画面の中央の平均の色。
fn centre(f: &VideoFrame) -> [f32; 3] {
    let (w, h) = (f.width, f.height);
    let mut sum = [0f64; 3];
    for y in h / 4..3 * h / 4 {
        for x in w / 4..3 * w / 4 {
            for (c, v) in sum.iter_mut().enumerate() {
                *v += f.data[(y * w + x) * 3 + c] as f64;
            }
        }
    }
    sum.map(|v| (v / (w / 2 * (h / 2)) as f64) as f32)
}

/// 平らな画の輝度の S/N [dB] (100 IRE 対 rms、色を除き、ITU-R BT.1204 (旧 CCIR 567) の重みを付ける)。
fn weighted_luma_snr(sim: &CedSim) -> f64 {
    let f = sim.composite();
    let (a, b) = (f.std.active_start + 100, f.std.active_end() - 100);
    // (1 + sτ/a) / (1 + s(1 + 1/a)τ)、τ = 245 ns、a = 4.5
    let (n, d) = (2.0 * f.std.fs as f64 * 245e-9 / 4.5, 2.0 * f.std.fs as f64 * 245e-9 * (1.0 + 1.0 / 4.5));
    let (mut var, mut count) = (0f64, 0);
    for l in 40..220 {
        // 2 サンプル離れた平均で副搬送波を消す
        let line = f.line(l);
        let y: Vec<f64> = (a..b).map(|n| 0.5 * (line[n] + line[n + 2]) as f64).collect();
        let mean = y.iter().sum::<f64>() / y.len() as f64;
        let (mut x1, mut y1) = (0.0, 0.0);
        for (i, v) in y.iter().enumerate() {
            let x = v - mean;
            y1 = ((1.0 + n) * x + (1.0 - n) * x1 - (1.0 - d) * y1) / (1.0 + d);
            x1 = x;
            if i >= 40 {
                var += y1 * y1;
                count += 1;
            }
        }
    }
    -10.0 * (var / count as f64 / 1e4).log10()
}

#[test]
fn colours_survive_the_buried_subcarrier() {
    for format in [CedFormat::ntsc(), CedFormat::pal()] {
        for rgb in [[0.5, 0.5, 0.5], [0.7, 0.2, 0.2], [0.2, 0.6, 0.3], [0.2, 0.3, 0.7]] {
            let mut sim = CedSim::new(format);
            let got = centre(&play(&mut sim, &flat(format, rgb), &quiet(), 6));
            for c in 0..3 {
                assert!((got[c] - rgb[c]).abs() < 0.04, "pal={} {rgb:?} -> {got:?}", format.pal);
            }
        }
    }
}

/// 公表された映像 S/N は、仕様 46 dB 以上・平均的なディスクで 52 dB (重み付き)
#[test]
fn noise_is_in_the_published_range_and_grows_inwards() {
    let format = CedFormat::ntsc();
    let run = |minutes: f32| {
        let mut p = quiet();
        p.channel.cnr_db = CedParams::default().channel.cnr_db;
        p.player.coring_ire = 0.0;
        p.disc.start_minutes = minutes;
        let mut sim = CedSim::new(format);
        play(&mut sim, &flat(format, [0.5; 3]), &p, 6);
        weighted_luma_snr(&sim)
    };
    let (outer, inner) = (run(0.0), run(59.0));
    println!("weighted S/N: outer {outer:.1} inner {inner:.1}");
    assert!(outer > inner + 1.5, "outer {outer:.1} inner {inner:.1}");
    assert!(inner > 44.0 && outer < 56.0, "outer {outer:.1} inner {inner:.1}");
}

#[test]
fn daxi_is_read_through_the_whole_chain() {
    for format in [CedFormat::ntsc(), CedFormat::pal()] {
        let mut p = CedParams { enabled: true, ..Default::default() };
        p.defects.dust = 0;
        p.disc.start_minutes = 30.0;
        let mut sim = CedSim::new(format);
        for i in 0..8 {
            sim.process(&flat(format, [0.5; 3]), (i & 1) as u8, FIRST + i / 2, &p, 1);
            let st = sim.stats();
            assert!(st.daxi_ok, "pal={} field {i}", format.pal);
            let rate = format.std().field_rate as f64;
            assert!((st.daxi_field as f64 / rate - st.seconds as f64).abs() < 0.02);
        }
    }
}

/// アームストレッチャーを切ると、芯ずれがそのまま画の横揺れになる
#[test]
fn arm_stretcher_removes_most_of_the_eccentricity() {
    let format = CedFormat::ntsc();
    let run = |on: bool| {
        let mut p = quiet();
        p.disc.eccentricity_um = 180.0;
        p.player.arm_stretcher = on;
        let mut sim = CedSim::new(format);
        let mut peak = (0f32, 0f32);
        for i in 0..8 {
            sim.process(&flat(format, [0.5; 3]), (i & 1) as u8, FIRST + i / 2, &p, 1);
            let st = sim.stats();
            peak = (peak.0.max(st.tbe_raw_us), peak.1.max(st.tbe_left_us));
        }
        peak
    };
    // 0.18 mm の芯ずれは、最外周で ±26 µm/(6.9 m/s) = ±26 µs
    let (raw, left) = run(true);
    assert!((raw - 26.2).abs() < 1.0 && left < 0.08 * raw, "{raw} {left}");
    assert_eq!(run(false).0, run(false).1);
}

/// アームストレッチャーがなくても、出力の水平同期は受像機が追える範囲に収まり、フィールドの境目で跳ばない
#[test]
fn output_sync_is_continuous_across_fields() {
    for format in [CedFormat::ntsc(), CedFormat::pal()] {
        let mut p = quiet();
        p.disc.eccentricity_um = 180.0;
        p.player.arm_stretcher = false;
        let mut sim = CedSim::new(format);
        let mut last: Option<f32> = None;
        for i in 0..12 {
            sim.process(&flat(format, [0.5; 3]), (i & 1) as u8, FIRST + i / 2, &p, 1);
            let f = sim.composite();
            let edge = |l: usize| rarvs_core::sync::find_sync_edge(f.line(l), f.std).unwrap();
            for l in 2..f.std.active_raster_index(f.parity) + f.std.field_lines - 2 {
                let e = edge(l);
                assert!((e - f.std.sync_end as f32).abs() < 20.0, "pal={} {i}:{l} {e}", format.pal);
                assert!(last.is_none_or(|v| (e - v).abs() < 2.0), "pal={} {i}:{l} {last:?} {e}", format.pal);
                last = Some(e);
            }
        }
    }
}

/// 同じ設定の中から、条件に合うフィールドを探す。
fn seek(p: &CedParams, seed: u64, fields: u64, mut f: impl FnMut(&CedSim, &VideoFrame, CedStats) -> bool) -> bool {
    let format = CedFormat::ntsc();
    let input = flat(format, [0.5; 3]);
    let mut sim = CedSim::new(format);
    (0..fields).any(|i| {
        let out = sim.process(&input, (i & 1) as u8, FIRST + i / 2, p, seed).clone();
        f(&sim, &out, sim.stats())
    })
}

/// 1H 前での置き換えは、ゴミの跡を大きく減らす
#[test]
fn defect_correction_hides_dust() {
    let run = |on: bool| {
        let mut p = quiet();
        p.defects.dust = 200_000;
        p.defects.dust_size_um = 4.0;
        p.player.defect_correction = on;
        p.player.groove_correction = true;
        let (mut worst, mut hits) = (0f64, 0);
        seek(&p, 3, 24, |sim, _, st| {
            hits += st.hits;
            worst += 10f64.powf(-weighted_luma_snr(sim) / 10.0);
            false
        });
        (worst, hits)
    };
    let ((on, hits), (off, _)) = (run(true), run(false));
    println!("hits {hits} on {on:e} off {off:e}");
    assert!(hits > 10 && off > 10.0 * on, "hits {hits} on {on:e} off {off:e}");
}

/// 大きなゴミで溝が戻ると DAXI が若い番号を返し、補正を入れてあれば次のフィールドで進む
#[test]
fn locked_grooves_are_released_by_daxi() {
    let run = |fix: bool| {
        let mut p = quiet();
        p.defects.dust = 15_000;
        p.defects.dust_size_um = 25.0;
        p.player.groove_correction = fix;
        let (mut behind, mut last) = (0, CedStats::default());
        seek(&p, 2, 120, |_, _, st| {
            behind += (st.behind > 0) as u32;
            last = st;
            false
        });
        (behind, last)
    };
    let ((stuck, _), (fixed, st)) = (run(false), run(true));
    println!("stuck {stuck} fixed {fixed} {st:?}");
    assert!(st.skips > 0 && st.kicks > 0, "{st:?}");
    assert!(stuck > 2 * fixed.max(1), "stuck {stuck} fixed {fixed}");
}

/// 音声搬送波の妨害は、NLAC を切ると現れる
#[test]
fn sound_beat_appears_without_nlac() {
    let run = |audio, nlac| {
        let mut p = quiet();
        p.channel.audio = audio;
        p.player.nlac = nlac;
        p.player.coring_ire = 0.0;
        p.disc.start_minutes = 59.0;
        let format = CedFormat::ntsc();
        let mut sim = CedSim::new(format);
        play(&mut sim, &flat(format, [0.5; 3]), &p, 6);
        100.0 * 10f64.powf(-weighted_luma_snr(&sim) / 20.0)
    };
    let (none, off, on) =
        (run(CedAudioCarriers::None, true), run(CedAudioCarriers::Mono, false), run(CedAudioCarriers::Mono, true));
    println!("beat rms: no audio {none:.3} IRE, NLAC off {off:.3}, on {on:.3}");
    assert!(off > 3.0 * on.max(none) && off > 0.5, "{none:.3} {off:.3} {on:.3}");
}

#[test]
fn the_same_input_gives_the_same_picture() {
    let p = CedParams { enabled: true, ..Default::default() };
    let f = flat(CedFormat::ntsc(), [0.3, 0.6, 0.4]);
    let run = || play(&mut CedSim::new(CedFormat::ntsc()), &f, &p, 5).data;
    assert!(run() == run());
}
