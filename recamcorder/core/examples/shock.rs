//! What a hit does to a picture on the tape: raw RGBA fields, one after the other.
//!
//!   cargo run -p recam-core --example shock --profile gmod -- <in.rgb> <out.rgba> <knobs> <params> <strength> <fields> [time]
//!
//! `in.rgb` holds 754x480 pixels of 3 bytes. The hit comes with the tenth field.
//! Prints the time of the calm fields and of those that show the hit.

use rarvs_core::video::RgbFrame;
use recam_core::machine::Machine;
use recam_core::params;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let source = std::fs::read(&args[0]).unwrap();
    let mut machine = Machine::new(params::effective(&args[2], &args[3]).unwrap());
    let strength: f32 = args[4].parse().unwrap();
    let time: f32 = args.get(6).map_or(1.0, |v| v.parse().unwrap());
    let (mut out, mut calm, mut hit) = (Vec::new(), 0.0, 0.0);
    let fields: usize = args[5].parse().unwrap();
    let mut picture = RgbFrame::new(754, 480);
    for i in 0..fields {
        // The camera pans.
        for (row, from) in picture.data.chunks_exact_mut(754 * 3).zip(source.chunks_exact(754 * 3)) {
            row.copy_from_slice(from);
            row.rotate_left(i / 2 * 3 * 3);
        }
        if i == 10 {
            machine.hit(strength, time);
        }
        let t = Instant::now();
        let field = machine.process_field(&picture);
        *(if (10..20).contains(&i) { &mut hit } else { &mut calm }) += t.elapsed().as_secs_f64() * 1e3;
        out.extend_from_slice(&field.data);
    }
    println!("calm {:.2} ms, hit {:.2} ms per field", calm / (fields as f64 - 10.0), hit / 10.0);
    std::fs::write(&args[1], out).unwrap();
}
