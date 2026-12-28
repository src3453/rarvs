//! OSD の描画先: 乗算済みアルファの RGBA 画像と、それを映像に重ねる処理。
//! コンポジット信号など、方式ごとの信号へ重ねる処理は、[`Overlay::rows`] を読んで各方式のクレートが行う。

use crate::face::Mask;
use crate::markup::Rgba;
use rarvs_core::video::{LinearFrame, RgbFrame, RgbaFrame, VideoFrame};

/// 乗算済みアルファの RGBA (0..1) の画像
pub struct Overlay {
    pub(crate) w: usize,
    pub(crate) h: usize,
    pub(crate) data: Vec<[f32; 4]>,
    /// 描画済み範囲 (行) — 空なら None
    rows: Option<(usize, usize)>,
}

impl Overlay {
    pub fn new(w: usize, h: usize) -> Self {
        Self { w, h, data: vec![[0.0; 4]; w * h], rows: None }
    }

    /// 大きさ (幅, 高さ)
    pub fn size(&self) -> (usize, usize) {
        (self.w, self.h)
    }

    /// 描かれている行の番号と画素 (乗算済みアルファの RGBA)
    pub fn rows(&self) -> impl Iterator<Item = (usize, &[[f32; 4]])> {
        let (y0, y1) = self.rows.unwrap_or_default();
        (y0..y1).map(|y| (y, &self.data[y * self.w..(y + 1) * self.w]))
    }

    /// 何も描かれていないか
    pub fn is_empty(&self) -> bool {
        self.rows.is_none()
    }

    pub(crate) fn clear(&mut self) {
        if let Some((y0, y1)) = self.rows.take() {
            self.data[y0 * self.w..y1 * self.w].fill([0.0; 4]);
        }
    }

    /// `data` を直接書いたあと、全体を描画済みにする
    pub(crate) fn mark_all(&mut self) {
        self.rows = (self.h > 0).then_some((0, self.h));
    }

    fn touch(&mut self, y0: usize, y1: usize) {
        self.rows = Some(self.rows.map_or((y0, y1), |(a, b)| (a.min(y0), b.max(y1))));
    }

    /// 別の画像を (x, y) に重ねる (はみ出す分は切る)
    pub(crate) fn draw(&mut self, src: &Overlay, x: i32, y: i32, opacity: f32) {
        self.draw_until(src, x, y, opacity, i32::MAX);
    }

    /// 横の位置が `right` より左にある部分だけを重ねる
    pub(crate) fn draw_until(&mut self, src: &Overlay, x: i32, y: i32, opacity: f32, right: i32) {
        let Some((r0, r1)) = src.rows else { return };
        let ys = (y + r0 as i32).max(0)..(y + r1 as i32).min(self.h as i32);
        let xs = x.max(0)..(x + src.w as i32).min(self.w as i32).min(right);
        if ys.is_empty() || xs.is_empty() || opacity <= 0.0 {
            return;
        }
        self.touch(ys.start as usize, ys.end as usize);
        for py in ys {
            for px in xs.clone() {
                let s = src.data[(py - y) as usize * src.w + (px - x) as usize];
                let o = &mut self.data[py as usize * self.w + px as usize];
                let a = s[3] * opacity;
                for k in 0..4 {
                    o[k] = s[k] * opacity + o[k] * (1.0 - a);
                }
            }
        }
    }

    /// カバレッジマスクを (x, y) を原点として色 c で重ねる
    pub(crate) fn blit(&mut self, m: &Mask, x: i32, y: i32, c: Rgba) {
        if c.a <= 0.0 || m.w == 0 {
            return;
        }
        let (mx, my) = (x + m.x, y + m.y);
        let (w, h) = (self.w, self.h);
        let ys = my.max(0)..(my + m.h as i32).min(h as i32);
        let xs = mx.max(0)..(mx + m.w as i32).min(w as i32);
        if ys.is_empty() || xs.is_empty() {
            return;
        }
        self.touch(ys.start as usize, ys.end as usize);
        let ca = c.a.min(1.0);
        for py in ys {
            let mrow = &m.data[(py - my) as usize * m.w..][..m.w];
            for px in xs.clone() {
                let a = ca * mrow[(px - mx) as usize];
                if a <= 0.0 {
                    continue;
                }
                let o = &mut self.data[py as usize * w + px as usize];
                let src = [c.r * a, c.g * a, c.b * a, a];
                for k in 0..4 {
                    o[k] = src[k] + o[k] * (1.0 - a);
                }
            }
        }
    }

