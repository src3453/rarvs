//! 1 インチ Type C の周波数特性・S/N・色相の揺れを、コンポジット信号の上で測る。

use rarvs_composite::field::Field;
use rarvs_composite::raster;
use rarvs_core::timing::{NTSC, PAL, Standard};
use rarvs_tape::defects::DefectConfig;
use rarvs_typec::{TapeConfig, TypeCParams, TypeCSim};
use std::f32::consts::{FRAC_PI_2, TAU};

/// 設定の元は `src/lib/params.ts` の formatSpecs (type_c)
fn config(s: &Standard) -> (TapeConfig, TypeCParams) {
    let (fm, speed) = if s.is_pal() { ([7.16e6, 8.9e6], 21.39) } else { ([7.06e6, 10.0e6], 25.59) };
    let c = TapeConfig {
        fm_hz: fm,
        bw_hz: 5.5e6,
        channel_bw_hz: 16.0e6,
        noise: 0.007,
        emphasis_db: 8.0,
        emphasis_hz: 0.42e6,
        white_clip_ire: 250.0,
        writing_speed: speed,
        extra_spacing: 0.0,
        rf_gain: 1.0,
        defects: DefectConfig {
            raster_lines: s.raster_lines,
            line_samples: s.line_samples,
            field_rate: s.field_rate,
            tracking_error: 0.0,
            tracking_speed: 0.0,
            crease_rate: 0.0,
            crease_fields: 1.0,
            head_clog_rate: 0.0,
            scratch_rate: 0.0,
            scratch_fields: 60.0,
            dropout_rate: 0.0,
            dropout_length: 40.0,
            dropout_depth_um: 0.8,
            writing_speed_mps: speed,
            f_mid_hz: 0.5 * (fm[0] + fm[1]),
            track_shift: 2.5,
            track_pitch_um: 182.0,
        },
        doc: true,
        doc_threshold_db: 20.0,
        noise_bars: None,
        gray_ire: 50.0,
        jitter: 0.4,
        jitter_correlation: 0.9,
        wow: 1.0,
        wow_hz: 0.8,
        skew: 0.0,
    };
    (c, TypeCParams::default())
}

/// 帰線区間とバーストを付け、有効映像を `f(サンプル)` で埋める。副搬送波の位相はラインの頭を基準にする
fn field(s: &'static Standard, f: impl Fn(usize) -> f32) -> Field {
    let mut v = Field::new(s);
    for l in 0..s.raster_lines {
        let stream = v.stream_line(l);
        let base = s.line_phase_base_at(stream);
        let info = raster::line_info(s, stream);
        let line = v.line_mut(l);
        raster::render_blanking(s, &info, line);
        if info.burst {
            (s.burst_start..s.burst_end).for_each(|n| line[n] += 20.0 * (FRAC_PI_2 * (n + base) as f32).sin());
        }
        if info.image_row.is_some() {
            (s.active_start..s.active_end()).for_each(|n| line[n] = f(n + base));
        }
    }
    v
}

/// 有効映像のライン (上下を除く)
fn lines(s: &Standard) -> std::ops::Range<usize> {
    let a = s.active_raster_index(0);
    a + 10..a + s.field_lines - 10
}

fn play(s: &'static Standard, input: &Field, edit: impl Fn(&mut TapeConfig, &mut TypeCParams)) -> Field {
    let (mut c, mut p) = config(s);
    edit(&mut c, &mut p);
    let mut v = input.clone();
    TypeCSim::new(s).process(&mut v, &c, &p, &[], 7);
    v
}

/// ライン `l` の区間の周波数 `f` の (振幅, 位相)
fn tone(s: &Standard, v: &Field, l: usize, r: std::ops::Range<usize>, f: f32) -> (f32, f32) {
    let base = s.line_phase_base_at(v.stream_line(l));
    let (mut re, mut im) = (0f32, 0f32);
    let n = r.len() as f32;
    for i in r {
        let (sn, cs) = (TAU * f * ((i + base) as f32 / s.fs)).sin_cos();
        re += v.line(l)[i] * cs;
        im += v.line(l)[i] * sn;
    }
    ((re * re + im * im).sqrt() * 2.0 / n, re.atan2(im))
}

