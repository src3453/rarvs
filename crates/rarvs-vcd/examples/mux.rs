//! MPEG-1 ES を Video CD の System ストリームとセクター列にする開発用ツール。
//!
//! ```text
//! cargo run -p rarvs-vcd --example mux -- .tmp/vcd_b2.m1v .tmp/vcd.mpg .tmp/vcd.bin
//! ffmpeg -f mpeg -i .tmp/vcd.mpg -f null -
//! ```

use rarvs_vcd::{Disc, Muxer};

fn main() {
    let mut args = std::env::args().skip(1);
    let src = args.next().expect("input ES");
    let mpg = args.next().unwrap_or_else(|| ".tmp/vcd.mpg".into());
    let bin = args.next().unwrap_or_else(|| ".tmp/vcd.bin".into());
    let es = std::fs::read(&src).expect("read ES");
    let starts = picture_starts(&es);
    let mut mux = Muxer::new();
    let mut stream = Vec::new();
    for (i, &start) in starts.iter().enumerate() {
        let end = starts.get(i + 1).copied().unwrap_or(es.len());
        let frame = &es[start..end];
        let ticks = 90_000 * 1001 / 30_000;
        let pts = temporal(frame) as u64 * ticks;
        let dts = i as u64 * ticks;
        stream.extend(mux.mux_video(pts, Some(dts), frame));
    }
    let disc = Disc::sectorize(&stream);
    std::fs::write(&mpg, &stream).unwrap();
    std::fs::write(&bin, disc.raw()).unwrap();
    eprintln!(
        "{} frames, {} bytes system, {} sectors -> {mpg}, {bin}",
        starts.len(),
        stream.len(),
        disc.sector_count()
    );
}

/// ピクチャヘッダの temporal_reference (表示順、mod 1024)。
fn temporal(frame: &[u8]) -> u32 {
    let at = frame
        .windows(4)
        .position(|w| w[0] == 0 && w[1] == 0 && w[2] == 1 && w[3] == 0)
        .map(|p| p + 4)
        .unwrap_or(0);
    if at + 2 <= frame.len() {
        ((frame[at] as u32) << 2) | ((frame[at + 1] as u32) >> 6)
    } else {
        0
    }
}

fn picture_starts(es: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 <= es.len() {
        if es[i] == 0 && es[i + 1] == 0 && es[i + 2] == 1 && es[i + 3] == 0 {
            out.push(if out.is_empty() { 0 } else { i });
            i += 4;
        } else {
            i += 1;
        }
    }
    out
}
