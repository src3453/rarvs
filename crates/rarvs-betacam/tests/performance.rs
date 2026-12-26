//! EBU Technical Information I18-1992 (ベータカム / ベータカム SP の受け渡し時の性能) と比べる。
//! 表の値はコンポーネント入力 → コンポーネント出力のスタジオ機のもの。

use rarvs_betacam::{BetacamParams, BetacamSim, TapeConfig};
use rarvs_core::timing::{NTSC, PAL, Standard};
use rarvs_core::video::VideoFrame;
use rarvs_tape::defects::DefectConfig;
use std::f32::consts::TAU;

/// 設定の元は `src/lib/params.ts` の formatSpecs (betacam / betacam_sp)
fn config(sp: bool, s: &Standard) -> (TapeConfig, BetacamParams) {
    let fm = if sp { [6.8e6, 8.8e6] } else { [4.4e6, 6.4e6] };
    let speed = if s.is_pal() { 5.75 } else { 6.9 };
    let c = TapeConfig {
        y_fm_hz: fm,
        y_bw_hz: if sp { 5.5e6 } else { 4.1e6 },
        c_bw_hz: if sp { 2.0e6 } else { 1.5e6 },
        channel_bw_hz: if sp { 14.0e6 } else { 10.5e6 },
        noise: if sp { 0.0045 } else { 0.0075 },
        emphasis_db: 10.0,
        emphasis_hz: 0.6e6,
        white_clip_ire: 150.0,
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
            track_shift: 4.5,
            track_pitch_um: 161.0,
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
    let mut p = BetacamParams::default();
    if !sp {
        (p.c_fm_low_mhz, p.c_fm_high_mhz) = (4.0, 5.7);
    }
    (c, p)
}

/// Y, B-Y (Pb), R-Y (Pr) → R'G'B'
fn rgb(y: f32, pb: f32, pr: f32) -> [f32; 3] {
    let (r, b) = (y + 1.402 * pr, y + 1.772 * pb);
    [r, (y - 0.299 * r - 0.114 * b) / 0.587, b]
}

fn ypbpr(p: &[f32]) -> [f32; 3] {
    let y = 0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2];
    [y, (p[2] - y) / 1.772, (p[0] - y) / 1.402]
}

fn frame(s: &Standard, f: impl Fn(usize, usize) -> [f32; 3]) -> VideoFrame {
    let (w, h) = s.image_size();
    let mut v = VideoFrame::new(w, h);
    for (i, px) in v.data.chunks_exact_mut(3).enumerate() {
        px.copy_from_slice(&f(i % w, i / w));
    }
    v
}

/// 第 1 フィールドの行 (画面の端を除く) の [Y, Pb, Pr]
fn rows(s: &Standard, v: &VideoFrame) -> Vec<Vec<[f32; 3]>> {
    let (w, h) = s.image_size();
    (20..h - 20).step_by(2).map(|y| (40..w - 40).map(|x| ypbpr(&v.data[(y * w + x) * 3..][..3])).collect()).collect()
}

/// 成分 `ch` の周波数 `f` の複素振幅 (各行の平均)
fn tone(s: &Standard, rows: &[Vec<[f32; 3]>], ch: usize, f: f32) -> (f32, f32) {
    let (mut re, mut im) = (0f64, 0f64);
    for row in rows {
        for (n, v) in row.iter().enumerate() {
            let (sn, cs) = (TAU * f * (n + 40) as f32 / s.fs).sin_cos();
            re += (v[ch] * cs) as f64;
            im += (v[ch] * sn) as f64;
        }
    }
    let k = 2.0 / (rows.len() * rows[0].len()) as f64;
    ((re * k) as f32, (im * k) as f32)
}

/// 周波数 `f` の応答 [dB] と遅れ [ns]。50 % 変調 (EBU の測定条件)
fn response(sp: bool, s: &'static Standard, ch: usize, f: f32) -> (f32, f32) {
    let (mut c, p) = config(sp, s);
    c.noise = 0.0;
    // 行に含まれる周期が整数になる周波数にする
    let n = (s.active_width - 80) as f32;
    let f = (f * n / s.fs).round() * s.fs / n;
    let wave = move |x: usize| 0.25 * (TAU * f * x as f32 / s.fs).sin();
    let input = frame(s, |x, _| match ch {
        0 => rgb(0.5 + wave(x), 0.0, 0.0),
        1 => rgb(0.5, wave(x), 0.0),
        _ => rgb(0.5, 0.0, wave(x)),
    });
    let mut sim = BetacamSim::new(s);
    let out = rows(s, sim.process(&input, 0, &c, &p, &[], 7));
    let (re, im) = tone(s, &out, ch, f);
    let amp = (re * re + im * im).sqrt() / 0.25;
    (20.0 * amp.log10(), -re.atan2(im) / (TAU * f) * 1e9)
}

