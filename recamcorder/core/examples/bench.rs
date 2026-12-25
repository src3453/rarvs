//! Time per field of the tape pipeline for a few thread counts. The simulation
//! has to stay well under 16.7 ms while the game uses the other cores.
//!
//!   cargo run -p recam-core --example bench --release

use rarvs_core::video::RgbFrame;
use rarvs_ffi::knobs::{Knobs, build};
use rarvs_ntsc::Pipeline;
use std::time::Instant;

fn main() {
    const FIELDS: usize = 120;
    for (name, knobs) in [
        ("VHS", Knobs::default()),
        ("VHS worn", Knobs { wear: 60.0, noise: 50.0, shake: 50.0, fade: 40.0, ..Knobs::default() }),
        ("DV", Knobs { format_index: 6, ..Knobs::default() }),
    ] {
        for threads in [2, 4, 6, 8] {
            let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
            let mut pipeline = Pipeline::new(build(&knobs).unwrap());
            let (w, h) = pipeline.input_size();
            let mut input = RgbFrame::new(w, h);
            for (i, v) in input.data.iter_mut().enumerate() {
                *v = ((i / 3 % w) * 255 / w) as u8 ^ ((i / 3 / w / 16) * 37 * (i % 3 + 1)) as u8;
            }
            let mut ms: Vec<f64> = (0..FIELDS)
                .map(|_| {
                    let t = Instant::now();
                    pool.install(|| {
                        pipeline.process_field(&input);
                    });
                    t.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            ms.sort_by(f64::total_cmp);
            println!("{name:9} {threads} threads: median {:.2} ms, 95% {:.2} ms", ms[FIELDS / 2], ms[FIELDS * 95 / 100]);
        }
    }
}