    pub(crate) fn fill(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: Rgba) {
        let (w, h) = (self.w, self.h);
        let (x0, x1) = (x0.clamp(0, w as i32) as usize, x1.clamp(0, w as i32) as usize);
        let (y0, y1) = (y0.clamp(0, h as i32) as usize, y1.clamp(0, h as i32) as usize);
        if x0 >= x1 || y0 >= y1 || c.a <= 0.0 {
            return;
        }
        self.touch(y0, y1);
        let a = c.a.min(1.0);
        let src = [c.r * a, c.g * a, c.b * a, a];
        for y in y0..y1 {
            for px in &mut self.data[y * w + x0..y * w + x1] {
                for k in 0..4 {
                    px[k] = src[k] + px[k] * (1.0 - a);
                }
            }
        }
    }

    /// エンコード前の画像に焼き込む
    pub fn burn_into(&self, frame: &mut VideoFrame, opacity: f32) {
        let Some((y0, y1)) = self.rows else { return };
        self.burn_lines_into(frame, opacity, (y0..y1).map(|y| (y, y)));
    }

    /// 行を選んで焼き込む。`lines` は (画像の行, OSD の行)
    pub fn burn_lines_into(&self, frame: &mut VideoFrame, opacity: f32, lines: impl Iterator<Item = (usize, usize)>) {
        let Some((y0, y1)) = self.rows else { return };
        let w = self.w;
        debug_assert_eq!((frame.width, frame.height), (w, self.h));
        for (to, y) in lines.filter(|(_, y)| (y0..y1).contains(y)) {
            let src = &self.data[y * w..(y + 1) * w];
            let dst = &mut frame.data[to * w * 3..(to + 1) * w * 3];
            for (o, px) in src.iter().zip(dst.chunks_exact_mut(3)) {
                let a = o[3] * opacity;
                if a <= 0.0 {
                    continue;
                }
                for k in 0..3 {
                    px[k] = px[k] * (1.0 - a) + o[k] * opacity;
                }
            }
        }
    }

    /// 8 bit の RGBA 画像に重ねる
    pub fn burn_into_rgba(&self, frame: &mut RgbaFrame, opacity: f32) {
        debug_assert_eq!((frame.width, frame.height), (self.w, self.h));
        self.burn_into_bytes::<4>(&mut frame.data, opacity);
    }

    /// 8 bit の RGB 画像に重ねる
    pub fn burn_into_rgb(&self, frame: &mut RgbFrame, opacity: f32) {
        debug_assert_eq!((frame.width, frame.height), (self.w, self.h));
        self.burn_into_bytes::<3>(&mut frame.data, opacity);
    }

    /// 1 画素 `N` バイト (先頭が R, G, B) の並びに重ねる。大きさは OSD と同じ
    pub fn burn_into_bytes<const N: usize>(&self, data: &mut [u8], opacity: f32) {
        self.blend::<u8, N>(data, opacity, |v, o, a| {
            let v = o + *v as f32 / 255.0 * (1.0 - a);
            (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
        });
    }

    /// シーンリニアの画像に重ねる。文字の色は、表示ガンマ 2.2 の値とみなす
    pub fn burn_into_linear(&self, frame: &mut LinearFrame, opacity: f32) {
        debug_assert_eq!((frame.width, frame.height), (self.w, self.h));
        self.blend::<f32, 3>(&mut frame.data, opacity, |v, o, a| (o + v.max(0.0).powf(1.0 / 2.2) * (1.0 - a)).powf(2.2));
    }

    /// `mix`: (元の値, 不透明度を掛けた OSD の値, アルファ) → 新しい値
    fn blend<T, const N: usize>(&self, data: &mut [T], opacity: f32, mix: impl Fn(&T, f32, f32) -> T) {
        for (y, src) in self.rows() {
            let dst = &mut data[y * self.w * N..(y + 1) * self.w * N];
            for (o, px) in src.iter().zip(dst.chunks_exact_mut(N)) {
                let a = (o[3] * opacity).clamp(0.0, 1.0);
                if a <= 0.0 {
                    continue;
                }
                for k in 0..3 {
                    px[k] = mix(&px[k], o[k] * opacity, a);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// どの形の画像にも同じ見た目で重なる
    #[test]
    fn blends_the_same_into_every_buffer() {
        let mut o = Overlay::new(2, 2);
        o.fill(1, 1, 2, 2, Rgba { r: 1.0, g: 0.5, b: 0.0, a: 0.5 });
        let (mut rgb, mut rgba) = (RgbFrame::new(2, 2), RgbaFrame::new(2, 2));
        rgb.data.fill(100);
        rgba.data.fill(100);
        let mut linear = LinearFrame::from_rgb(&rgb);
        o.burn_into_rgb(&mut rgb, 0.8);
        o.burn_into_rgba(&mut rgba, 0.8);
        o.burn_into_linear(&mut linear, 0.8);
        assert_eq!(rgb.data, [[100; 9].as_slice(), &[162, 111, 60]].concat());
        assert_eq!(rgba.data[12..], [162, 111, 60, 100]);
        assert!(linear.to_rgb().data.iter().zip(&rgb.data).all(|(a, b)| a.abs_diff(*b) <= 1));
    }
}