/// 平坦な画の S/N [dB] (700 mVp-p に対する rms、無評価)。[Y, Pb, Pr]
fn snr(sp: bool, s: &'static Standard) -> [f32; 3] {
    let (c, p) = config(sp, s);
    let input = frame(s, |_, _| rgb(0.5, 0.0, 0.0));
    let mut sim = BetacamSim::new(s);
    let out = rows(s, sim.process(&input, 0, &c, &p, &[], 7));
    std::array::from_fn(|ch| {
        let all: Vec<f32> = out.iter().flatten().map(|v| v[ch]).collect();
        let m = all.iter().sum::<f32>() / all.len() as f32;
        let rms = (all.iter().map(|v| (v - m).powi(2)).sum::<f32>() / all.len() as f32).sqrt();
        -20.0 * rms.log10()
    })
}

#[test]
fn frequency_response_meets_ebu_i18() {
    for s in [&NTSC, &PAL] {
        for (sp, y_mhz, y_db, c_mhz) in [(true, 5.5, -3.0, 2.0), (false, 4.0, -6.0, 1.5)] {
            // NTSC の 4fsc では Y の上限を標本化の都合で 5 MHz までしか見ない
            let y_mhz: f32 = if s.is_pal() { y_mhz } else { f32::min(y_mhz, 5.0) };
            let (y0, dy) = response(sp, s, 0, 0.5e6);
            let (y1, _) = response(sp, s, 0, y_mhz * 1e6);
            println!("{:?} sp={sp} Y {y_mhz} MHz: {:.2} dB (0.5 MHz: {y0:.2} dB)", s.kind, y1 - y0);
            assert!(y0.abs() < 0.3, "{y0}");
            assert!((y_db..=0.5).contains(&(y1 - y0)), "sp={sp}: Y {}", y1 - y0);
            for ch in [1, 2] {
                let (c0, _) = response(sp, s, ch, 0.2e6);
                let (c1, _) = response(sp, s, ch, c_mhz * 1e6);
                let (_, dc) = response(sp, s, ch, 0.5e6);
                println!("  C{ch} {c_mhz} MHz: {:.2} dB (0.2 MHz: {c0:.2} dB), Y-C delay {:.1} ns", c1 - c0, dc - dy);
                assert!(c0.abs() < 0.3, "{c0}");
                assert!((-3.3..=0.5).contains(&(c1 - c0)), "sp={sp}: C{ch} {}", c1 - c0);
                assert!((dc - dy).abs() < 20.0, "Y-C delay {}", dc - dy);
            }
        }
    }
}

#[test]
fn signal_to_noise_meets_ebu_i18() {
    for s in [&NTSC, &PAL] {
        for (sp, y, c) in [(true, 48.0, 48.0), (false, 46.0, 45.0)] {
            let r = snr(sp, s);
            println!("{:?} sp={sp} S/N {r:.1?}", s.kind);
            // 許容値は満たすが、テープの粒状感が消えるほど良くはない
            assert!((y..y + 6.0).contains(&r[0]), "sp={sp} {r:?}");
            assert!(r[1..].iter().all(|v| (c..c + 8.0).contains(v)), "sp={sp} {r:?}");
        }
    }
}

/// カラーバーの色がすべて保たれる (75 % バー、テープの雑音なし)
#[test]
fn color_bars_survive() {
    for s in [&NTSC, &PAL] {
        for sp in [false, true] {
            let (mut c, p) = config(sp, s);
            c.noise = 0.0;
            let w = s.active_width;
            let bar = move |x: usize| {
                let k = 7 - x * 8 / w;
                [(k >> 1) & 1, (k >> 2) & 1, k & 1].map(|v| 0.75 * v as f32)
            };
            let input = frame(s, |x, _| bar(x));
            let mut sim = BetacamSim::new(s);
            let out = sim.process(&input, 0, &c, &p, &[], 1);
            for k in 0..8 {
                let x = (2 * k + 1) * w / 16;
                let got = &out.data[(100 * w + x) * 3..][..3];
                for (g, want) in got.iter().zip(bar(x)) {
                    assert!((g - want).abs() < 0.02, "{:?} sp={sp} bar {k}: {got:?} {:?}", s.kind, bar(x));
                }
            }
        }
    }
}