fn quiet(c: &mut TapeConfig, _: &mut TypeCParams) {
    c.noise = 0.0;
}

#[test]
fn frequency_response_keeps_the_subcarrier() {
    for s in [&NTSC, &PAL] {
        let r = s.active_start + 40..s.active_start + 40 + 640;
        let at = |mhz: f32| {
            let f = (mhz * 1e6 * 640.0 / s.fs).round() * s.fs / 640.0;
            let v = play(s, &field(s, |n| 50.0 + 20.0 * (TAU * f * (n as f32 / s.fs)).sin()), quiet);
            let l = lines(s);
            20.0 * (l.clone().map(|l| tone(s, &v, l, r.clone(), f).0).sum::<f32>() / l.len() as f32 / 20.0).log10()
        };
        let fsc = s.fsc / 1e6;
        let g = [0.5, 2.0, fsc, 5.0].map(at);
        println!("{:?} 0.5 / 2 / fsc / 5 MHz: {g:.2?} dB", s.kind);
        assert!(g[0].abs() < 0.3 && g[1].abs() < 0.5 && g[2].abs() < 1.0, "{g:?}");
        assert!((-4.0..0.5).contains(&g[3]), "{g:?}");
    }
}

/// 灰色の S/N と、副搬送波の振幅・位相が明るさで変わる量 (DG / DP)
#[test]
fn noise_and_differential_gain() {
    for s in [&NTSC, &PAL] {
        let v = play(s, &field(s, |_| 50.0), |_, _| {});
        let x: Vec<f32> = lines(s).flat_map(|l| v.line(l)[s.active_start + 40..s.active_end() - 40].to_vec()).collect();
        let m = x.iter().sum::<f32>() / x.len() as f32;
        let rms = (x.iter().map(|v| (v - m).powi(2)).sum::<f32>() / x.len() as f32).sqrt();
        let snr = 20.0 * ((s.ire.white - s.ire.blank) / rms).log10();
        let c = [10.0, 50.0, 85.0].map(|y| {
            let v = play(s, &field(s, |n| y + 20.0 * (FRAC_PI_2 * n as f32).sin()), quiet);
            let l = s.active_raster_index(0) + 100;
            tone(s, &v, l, s.active_start + 40..s.active_start + 680, s.fs / 4.0)
        });
        let dg = 100.0 * (c[2].0 - c[0].0) / c[0].0;
        let dp = (c[2].1 - c[0].1).to_degrees();
        println!("{:?} S/N {snr:.1} dB, DG {dg:.1} %, DP {dp:.1} deg", s.kind);
        // PAL は周波数偏移が狭い (シンクチップから白まで 1.74 MHz、NTSC は 2.94 MHz) ぶん雑音が多い
        let min = if s.is_pal() { 43.0 } else { 47.0 };
        assert!((min..min + 4.0).contains(&snr), "{snr}");
        assert!(dg.abs() < 6.0 && dp.abs() < 4.0, "{dg} {dp}");
    }
}

/// 飽和度の高い色 (75 % バーの赤・青くらいの振幅) もクリップしない
#[test]
fn saturated_chroma_survives() {
    let s = &NTSC;
    for y in [20.0, 60.0] {
        let v = play(s, &field(s, |n| y + 45.0 * (FRAC_PI_2 * n as f32).sin()), quiet);
        let (a, _) = tone(s, &v, 120, s.active_start + 40..s.active_start + 680, s.fs / 4.0);
        assert!((a / 45.0 - 1.0).abs() < 0.12, "{y}: {a}");
    }
}

/// ラインごとの色相の揺れ (バースト基準、rms) [度]: 画面の [左, 右]
fn hue_error(s: &'static Standard, edit: impl Fn(&mut TapeConfig, &mut TypeCParams)) -> [f32; 2] {
    let v = play(s, &field(s, |n| 50.0 + 20.0 * (FRAC_PI_2 * n as f32).sin()), |c, p| {
        (c.noise, c.jitter, c.jitter_correlation, p.residual_ns) = (0.0, 0.5, 0.9, 0.0);
        edit(c, p);
    });
    let b = s.burst_start + 4..s.burst_start + 28;
    [s.active_start + 8, s.active_end() - 72].map(|x| {
        let d: Vec<f32> = lines(s)
            .map(|l| {
                let d = tone(s, &v, l, x..x + 64, s.fs / 4.0).1 - tone(s, &v, l, b.clone(), s.fs / 4.0).1;
                (d - TAU * (d / TAU).round()).to_degrees()
            })
            .collect();
        let m = d.iter().sum::<f32>() / d.len() as f32;
        (d.iter().map(|v| (v - m).powi(2)).sum::<f32>() / d.len() as f32).sqrt()
    })
}

