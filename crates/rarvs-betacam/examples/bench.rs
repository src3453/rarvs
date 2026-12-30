//! ベータカムの記録・再生だけの速度計測。
//!
//! cargo run -p rarvs-betacam --release --example bench -- [fields] [出力を f32 LE で書き出すファイル]
//!   VHS_SIMD=scalar でスカラー経路、RAYON_NUM_THREADS=1 で 1 スレッドの時間になる

use rarvs_betacam::{BetacamParams, BetacamSim, TapeConfig};
use rarvs_core::timing::{NTSC, PAL, Standard};
use rarvs_core::video::VideoFrame;
use rarvs_tape::defects::DefectConfig;
use std::time::Instant;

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
        extra_spacing: 0.02e-6,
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
            dropout_rate: 0.02,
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

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let fields: u64 = args.first().map_or(200, |v| v.parse().expect("fields"));
    let mut dump = Vec::new();
    for (name, s) in [("NTSC", &NTSC), ("PAL", &PAL)] {
        for sp in [false, true] {
            let (c, p) = config(sp, s);
            let (w, h) = s.image_size();
            let mut input = VideoFrame::new(w, h);
            for (i, px) in input.data.chunks_exact_mut(3).enumerate() {
                let (x, y) = (i % w, i / w);
                let k = 7 - x * 8 / w;
                let t = 0.1 * ((x * y) as f32 * 0.003).sin();
                px.copy_from_slice(&[(k >> 1) & 1, (k >> 2) & 1, k & 1].map(|v| 0.15 + 0.6 * v as f32 + t));
            }
            let mut sim = BetacamSim::new(s);
            for i in 0..10 {
                sim.process(&input, i, &c, &p, &[], 7);
            }
            let mut ms: Vec<f64> = (10..10 + fields)
                .map(|i| {
                    let t = Instant::now();
                    let out = sim.process(&input, i, &c, &p, &[], 7);
                    let ms = t.elapsed().as_secs_f64() * 1e3;
                    if i + 2 >= 10 + fields {
                        dump.extend(out.data.iter().flat_map(|v| v.to_le_bytes()));
                    }
                    ms
                })
                .collect();
            ms.sort_by(f64::total_cmp);
            println!("{name} sp={sp}: median {:.3} ms/field, p95 {:.3} ms", ms[ms.len() / 2], ms[ms.len() * 95 / 100]);
        }
    }
    if let Some(path) = args.get(1) {
        std::fs::write(path, dump).expect("write");
    }
}
