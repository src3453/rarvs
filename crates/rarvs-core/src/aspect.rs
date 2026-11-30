//! 最終表示の画面の縦横比 (4:3 / 16:9) への変換。
//!
//! 経路ごとの出力は、そのまま表示したときの縦横比 ([`ScreenAspect::Native`]) か、
//! 指定した 4:3 / 16:9 に変換して表示する。変換方法は
//! [`AspectMode::Stretch`] (アナモルフィックに引き伸ばす) と
//! [`AspectMode::Fit`] (縦横比を保ち、余白を黒くする = レターボックス / ピラーボックス) の 2 つ。
//!
//! 変換後の画素は正方画素として扱う (幅 = 高さ × 縦横比、偶数)。出力が正方画素でない
//! 経路 (NTSC 754×480、MUSE 1122×1032 など) では、`Native` のときだけ元の画素のまま返し、
//! 表示側 (キャンバスの CSS・ffmpeg の `aspect`) が縦横比を反映する。

use crate::video::RgbaFrame;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

pub const FOUR_THREE: (u32, u32) = (4, 3);
pub const SIXTEEN_NINE: (u32, u32) = (16, 9);

/// 最終画面の縦横比。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenAspect {
    /// 経路の出力をそのまま表示する (VHS / NTSC・VCD・LD は 4:3、MUSE / W-VHS は 16:9、16:9 の DVD は 16:9)
    #[default]
    Native,
    FourThree,
    SixteenNine,
}

impl ScreenAspect {
    /// 指定した縦横比。`Native` なら `None`
    pub const fn ratio(self) -> Option<(u32, u32)> {
        match self {
            Self::Native => None,
            Self::FourThree => Some(FOUR_THREE),
            Self::SixteenNine => Some(SIXTEEN_NINE),
        }
    }
}

/// 4:3 / 16:9 への変換方法。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AspectMode {
    /// 画面いっぱいに引き伸ばす (アナモルフィック)。16:9 テレビで 4:3 素材を広げるのと同じ
    #[default]
    Stretch,
    /// 縦横比を保って収める。余白は黒 (4:3 テレビで 16:9 素材を見たときのレターボックス)
    Fit,
}

/// 変換の結果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Conversion {
    /// 変換後の画面の縦横比 (表示に使う)
    pub aspect: (u32, u32),
    /// `out` に変換したフレームを書いたか。false なら入力フレームをそのまま使う
    pub converted: bool,
}

impl Conversion {
    /// 表示に使うフレーム (変換していなければ入力)
    pub fn frame<'a>(&self, src: &'a RgbaFrame, out: &'a RgbaFrame) -> &'a RgbaFrame {
        if self.converted { out } else { src }
    }
}

/// `src` を `target` の縦横比へ変換する。`src_aspect` は入力の表示縦横比
/// (画素の縦横比ではなく、画面としての縦横比)。
///
/// `target = Native`、または入力の縦横比が変換先と同じなら変換しない
/// (`Conversion::converted = false`)。変換したときの `out` は正方画素で、
/// 幅 = 高さ × 変換先の縦横比 (偶数)、高さは入力と同じ。
pub fn convert(
    src: &RgbaFrame,
    src_aspect: (u32, u32),
    target: ScreenAspect,
    mode: AspectMode,
    out: &mut RgbaFrame,
) -> Conversion {
    convert_raw(
        &src.data, src.width, src.height, src_aspect, target, mode, out,
    )
}

/// [`convert`] の生 RGBA 版。
pub fn convert_raw(
    src: &[u8],
    src_w: usize,
    src_h: usize,
    src_aspect: (u32, u32),
    target: ScreenAspect,
    mode: AspectMode,
    out: &mut RgbaFrame,
) -> Conversion {
    let (tw, th) = target.ratio().unwrap_or(src_aspect);
    if same_aspect(tw, th, src_aspect) {
        return Conversion {
            aspect: (tw, th),
            converted: false,
        };
    }
    let (ow, oh) = converted_size(src_w, src_h, src_aspect, target)
        .expect("縦横比が違えば変換後の大きさはある");
    let inset = if mode == AspectMode::Fit {
        fitted_rect(ow, oh, src_aspect)
    } else {
        (0, 0, ow, oh)
    };
    if out.width != ow || out.height != oh {
        *out = RgbaFrame::new(ow, oh);
    }
    let (ox, oy, cw, ch) = inset;
    let xscale = src_w as f32 / cw as f32;
    let yscale = src_h as f32 / ch as f32;
    out.data
        .par_chunks_mut(ow * 4)
        .enumerate()
        .for_each(|(y, row)| {
            let inside_y = y >= oy && y < oy + ch;
            let sy = (y as f32 + 0.5 - oy as f32) * yscale - 0.5;
            for x in 0..ow {
                let p = &mut row[x * 4..x * 4 + 4];
                if !inside_y || x < ox || x >= ox + cw {
                    p.copy_from_slice(&[0, 0, 0, 255]);
                    continue;
                }
                let sx = (x as f32 + 0.5 - ox as f32) * xscale - 0.5;
                let px = bilinear(src, src_w, src_h, sx, sy);
                p.copy_from_slice(&px);
            }
        });
    Conversion {
        aspect: (tw, th),
        converted: true,
    }
}

