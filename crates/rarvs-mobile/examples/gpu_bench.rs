//! Time per camera frame (conversion + two fields) of the GPU session, next to
//! the CPU session. Also prints the GPU time of each composite kernel.
//! `cargo run --release -p rarvs-mobile --features gpu --example gpu_bench`
//!
//! `FRAMES` (default 150) sets the number of frames; `CPU=0` skips the CPU run;
//! `OVERLAP=1` reads each frame back during the next one.

use rarvs_mobile::gpu::GpuSession;
use rarvs_mobile::session::{CameraImage, Plane, Session};
use std::time::Instant;

fn main() {
    let frames: i64 = std::env::var("FRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(150);
    let (y, c) = (vec![128u8; 640 * 480], vec![128u8; 320 * 240]);
    let image = CameraImage {
        y: Plane { data: &y, row_stride: 640, pixel_stride: 1 },
        u: Plane { data: &c, row_stride: 320, pixel_stride: 1 },
        v: Plane { data: &c, row_stride: 320, pixel_stride: 1 },
        width: 640,
        height: 480,
        rotation: 0,
        mirror: false,
    };

    let mut params = rarvs_ntsc::Params::default();
    if std::env::var("TAPE").as_deref() == Ok("0") {
        params.tape.enabled = false;
    }
    if std::env::var("VBI").as_deref() == Ok("0") {
        params.vbi.enabled = false;
    }
    let mut gpu = GpuSession::new(params).expect("GPU session");
    println!("adapter: {}", gpu.adapter_name());
    let overlap = std::env::var("OVERLAP").as_deref() == Ok("1");
    gpu.set_overlap(overlap).unwrap();
    // Warm up: pipeline creation and GPU clocks.
    for i in 0..30 {
        gpu.push_frame(&image, i * 33_366_667).unwrap();
    }
    let mut times = Vec::with_capacity(frames as usize);
    let start = Instant::now();
    for i in 30..30 + frames {
        let t = Instant::now();
        gpu.push_frame(&image, i * 33_366_667).unwrap();
        times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    // Overlap: the last frame is still in flight, wait for it.
    gpu.set_overlap(false).unwrap();
    let total = start.elapsed().as_secs_f64() * 1000.0 / frames as f64;
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let pct = |p: f64| times[((times.len() - 1) as f64 * p) as usize];
    println!("GPU{}: {total:.2} ms/frame (median {:.2}, p90 {:.2}, max {:.2})", if overlap { " (overlap)" } else { "" }, pct(0.5), pct(0.9), pct(1.0));
    let st = gpu.stats();
    println!("last frame: convert {:.2} ms, fields + readback {:.2} ms", st.convert.as_secs_f64() * 1e3, st.decode.as_secs_f64() * 1e3);
    if let Some(kernels) = gpu.profile_field() {
        let sum: f64 = kernels.iter().map(|k| k.1).sum();
        let list: Vec<String> = kernels.iter().map(|(n, ms)| format!("{n} {ms:.2}")).collect();
        println!("GPU kernels per field (ms): {} (sum {sum:.2})", list.join(", "));
    }

    if std::env::var("CPU").as_deref() != Ok("0") {
        let mut cpu = Session::new(Default::default());
        for i in 0..10 {
            cpu.push_frame(&image, i * 33_366_667).unwrap();
        }
        let start = Instant::now();
        for i in 10..10 + frames {
            cpu.push_frame(&image, i * 33_366_667).unwrap();
        }
        println!("CPU: {:.2} ms/frame", start.elapsed().as_secs_f64() * 1000.0 / frames as f64);
    }
}
