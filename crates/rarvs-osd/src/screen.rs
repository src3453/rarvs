//! OSD を描く画面。テレビ方式の代わりに、大きさ・画素の縦横比・更新の速さだけを決める。

use rarvs_core::timecode::TimecodeRate;
use rarvs_core::timing::{NTSC, Standard};

/// 文字の大きさの基準にする画面の行数
const LINES: f32 = 480.0;

/// 画面 1 つの形と速さ。NTSC / PAL は [`Standard`] から、ほかは [`Screen::interlaced`] か [`Screen::progressive`] で作る
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub width: usize,
    pub height: usize,
    /// 画面上の正方形 1 つが何画素幅になるか (高さ 1 行 = 1 単位)
    pub sample_aspect: f32,
    /// 1 秒に更新する回数。インターレースではフィールド周波数
    pub rate: f32,
    /// 1 フレームの更新回数 (インターレースなら 2)
    pub fields: u32,
    pub timecode: TimecodeRate,
    /// 大きさ・縁取りの太さなどに掛ける整数。480 行くらいの画面で 1、1080 行で 2。
    /// 整数なので、大きな画面でもドットの大きさがそろう
    pub scale: u32,
    /// 画素で決める横の長さ (縁取り・影・余白) に、`scale` のほかに掛ける倍率
    pub pixel: f32,
    /// マークアップの `<pos=X,Y>` の座標の範囲
    pub markup_size: (usize, usize),
}

impl Screen {
    /// `field_rate`: 1 秒のフィールド数。2 フィールドで 1 フレーム
    pub fn interlaced(width: usize, height: usize, aspect: (u32, u32), field_rate: f32) -> Self {
        Self::new(width, height, aspect, field_rate, 2)
    }

    pub fn progressive(width: usize, height: usize, aspect: (u32, u32), frame_rate: f32) -> Self {
        Self::new(width, height, aspect, frame_rate, 1)
    }

    fn new(width: usize, height: usize, aspect: (u32, u32), rate: f32, fields: u32) -> Self {
        let scale = (height as f32 / LINES).round().max(1.0) as u32;
        Self {
            width,
            height,
            sample_aspect: 1.0,
            rate,
            fields,
            timecode: TimecodeRate::new(rate / fields as f32),
            scale,
            pixel: 1.0,
            markup_size: NTSC.image_size(),
        }
        .with_aspect(aspect)
    }

    /// 同じ画素のまま、表示する縦横比を変える (16:9 の DVD など)
    pub fn with_aspect(self, (w, h): (u32, u32)) -> Self {
        let sample_aspect = self.width as f32 / (self.height as f32 * w as f32 / h as f32);
        Self { sample_aspect, pixel: sample_aspect / NTSC.sample_aspect(), ..self }
    }

    /// 基準の画面の画素数で決めた長さ (横, 縦) [この画面の画素]
    pub(crate) fn pixels(&self, v: u32) -> (u32, u32) {
        let y = v * self.scale;
        ((y as f32 * self.pixel).round() as u32, y)
    }

    /// 更新 `index` 回目がフレームの何番目のフィールドか
    pub(crate) fn field(&self, index: u64) -> u8 {
        (index % self.fields.max(1) as u64) as u8
    }
}

impl From<&Standard> for Screen {
    fn from(s: &Standard) -> Self {
        let (width, height) = s.image_size();
        Self {
            width,
            height,
            sample_aspect: s.sample_aspect(),
            rate: s.field_rate,
            fields: 2,
            timecode: s.into(),
            scale: 1,
            pixel: 1.0,
            markup_size: (width, height),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rarvs_core::timing::PAL;

    /// 縦横比を指定し直しても、もとの方式と同じ形になる
    #[test]
    fn standards_and_other_screens_agree() {
        for std in [&NTSC, &PAL] {
            let (s, (w, h)) = (Screen::from(std), std.image_size());
            let made = Screen::interlaced(w, h, (4, 3), std.field_rate);
            assert_eq!((made.sample_aspect, made.scale, made.fields, made.timecode), (s.sample_aspect, 1, 2, s.timecode));
            assert_eq!(made.pixels(2), s.pixels(2));
        }
        let hd = Screen::progressive(1920, 1080, (16, 9), 24.0);
        assert_eq!((hd.sample_aspect, hd.scale, hd.field(5)), (1.0, 2, 0));
    }
}
