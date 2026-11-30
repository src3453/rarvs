//! DVD-Video の CPU 版と GPU 版のフィールドあたりの時間を比べる開発用ツール。
//!
//! ```text
//! cargo run -p rarvs-dvdvideo --release --example gpu_bench
//! ```

use std::time::Instant;

use rarvs_composite::GpuContext;
use rarvs_core::video::VideoFrame;
use rarvs_dvdvideo::{DvdFormat, DvdOutput, DvdSim, DvdVideoParams};

fn format() -> DvdFormat {
    DvdFormat {
        active_width: 754,
        frame_lines: 480,
        field_rate: 59.94,
        pal: false,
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

fn main() {
    let gpu = match GpuContext::new() {
        Ok(g) => Some(g),
        Err(e) => {
            eprintln!("no GPU: {e}");
            None
        }
    };
    if let Some(g) = &gpu {
        eprintln!("adapter: {}", g.adapter_name);
    }
    let f = format();
    let fields = 16u64;
    for (b_frames, field_motion) in [(0u32, false), (2, true)] {
        let p = DvdVideoParams {
            bitrate_kbps: 8000.0,
            gop_frames: 15,
            motion_search: 12,
            b_frames,
            field_motion,
            ..DvdVideoParams::default()
        };
        eprintln!("b_frames={b_frames} field_motion={field_motion}");
        for mode in [
            DvdOutput::Direct,
            DvdOutput::Composite,
            DvdOutput::SVideo,
            DvdOutput::Component,
        ] {
            let mut cpu = DvdSim::new(f);
            let mut gpu_sim = gpu.as_ref().map(|g| DvdSim::new(f).with_gpu(g));
            let src: Vec<VideoFrame> = (0..fields as usize)
                .map(|i| scene(f.active_width, f.frame_lines, i * 2))
                .collect();
            let t = Instant::now();
            for (i, s) in src.iter().enumerate() {
                cpu.process(s, (i & 1) as u8, i as u64 / 2, &p, 7, mode);
            }
            let cpu_ms = t.elapsed().as_secs_f64() * 1e3 / fields as f64;
            print!("{mode:?}: CPU {cpu_ms:6.2} ms/field");
            if let Some(sim) = gpu_sim.as_mut() {
                let t = Instant::now();
                for (i, s) in src.iter().enumerate() {
                    sim.process(s, (i & 1) as u8, i as u64 / 2, &p, 7, mode);
                }
                let gpu_ms = t.elapsed().as_secs_f64() * 1e3 / fields as f64;
                print!("  GPU {gpu_ms:6.2} ms/field  ({:.2}x)", cpu_ms / gpu_ms);
            }
            println!();
        }
    }
}