/// ベロシティ補正がないと、色相の揺れが画面の右ほど大きくなる
#[test]
fn velocity_error_grows_to_the_right() {
    for s in [&NTSC, &PAL] {
        let on = hue_error(s, |_, _| {});
        let off = hue_error(s, |_, p| p.velocity_comp = false);
        println!("{:?} on {on:.2?} off {off:.2?} deg", s.kind);
        assert!(on.iter().all(|v| *v < 1.5), "{on:?}");
        assert!(off[1] > 10.0 && off[1] > 3.0 * off[0], "{off:?}");
    }
}

/// TBC はラインの横の揺れを消す
#[test]
fn tbc_removes_jitter() {
    let s = &NTSC;
    let spread = |tbc: bool| {
        let mid = s.active_start + 300;
        let v = play(s, &field(s, |n| 50.0 + 40.0 * (TAU * 0.25e6 * (n as f32 / s.fs)).sin()), |c, p| {
            (c.noise, c.jitter, p.tbc) = (0.0, 1.5, tbc);
        });
        let d: Vec<f32> = lines(s).step_by(2).map(|l| tone(s, &v, l, mid - 200..mid + 200, 0.25e6).1 / (TAU * 0.25e6) * s.fs).collect();
        let m = d.iter().sum::<f32>() / d.len() as f32;
        (d.iter().map(|v| (v - m).powi(2)).sum::<f32>() / d.len() as f32).sqrt()
    };
    let (on, off) = (spread(true), spread(false));
    println!("on {on} off {off}");
    assert!(off > 0.8 && on < 0.1, "{on} {off}");
}

/// ドロップアウトは色の位相を保って埋まる
#[test]
fn dropouts_are_concealed_in_phase() {
    for s in [&NTSC, &PAL] {
        let input = field(s, |n| 50.0 + 30.0 * (FRAC_PI_2 * n as f32).sin());
        let bad = |doc: bool| {
            let v = play(s, &input, |c, p| {
                (c.noise, c.jitter, c.wow, p.residual_ns, c.doc) = (0.0, 0.0, 0.0, 0.0, doc);
                (c.defects.dropout_rate, c.defects.dropout_depth_um) = (0.05, 8.0);
            });
            lines(s)
                .flat_map(|l| (s.active_start + 10..s.active_end() - 10).map(move |n| (l, n)))
                .filter(|&(l, n)| (v.line(l)[n] - input.line(l)[n]).abs() > 12.0)
                .count()
        };
        let (on, off) = (bad(true), bad(false));
        println!("{:?} on {on} off {off}", s.kind);
        assert!(off > 100 && on * 5 < off, "{on} {off}");
    }
}

/// シンクヘッドがないと、垂直帰線区間のデータは消えて同期だけが作り直される
#[test]
fn vertical_interval_needs_the_sync_head() {
    let s = &NTSC;
    let mut input = field(s, |_| 50.0);
    // 第 1 フィールドのライン 13 は記録できない区間、17 は記録できる区間
    let index = |v: &Field, n: usize| (0..s.raster_lines).find(|&l| s.line_number(v.stream_line(l)).1 == n).unwrap();
    let (a, b) = (index(&input, 13), index(&input, 17));
    for l in [a, b] {
        input.line_mut(l)[300..500].fill(70.0);
    }
    let level = |v: &Field, l: usize| v.line(l)[350..450].iter().sum::<f32>() / 100.0;
    let (without, with) = (play(s, &input, quiet), play(s, &input, |c, p| (c.noise, p.sync_head) = (0.0, true)));
    assert!(level(&without, a).abs() < 1.0 && level(&with, a) > 65.0);
    assert!(level(&without, b) > 65.0);
    assert!((without.line(a)[20] - s.ire.sync).abs() < 1.0);
}
