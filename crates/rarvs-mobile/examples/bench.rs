//! Time per camera frame (conversion + two fields).
//! `cargo run --release -p rarvs-mobile --example bench`

use rarvs_mobile::session::{CameraImage, Plane, Session};

fn main() {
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
    let mut session = Session::new(Default::default());
    let frames = 150;
    let start = std::time::Instant::now();
    for i in 0..frames {
        session.push_frame(&image, i * 33_366_667).unwrap();
    }
    println!("{:.2} ms/frame", start.elapsed().as_secs_f64() * 1000.0 / frames as f64);
}