/// 縦線の位置のばらつき (rms) [サンプル]: [Y, Pr]
fn edge_jitter(tbc: bool) -> [f32; 2] {
    let s = &NTSC;
    let (mut c, mut p) = config(true, s);
    (c.jitter, c.jitter_correlation, c.wow) = (1.5, 0.0, 0.0);
    (p.tbc, p.head_jitter_ns, p.track_skew_ns) = (tbc, 0.0, 0.0);
    let mid = s.active_width / 2;
    // なだらかな立ち上がりの中央の値から位置のずれを読む (傾き 1/40 サンプル)
    let ramp = move |x: usize| ((x as f32 - mid as f32) / 40.0).clamp(-0.5, 0.5);
    [0, 2].map(|ch| {
        let input = frame(s, |x, _| if ch == 0 { rgb(0.5 + 0.8 * ramp(x), 0.0, 0.0) } else { rgb(0.5, 0.0, 0.8 * ramp(x)) });
        let mut sim = BetacamSim::new(s);
        let out = rows(s, sim.process(&input, 0, &c, &p, &[], 3));
        let v: Vec<f32> = out.iter().map(|r| r[mid - 40 - 4..mid - 40 + 5].iter().map(|v| v[ch]).sum::<f32>() / 9.0).collect();
        let m = v.iter().sum::<f32>() / v.len() as f32;
        (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len() as f32).sqrt() * 40.0 / 0.8
    })
}

/// 内蔵 TBC は揺れを消す。切ると、1/2 に圧縮してあった色は伸張で輝度の 2 倍揺れる
#[test]
fn chroma_time_base_error_doubles_without_tbc() {
    let (on, off) = (edge_jitter(true), edge_jitter(false));
    println!("on {on:?} off {off:?}");
    assert!((1.2..1.8).contains(&off[0]), "{off:?}");
    assert!((1.8..2.2).contains(&(off[1] / off[0])), "{off:?}");
    assert!(on[0] < 0.3 && on[1] < 0.5, "{on:?}");
}

/// ドロップアウト: 補償を切るとノイズになり、入れると 1H 前のラインで埋まる
#[test]
fn dropouts_are_concealed() {
    let s = &NTSC;
    let worst = |doc: bool| {
        let (mut c, p) = config(true, s);
        (c.doc, c.defects.dropout_rate, c.defects.dropout_depth_um) = (doc, 0.05, 3.0);
        let input = frame(s, |_, _| rgb(0.5, 0.1, -0.1));
        let mut sim = BetacamSim::new(s);
        let out = rows(s, sim.process(&input, 0, &c, &p, &[], 5));
        [0, 1].map(|ch| {
            let want = [0.5, 0.1][ch];
            let bad = out.iter().flatten().filter(|v| (v[ch] - want).abs() > 0.15).count();
            bad as f32 / (out.len() * out[0].len()) as f32
        })
    };
    let (on, off) = (worst(true), worst(false));
    println!("on {on:?} off {off:?}");
    for ch in 0..2 {
        assert!(off[ch] > 2e-4, "{off:?}");
        assert!(on[ch] < 0.25 * off[ch], "ch{ch} {on:?} {off:?}");
    }
}

/// 同じ設定なら同じ結果。C トラックの表示では R-Y と B-Y が前半・後半に分かれて見える
#[test]
fn ctdm_view_separates_halves() {
    let s = &NTSC;
    let (c, mut p) = config(true, s);
    p.show_ctdm = true;
    let input = frame(s, |_, _| rgb(0.5, -0.3, 0.3));
    let run = || {
        let mut sim = BetacamSim::new(s);
        let l = sim.layout();
        let v = sim.process(&input, 0, &c, &p, &[], 5).clone();
        (l, v)
    };
    let ((l, a), (_, b)) = (run(), run());
    assert_eq!(a.data, b.data);
    let w = s.active_width;
    let at = |n: usize| a.data[(100 * w + n * w / s.line_samples) * 3];
    assert!((at(l.ry_start + l.len / 2) - 0.8).abs() < 0.05);
    assert!((at(l.by_start + l.len / 2) - 0.2).abs() < 0.05);
    assert!(at(30) < 0.05);
}
