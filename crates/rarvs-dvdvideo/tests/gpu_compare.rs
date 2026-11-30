//! GPU 版 (rarvs_dvdvideo::gpu) と CPU 版の比較。GPU アダプタが無ければ飛ばす。
//!
//! 動き探索と RGB→YUV は CPU と同値、プレイヤーの出力は丸めの範囲で一致する。
//! アナログ接続 (コンポジット) は CPU の経路のままなので、入力の差だけが広がる。

use rarvs_composite::GpuContext;
use rarvs_core::video::VideoFrame;
use rarvs_dvdvideo::{DvdFormat, DvdOutput, DvdSim, DvdVideoParams};

fn ctx() -> Option<&'static GpuContext> {
    static GPU: std::sync::OnceLock<Option<GpuContext>> = std::sync::OnceLock::new();
    GPU.get_or_init(|| match GpuContext::new() {
        Ok(g) => Some(g),
        Err(e) => {
            eprintln!("skipping GPU comparison: {e}");
            None
        }
    })
    .as_ref()
}

fn format() -> DvdFormat {
    DvdFormat {
        active_width: 754,
        frame_lines: 480,
        field_rate: 59.94,
        pal: false,
    }
}

fn params() -> DvdVideoParams {
    DvdVideoParams {
        bitrate_kbps: 8000.0,
        gop_frames: 15,
        motion_search: 12,
        ..DvdVideoParams::default()
    }
}

fn scene(w: usize, h: usize, shift: usize) -> VideoFrame {
    let mut f = VideoFrame::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 3;
            let boxed = (x + shift) % 320 < 120 && (y + shift / 2) % 240 < 100;
            let (r, g, b) = if boxed {
                (0.9, 0.2, 0.1)
            } else {
                (0.1, 0.6, 0.25)
            };
            f.data[i] = r;
            f.data[i + 1] = g;
            f.data[i + 2] = b;
        }
    }
    f
}

/// 4 フィールド (2 フレーム) 回した最後のフレーム
fn run(gpu: Option<&GpuContext>, mode: DvdOutput) -> VideoFrame {
    let f = format();
    let mut sim = DvdSim::new(f);
    if let Some(g) = gpu {
        sim = sim.with_gpu(g);
    }
    let p = params();
    let mut out = VideoFrame::new(f.active_width, f.frame_lines);
    for i in 0..4u64 {
        let src = scene(f.active_width, f.frame_lines, i as usize * 3);
        out.data
            .copy_from_slice(&sim.process(&src, (i & 1) as u8, i / 2, &p, 7, mode).data);
    }
    out
}

fn compare(mode: DvdOutput) {
    let Some(gpu) = ctx() else { return };
    let cpu = run(None, mode);
    let got = run(Some(gpu), mode);
    let max = cpu
        .data
        .iter()
        .zip(&got.data)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    let mean = cpu
        .data
        .iter()
        .zip(&got.data)
        .map(|(a, b)| (a - b).abs() as f64)
        .sum::<f64>()
        / cpu.data.len() as f64;
    eprintln!(
        "{mode:?}: max {max:.6} ({:.3} LSB), mean {mean:.2e}",
        max * 255.0
    );
    assert!(
        max * 255.0 < 1.5,
        "{mode:?}: max diff {:.3} LSB",
        max * 255.0
    );
}

#[test]
fn direct_matches_cpu() {
    compare(DvdOutput::Direct);
}

#[test]
fn composite_matches_cpu() {
    compare(DvdOutput::Composite);
}

#[test]
fn svideo_matches_cpu() {
    compare(DvdOutput::SVideo);
}

#[test]
fn component_matches_cpu() {
    compare(DvdOutput::Component);
}

#[test]
fn gpu_flag_reports_backend() {
    let Some(gpu) = ctx() else { return };
    let sim = DvdSim::new(format());
    assert!(!sim.on_gpu());
    let sim = sim.with_gpu(gpu);
    assert!(sim.on_gpu());
}
