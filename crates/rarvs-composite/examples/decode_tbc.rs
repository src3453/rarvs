//! ld-decode / vhs-decode 形式の NTSC 4fsc `.tbc` (u16 LE, 910×263/フィールド) を受像機デコーダに通して
//! PPM に書き出す動作確認用ツール。
//!
//! 使い方: decode_tbc <file.tbc> <最初のフィールド> <フィールド数> <出力.ppm>
//! 出力は最後に描いたフレーム。

use rarvs_composite::decoder::Decoder;
use rarvs_composite::params::DecoderParams;
use rarvs_composite::timing::NTSC;
use rarvs_composite::{Field, RgbaFrame};
use std::io::{Read, Seek, SeekFrom, Write};

const W: usize = 910;
const H: usize = 263;
// ld-decode の 16bit レベル (0 IRE = 15360, 1 IRE = 358.4)
const BLANK16: f32 = 15360.0;
const PER_IRE: f32 = 358.4;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (path, first, count, out_path) = (&a[1], a[2].parse::<u64>().unwrap(), a[3].parse::<u64>().unwrap(), &a[4]);
    let mut f = std::fs::File::open(path).unwrap();

    // TBC の連続ライン列 (フレーム内ライン番号は 1 始まり、第 1 フィールドの idx0 = line 1、第 2 は idx0 = line 264)。
    // 先頭は偶数フィールド (isFirstField) から始めること。
    let first = first & !1;
    let n_fields = count + 2;
    let mut buf = vec![0u8; W * H * 2];
    let nominal = NTSC.frame_total_lines as u64;
    let mut stream: Vec<Option<Vec<f32>>> = vec![None; ((count / 2 + 2) * nominal) as usize];
    for k in 0..n_fields {
        f.seek(SeekFrom::Start((first + k) * (W * H * 2) as u64)).unwrap();
        if f.read_exact(&mut buf).is_err() {
            break;
        }
        let (frame, parity) = (k / 2, (k & 1) as usize);
        let base = frame * nominal + if parity == 0 { 0 } else { 263 };
        for l in 0..H {
            let idx = (base + l as u64) as usize;
            if idx >= stream.len() {
                break;
            }
            let row: Vec<f32> = buf[l * W * 2..(l + 1) * W * 2]
                .chunks_exact(2)
                .map(|b| (u16::from_le_bytes([b[0], b[1]]) as f32 - BLANK16) / PER_IRE)
                .collect();
            stream[idx] = Some(row);
        }
    }

    let std = &NTSC;
    let mut dec = Decoder::new(std);
    let p = DecoderParams::default();
    let (w, h) = std.image_size();
    let mut out = RgbaFrame::new(w, h);
    for k in 0..count {
        let mut field = Field::new(std);
        field.set_index(k);
        for r in 0..field.lines() {
            let s = field.stream_line(r) as usize;
            if let Some(Some(row)) = stream.get(s) {
                field.line_mut(r).copy_from_slice(row);
            }
        }
        dec.decode_field(&field, &p, false, &mut out);
    }
    let mut o = std::fs::File::create(out_path).unwrap();
    write!(o, "P6\n{w} {h}\n255\n").unwrap();
    let rgb: Vec<u8> = out.data.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    o.write_all(&rgb).unwrap();
}
