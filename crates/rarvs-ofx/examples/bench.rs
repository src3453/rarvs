use std::time::Instant;

use rarvs_ffi::{Processor, display};
use rarvs_ntsc::params::Params;
use rarvs_ofx::params::{Values, build};

fn pattern(width: usize, height: usize) -> Vec<f32> {
    let mut px = vec![0.0f32; width * height * 4];
    for y in 0..height {
        for x in 0..width {
            let i = (y * width + x) * 4;
            let bars = (x * 8 / width) as u8;
            let level = [0.9, 0.1, 0.7, 0.3, 0.5, 0.2, 0.8, 0.4][bars.min(7) as usize];
            px[i] = level;
            px[i + 1] = level * 0.8;
            px[i + 2] = 1.0 - level;
            px[i + 3] = 1.0;
        }
    }
    px
}

/// Old plug-in path: transfer and process at the host resolution, letting the
/// FFI resize the linear frame to the simulation grid.
fn run_legacy(label: &str, w: usize, h: usize, params: Params) {
    let mut host = pattern(w, h);
    display::display_to_linear(&mut host);
    let mut proc = Processor::new(params, 30000, 1001).unwrap();
    let mut output = vec![0.0f32; host.len()];
    let _ = proc.process_rgba_f32(&host, &mut output, w, h, 1);
    let frames = 12;
    let start = Instant::now();
    for _ in 0..frames {
        proc.process_rgba_f32(&host, &mut output, w, h, 1).unwrap();
    }
    let ms = start.elapsed().as_secs_f64() * 1000.0 / frames as f64;
    println!(
        "{label:10} legacy {w}x{h:4} {ms:8.2} ms  {:6.2} fps",
        1000.0 / ms
    );
}

/// Current plug-in path: resize the display-referred host frame to the
/// simulation grid, transfer there, process, transfer, resize back.
fn run_plugin(label: &str, w: usize, h: usize, params: Params) {
    let host = pattern(w, h);
    let mut proc = Processor::new(params, 30000, 1001).unwrap();
    let (cw, ch) = proc.core_size();
    let mut core_input = vec![0.0f32; cw * ch * 4];
    let mut core_output = vec![0.0f32; cw * ch * 4];
    let mut output = vec![0.0f32; host.len()];

    for _ in 0..2 {
        display::resize_rgba_area(&host, w, h, &mut core_input, cw, ch);
        display::display_to_linear(&mut core_input);
        proc.process_rgba_f32(&core_input, &mut core_output, cw, ch, 1)
            .unwrap();
        display::linear_to_display(&mut core_output);
        display::resize_rgba_area(&core_output, cw, ch, &mut output, w, h);
    }

    let frames = 12;
    let start = Instant::now();
    for _ in 0..frames {
        display::resize_rgba_area(&host, w, h, &mut core_input, cw, ch);
        display::display_to_linear(&mut core_input);
        proc.process_rgba_f32(&core_input, &mut core_output, cw, ch, 1)
            .unwrap();
        display::linear_to_display(&mut core_output);
        display::resize_rgba_area(&core_output, cw, ch, &mut output, w, h);
    }
    let ms = start.elapsed().as_secs_f64() * 1000.0 / frames as f64;
    println!(
        "{label:10} plugin {w}x{h:4} {ms:8.2} ms  {:6.2} fps",
        1000.0 / ms
    );
}

fn main() {
    // Same parameter build as the OpenFX instance, so the timing reflects the
    // plug-in's default knob values rather than the raw `Params` defaults.
    let base = build(&Values::default()).unwrap();

    for (label, w, h) in [
        ("FullHD", 1920, 1080),
        ("HalfHD", 960, 540),
        ("720x480", 720, 480),
        ("480x270", 480, 270),
    ] {
        run_plugin(label, w, h, base.clone());
        run_legacy(label, w, h, base.clone());
    }
}