/// 変換後のフレームの大きさ。変換が不要 (元の縦横比と同じ) なら `None`。
pub fn converted_size(
    _src_w: usize,
    src_h: usize,
    src_aspect: (u32, u32),
    target: ScreenAspect,
) -> Option<(usize, usize)> {
    let (tw, th) = target.ratio().unwrap_or(src_aspect);
    if same_aspect(tw, th, src_aspect) {
        return None;
    }
    let h = src_h.max(1);
    let w = (h as u64 * tw as u64 + th as u64 / 2) / th as u64;
    Some(((w as usize + 1) & !1, h))
}

fn same_aspect(aw: u32, ah: u32, (bw, bh): (u32, u32)) -> bool {
    aw as u64 * bh as u64 == bw as u64 * ah as u64
}

/// 縦横比を保って `ow × oh` に収めたときの (x, y, 幅, 高さ)。
fn fitted_rect(ow: usize, oh: usize, (aw, ah): (u32, u32)) -> (usize, usize, usize, usize) {
    let src = aw as f32 / ah as f32;
    let dst = ow as f32 / oh as f32;
    let (cw, ch) = if src > dst {
        (ow, ((ow as f32 / src).round() as usize).clamp(1, oh))
    } else {
        (((oh as f32 * src).round() as usize).clamp(1, ow), oh)
    };
    ((ow - cw) / 2, (oh - ch) / 2, cw, ch)
}

fn bilinear(src: &[u8], w: usize, h: usize, x: f32, y: f32) -> [u8; 4] {
    let x = x.clamp(0.0, w as f32 - 1.0);
    let y = y.clamp(0.0, h as f32 - 1.0);
    let x0 = x.floor() as usize;
    let y0 = y.floor() as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let tx = x - x0 as f32;
    let ty = y - y0 as f32;
    let mut out = [0u8; 4];
    for c in 0..4 {
        let p = |xx: usize, yy: usize| src[(yy * w + xx) * 4 + c] as f32;
        let top = p(x0, y0) + (p(x1, y0) - p(x0, y0)) * tx;
        let bot = p(x0, y1) + (p(x1, y1) - p(x0, y1)) * tx;
        out[c] = (top + (bot - top) * ty).round().clamp(0.0, 255.0) as u8;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 左が黒、右が白の 4:3 画像。
    fn ramp(w: usize, h: usize) -> RgbaFrame {
        let mut f = RgbaFrame::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let v = (x * 255 / w) as u8;
                let i = (y * w + x) * 4;
                f.data[i..i + 4].copy_from_slice(&[v, v, v, 255]);
            }
        }
        f
    }

    fn pixel(f: &RgbaFrame, x: usize, y: usize) -> [u8; 4] {
        f.data[(y * f.width + x) * 4..(y * f.width + x) * 4 + 4]
            .try_into()
            .unwrap()
    }

    #[test]
    fn native_is_a_noop_and_reports_the_source_aspect() {
        let src = ramp(64, 48);
        let mut out = RgbaFrame::new(0, 0);
        let c = convert(
            &src,
            SIXTEEN_NINE,
            ScreenAspect::Native,
            AspectMode::Stretch,
            &mut out,
        );
        assert!(!c.converted);
        assert_eq!(c.aspect, SIXTEEN_NINE);
        assert_eq!(c.frame(&src, &out).width, 64);
    }

    #[test]
    fn stretch_4_3_to_16_9_fills_the_frame() {
        let src = ramp(64, 48);
        let mut out = RgbaFrame::new(0, 0);
        let c = convert(
            &src,
            FOUR_THREE,
            ScreenAspect::SixteenNine,
            AspectMode::Stretch,
            &mut out,
        );
        assert!(c.converted);
        assert_eq!(c.aspect, SIXTEEN_NINE);
        assert_eq!((out.width, out.height), (86, 48));
        // 引き伸ばしても左右の端は元の端の色のまま (黒帯は入らない)
        assert!(pixel(&out, 0, 24)[0] < 8);
        assert!(pixel(&out, out.width - 1, 24)[0] > 247);
    }

    #[test]
    fn fit_letterboxes_16_9_on_4_3() {
        let src = ramp(86, 48); // 16:9 の素材
        let mut out = RgbaFrame::new(0, 0);
        let c = convert(
            &src,
            SIXTEEN_NINE,
            ScreenAspect::FourThree,
            AspectMode::Fit,
            &mut out,
        );
        assert!(c.converted);
        assert_eq!(c.aspect, FOUR_THREE);
        assert_eq!((out.width, out.height), (64, 48));
        // 上下 12 ライン (48 - 36 = 12) は黒、中央は映像
        assert_eq!(pixel(&out, 32, 0), [0, 0, 0, 255]);
        assert_eq!(pixel(&out, 32, 5), [0, 0, 0, 255]);
        assert!(pixel(&out, 32, 24)[0] > 8);
        assert_eq!(pixel(&out, 32, 47), [0, 0, 0, 255]);
    }

    #[test]
    fn fit_pillarboxes_4_3_on_16_9() {
        let src = ramp(64, 48);
        let mut out = RgbaFrame::new(0, 0);
        let c = convert(
            &src,
            FOUR_THREE,
            ScreenAspect::SixteenNine,
            AspectMode::Fit,
            &mut out,
        );
        assert!(c.converted);
        assert_eq!((out.width, out.height), (86, 48));
        // 左右 11 画素は黒、中央は映像
        assert_eq!(pixel(&out, 0, 24), [0, 0, 0, 255]);
        assert_eq!(pixel(&out, 10, 24), [0, 0, 0, 255]);
        assert!(pixel(&out, 43, 24)[0] > 8);
        assert_eq!(pixel(&out, 85, 24), [0, 0, 0, 255]);
    }
}
