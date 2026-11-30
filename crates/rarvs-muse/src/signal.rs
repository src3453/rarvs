//! 伝送信号（16.2 MHz 標本、1 フレーム 1125 × 480）と画像の型、ファイル入出力。

use crate::format::{CLOCKS_PER_LINE, DECODED_HEIGHT, DECODED_WIDTH, Field, LINES_PER_FRAME};
use std::io::{self, Read, Write};

/// 1 フレーム分の伝送信号。値は 8 ビット符号値の尺度の f32（エンファシスで 0〜255 の外に出ることがある）。
#[derive(Clone, PartialEq)]
pub struct MuseFrame {
    /// ライン × クロックの行優先。`data[(line - 1) * 480 + (clock - 1)]`。
    pub data: Vec<f32>,
}

impl Default for MuseFrame {
    fn default() -> Self {
        Self { data: vec![crate::format::level::GRAY; LINES_PER_FRAME as usize * CLOCKS_PER_LINE as usize] }
    }
}

impl MuseFrame {
    /// ライン（1 始まり）の 480 標本。
    pub fn line(&self, line: u16) -> &[f32] {
        let s = (line as usize - 1) * CLOCKS_PER_LINE as usize;
        &self.data[s..s + CLOCKS_PER_LINE as usize]
    }

    /// ライン（1 始まり）の 480 標本（書き込み用）。
    pub fn line_mut(&mut self, line: u16) -> &mut [f32] {
        let s = (line as usize - 1) * CLOCKS_PER_LINE as usize;
        &mut self.data[s..s + CLOCKS_PER_LINE as usize]
    }

    /// (ライン, クロック)（いずれも 1 始まり）の値。
    pub fn at(&self, line: u16, clock: u16) -> f32 {
        self.line(line)[clock as usize - 1]
    }

    /// (ライン, クロック) に書く。
    pub fn set(&mut self, line: u16, clock: u16, v: f32) {
        self.line_mut(line)[clock as usize - 1] = v;
    }
}

/// museld の `muse-16` 形式（16.2 MHz、480 標本 / ライン、16 ビットリトルエンディアン）での書き出し方。
///
/// 規約では符号値 × 4 だが、エンファシスで符号値が負になることがあるので、`offset` を足して 0 未満を避ける。
/// museld はライン 1・2 とクランプラインから線形回帰でレベルを推定するので、オフセットは復号に影響しない。
#[derive(Debug, Clone, Copy)]
pub struct U16Format {
    /// 符号値 1 あたりの値。
    pub scale: f32,
    /// 符号値 0 の値。
    pub offset: f32,
}

impl Default for U16Format {
    fn default() -> Self {
        Self { scale: 4.0, offset: 512.0 }
    }
}

impl U16Format {
    /// フレームを書き出す。
    pub fn write_frame(&self, frame: &MuseFrame, w: &mut impl Write) -> io::Result<()> {
        let mut buf = Vec::with_capacity(frame.data.len() * 2);
        for &v in &frame.data {
            let u = (v * self.scale + self.offset).round().clamp(0.0, 65535.0) as u16;
            buf.extend_from_slice(&u.to_le_bytes());
        }
        w.write_all(&buf)
    }

    /// 1 フレーム分を読む。ファイル終端なら `None`。
    pub fn read_frame(&self, r: &mut impl Read) -> io::Result<Option<MuseFrame>> {
        let n = LINES_PER_FRAME as usize * CLOCKS_PER_LINE as usize;
        let mut buf = vec![0u8; n * 2];
        match r.read_exact(&mut buf) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
            Err(e) => return Err(e),
        }
        let data = buf
            .chunks_exact(2)
            .map(|b| (u16::from_le_bytes([b[0], b[1]]) as f32 - self.offset) / self.scale)
            .collect();
        Ok(Some(MuseFrame { data }))
    }
}

/// ガンマ補正済み R'G'B'（0〜1）の画像。MUSE の処理格子（48.6 MHz 相当、1122 × 1032）で持つ。
#[derive(Clone, PartialEq)]
pub struct Picture {
    /// 幅。
    pub width: usize,
    /// 高さ。
    pub height: usize,
    /// 行優先の画素。
    pub data: Vec<[f32; 3]>,
}

impl Picture {
    /// 一色で埋めた画像。
    pub fn filled(width: usize, height: usize, rgb: [f32; 3]) -> Self {
        Self { width, height, data: vec![rgb; width * height] }
    }

    /// MUSE 処理格子（1122 × 1032）の画像を関数から作る。引数は (列, 行)。
    pub fn from_fn(mut f: impl FnMut(usize, usize) -> [f32; 3]) -> Self {
        let mut data = Vec::with_capacity(DECODED_WIDTH * DECODED_HEIGHT);
        for y in 0..DECODED_HEIGHT {
            for x in 0..DECODED_WIDTH {
                data.push(f(x, y));
            }
        }
        Self { width: DECODED_WIDTH, height: DECODED_HEIGHT, data }
    }

    /// (列, 行) の画素。
    pub fn at(&self, x: usize, y: usize) -> [f32; 3] {
        self.data[y * self.width + x]
    }

    /// 双一次補間で任意の大きさに変換する（スタジオ解像度との変換などの前段用）。
    pub fn resize(&self, width: usize, height: usize) -> Picture {
        let mut out = Vec::with_capacity(width * height);
        let sx = self.width as f32 / width as f32;
        let sy = self.height as f32 / height as f32;
        for y in 0..height {
            let fy = ((y as f32 + 0.5) * sy - 0.5).clamp(0.0, (self.height - 1) as f32);
            let y0 = fy.floor() as usize;
            let y1 = (y0 + 1).min(self.height - 1);
            let wy = fy - y0 as f32;
            for x in 0..width {
                let fx = ((x as f32 + 0.5) * sx - 0.5).clamp(0.0, (self.width - 1) as f32);
                let x0 = fx.floor() as usize;
                let x1 = (x0 + 1).min(self.width - 1);
                let wx = fx - x0 as f32;
                let mut p = [0.0; 3];
                for (c, pc) in p.iter_mut().enumerate() {
                    let a = self.at(x0, y0)[c] * (1.0 - wx) + self.at(x1, y0)[c] * wx;
                    let b = self.at(x0, y1)[c] * (1.0 - wx) + self.at(x1, y1)[c] * wx;
                    *pc = a * (1.0 - wy) + b * wy;
                }
                out.push(p);
            }
        }
        Picture { width, height, data: out }
    }
}

/// フィールドの映像 `row`（0 始まり）が、処理格子の何行目に当たるか。
///
/// 第 1 フィールドを奇数行、第 2 フィールドを偶数行に置く。実信号を復号できている museld の配置に
/// 合わせた（TODO(spec): 規格の走査順と照合する）。C の `row` も同じ行に対応する（C は 4 ライン先行）。
pub const fn frame_row(field: Field, row: usize) -> usize {
    match field {
        Field::First => 2 * row + 1,
        Field::Second => 2 * row,
    }
}
