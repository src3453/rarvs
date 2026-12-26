//! 特殊再生 (早送り・巻き戻し・スチル) の画面を PNG に出す。静止画を録画したテープとして扱う。
//!
//! cargo run -p rarvs-ntsc --release --example trick_play -- in.png out.png params.json cue|review|still [fields]
//!   in に --pattern を渡すとカラーバーを使う。params.json は `Params` の一部だけでよい

use rarvs_ntsc::tape::deck::{Deck, TapeMode, image_lines};
use rarvs_ntsc::{Params, Pipeline, RgbFrame};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, out, params, mode, ..] = &args[..] else { panic!("usage: in.png out.png params.json cue|review|still [fields]") };
    let params: Params = serde_json::from_str(&std::fs::read_to_string(params).unwrap()).unwrap();
    let fields: u64 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(60);
    let s = params.tv();
    let (w, h) = s.image_size();
    let src = if input == "--pattern" {
        rarvs_composite::pattern::color_bars(s)
    } else {
        let img = image::open(input).expect("open image").to_rgb8();
        RgbFrame::from_raw(w, h, image::imageops::resize(&img, w as u32, h as u32, image::imageops::FilterType::Triangle).into_raw()).unwrap()
    };
    let mut deck = Deck::new(1000.0, true);
    deck.set_mode(match mode.as_str() {
        "cue" => TapeMode::Cue,
        "review" => TapeMode::Review,
        "still" => TapeMode::Still,
        _ => panic!("mode: cue, review or still"),
    });
    let mut pipe = Pipeline::new(params.clone());
    for i in 0..fields {
        let parity = (i & 1) as u8;
        let mut scan = deck.step(&params.deck, s, parity, params.transport.head_switch_lines, params.seed);
        scan.tape.lines = image_lines(&scan.rows, parity);
        let mut frame = RgbFrame::new(w, h);
        for (row, q) in frame.data.chunks_exact_mut(w * 3).zip(&scan.tape.lines) {
            if let Some(q) = q {
                row.copy_from_slice(&src.data[q.line * w * 3..][..w * 3]);
            }
        }
        pipe.set_tape_scan(Some(scan.tape));
        pipe.process_field(&frame);
    }
    let o = pipe.output();
    let img = image::RgbaImage::from_raw(o.width as u32, o.height as u32, o.data.clone()).unwrap();
    image::imageops::resize(&img, o.height as u32 * 4 / 3, o.height as u32, image::imageops::FilterType::Triangle).save(out).unwrap();
}
