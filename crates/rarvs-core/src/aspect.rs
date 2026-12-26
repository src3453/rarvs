//! 最終表示の画面の縦横比 (4:3 / 16:9) への変換。
//!
//! 経路ごとの出力は、そのまま表示したときの縦横比 ([`ScreenAspect::Native`]) か、
//! 指定した 4:3 / 16:9 に変換して表示する。変換方法は
//! [`AspectMode::Stretch`] (アナモルフィックに引き伸ばす)、
//! [`AspectMode::Fit`] (縦横比を保ち、余白を帯にする = レターボックス / ピラーボックス)、
//! [`AspectMode::Crop`] (縦横比を保ち、はみ出す部分を切り落とす) の 3 つ。
//! 帯は [`BarParams`] の色か、映像をぼかしたもの ([`Backdrop`]) で塗る。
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
    /// 縦横比を保って収める。余白は [`BarParams`] で塗る (4:3 テレビで 16:9 素材を見たときのレターボックス)
    Fit,
    /// 縦横比を保って画面を覆い、はみ出す部分を中央から均等に切り落とす
    /// (16:9 → 4:3 は左右、4:3 → 16:9 は上下)
    Crop,
}

/// 帯 (レターボックス / ピラーボックス) の塗り方。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BarFill {
    /// 単色
    #[default]
    Color,
    /// 同じ映像を画面いっぱいに広げてぼかしたもの
    Blur,
}

/// 帯の色 (sRGB)。設定では `#rrggbb` と書く。読めない値は黒にする
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub struct BarColor(pub [u8; 3]);

impl From<String> for BarColor {
    fn from(s: String) -> Self {
        let hex = s.trim().trim_start_matches('#');
        let v = if hex.len() == 6 { u32::from_str_radix(hex, 16).unwrap_or(0) } else { 0 };
        Self([(v >> 16) as u8, (v >> 8) as u8, v as u8])
    }
}

impl From<BarColor> for String {
    fn from(BarColor([r, g, b]): BarColor) -> Self {
        format!("#{r:02x}{g:02x}{b:02x}")
    }
}

/// Rec.709 の輝度の係数
const LUMA: [f32; 3] = [0.213, 0.715, 0.072];

/// 帯の見た目。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BarParams {
    pub fill: BarFill,
    pub color: BarColor,
    /// ぼかしの標準偏差 [画面の高さに対する %]
    pub blur_pct: f32,
    /// ぼかした映像の明るさ (1 = 元のまま)
    pub brightness: f32,
    /// ぼかした映像の彩度 (0 = 白黒、1 = 元のまま)
    pub saturation: f32,
    /// ぼかした映像の色相の回転 [°]
    pub hue_deg: f32,
    /// ぼかした映像の色温度 (-1 = 青、1 = 赤)
    pub color_temp: f32,
}

/// RGB に掛ける 3×3 の行列
pub type Matrix3 = [[f32; 3]; 3];

impl Default for BarParams {
    fn default() -> Self {
        Self {
            fill: BarFill::Color,
            color: BarColor::default(),
            blur_pct: 4.0,
            brightness: 0.6,
            saturation: 1.0,
            hue_deg: 0.0,
            color_temp: 0.0,
        }
    }
}

impl BarParams {
    /// 範囲に収めたぼかしの標準偏差 [画面の高さに対する割合]
    pub fn sigma(&self) -> f32 {
        self.blur_pct.clamp(0.5, 10.0) / 100.0
    }

    /// 範囲に収めた明るさ
    pub fn gain(&self) -> f32 {
        self.brightness.clamp(0.0, 1.5)
    }

    /// 色温度で R, G, B に掛ける倍率
    pub fn temp_gains(&self) -> [f32; 3] {
        let t = self.color_temp.clamp(-1.0, 1.0) * 0.4;
        [1.0 + t, 1.0, 1.0 - t]
    }

    /// 色相を回す行列 (輝度は保つ)
    pub fn hue_matrix(&self) -> Matrix3 {
        let (s, c) = self.hue_deg.to_radians().sin_cos();
        let [r, g, b] = LUMA;
        [
            [r + c * (1.0 - r) - s * r, g - c * g - s * g, b - c * b + s * (1.0 - b)],
            [r - c * r + s * 0.143, g + c * (1.0 - g) + s * 0.140, b - c * b - s * 0.283],
            [r - c * r - s * (1.0 - r), g - c * g + s * g, b + c * (1.0 - b) + s * b],
        ]
    }

    /// 彩度を変える行列 (輝度は保つ)
    pub fn saturation_matrix(&self) -> Matrix3 {
        let k = self.saturation.clamp(0.0, 2.0);
        std::array::from_fn(|i| std::array::from_fn(|j| LUMA[j] * (1.0 - k) + if i == j { k } else { 0.0 }))
    }

    /// ぼかした映像に掛ける、色相・彩度・色温度と明るさ `gain` をまとめた行列
    pub fn tone(&self, gain: f32) -> Matrix3 {
        let (hue, sat, temp) = (self.hue_matrix(), self.saturation_matrix(), self.temp_gains());
        std::array::from_fn(|i| {
            std::array::from_fn(|j| (0..3).map(|k| sat[i][k] * hue[k][j]).sum::<f32>() * temp[i] * gain)
        })
    }
}

/// 最終画面への変換の設定。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScreenParams {
    pub target: ScreenAspect,
    pub mode: AspectMode,
    pub bars: BarParams,
}

/// 帯に敷く、画面いっぱいに広げてぼかした映像。大きくぼかすので小さい画像で持つ。
pub struct Backdrop {
    w: usize,
    h: usize,
    px: Vec<[f32; 3]>,
}

impl Backdrop {
    /// ぼかす画像の高さ [画素]
    pub const HEIGHT: usize = 120;

    /// 縦横比 `dst_aspect` の画面を、縦横比を保った映像 (`src_w × src_h`、表示の縦横比 `src_aspect`)
    /// で覆ってぼかす。`pixel(x, y)` は映像の画素。`sigma` は画面の高さに対する割合、`tone` は画素に掛ける行列 ([`BarParams::tone`])
    pub fn new(
        (src_w, src_h): (usize, usize),
        src_aspect: f32,
        dst_aspect: f32,
        sigma: f32,
        tone: Matrix3,
        pixel: impl Fn(usize, usize) -> [f32; 3] + Sync,
    ) -> Self {
        let h = Self::HEIGHT;
        let w = ((h as f32 * dst_aspect).round() as usize).max(1);
        // 映像のうち画面に入る範囲 (幅・高さの割合)
        let used_w = (dst_aspect / src_aspect).min(1.0) * src_w as f32;
        let used_h = (src_aspect / dst_aspect).min(1.0) * src_h as f32;
        let (x0, y0) = ((src_w as f32 - used_w) / 2.0, (src_h as f32 - used_h) / 2.0);
        // 1 画素に入る範囲から何点取って平均するか
        let taps = |used: f32, n: usize| ((used / n as f32).ceil() as usize).clamp(1, 8);
        let (nx, ny) = (taps(used_w, w), taps(used_h, h));
        let k = 1.0 / (nx * ny) as f32;
        let mut px = vec![[0f32; 3]; w * h];
        px.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for (x, out) in row.iter_mut().enumerate() {
                for j in 0..ny {
                    let v = (y as f32 + (j as f32 + 0.5) / ny as f32) / h as f32;
                    let sy = ((y0 + v * used_h) as usize).min(src_h - 1);
                    for i in 0..nx {
                        let u = (x as f32 + (i as f32 + 0.5) / nx as f32) / w as f32;
                        let sx = ((x0 + u * used_w) as usize).min(src_w - 1);
                        let p = pixel(sx, sy);
                        for c in 0..3 {
                            out[c] += p[c] * k;
                        }
                    }
                }
            }
        });
        // 縦横に分けたガウスぼかし (端の外は端の画素)
        let sigma = (sigma * h as f32).max(0.1);
        let radius = (sigma * 3.0).ceil() as usize;
        let mut kernel: Vec<f32> = (0..=2 * radius)
            .map(|i| (-0.5 * ((i as f32 - radius as f32) / sigma).powi(2)).exp())
            .collect();
        let sum: f32 = kernel.iter().sum();
        kernel.iter_mut().for_each(|k| *k /= sum);
        let blur = |src: &[[f32; 3]], vertical: bool| {
            let mut out = vec![[0f32; 3]; w * h];
            out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
                for (x, out) in row.iter_mut().enumerate() {
                    for (i, k) in kernel.iter().enumerate() {
                        let at = |p: usize, n: usize| (p + i).saturating_sub(radius).min(n - 1);
                        let p = if vertical { src[at(y, h) * w + x] } else { src[y * w + at(x, w)] };
                        for c in 0..3 {
                            out[c] += p[c] * k;
                        }
                    }
                }
            });
            out
        };
        let mut px = blur(&blur(&px, false), true);
        for p in &mut px {
            *p = tone.map(|m| (m[0] * p[0] + m[1] * p[1] + m[2] * p[2]).max(0.0));
        }
        Self { w, h, px }
    }

    /// 画面の位置 (`u`, `v` は 0..1) の色
    pub fn sample(&self, u: f32, v: f32) -> [f32; 3] {
        let x = (u * self.w as f32 - 0.5).clamp(0.0, self.w as f32 - 1.0);
        let y = (v * self.h as f32 - 0.5).clamp(0.0, self.h as f32 - 1.0);
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (tx, ty) = (x - x0 as f32, y - y0 as f32);
        let p = |x: usize, y: usize| self.px[y * self.w + x];
        std::array::from_fn(|c| {
            let top = p(x0, y0)[c] + (p(x1, y0)[c] - p(x0, y0)[c]) * tx;
            let bot = p(x0, y1)[c] + (p(x1, y1)[c] - p(x0, y1)[c]) * tx;
            top + (bot - top) * ty
        })
    }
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

/// `src` を `screen.target` の縦横比へ変換する。`src_aspect` は入力の表示縦横比
/// (画素の縦横比ではなく、画面としての縦横比)。
///
/// `screen.target = Native`、または入力の縦横比が変換先と同じなら変換しない
/// (`Conversion::converted = false`)。変換したときの `out` は正方画素で、
/// 幅 = 高さ × 変換先の縦横比 (偶数)、高さは入力と同じ。
pub fn convert(
    src: &RgbaFrame,
    src_aspect: (u32, u32),
    screen: ScreenParams,
    out: &mut RgbaFrame,
) -> Conversion {
    convert_raw(&src.data, src.width, src.height, src_aspect, screen, out)
}

/// [`convert`] の生 RGBA 版。
pub fn convert_raw(
    src: &[u8],
    src_w: usize,
    src_h: usize,
    src_aspect: (u32, u32),
    screen: ScreenParams,
    out: &mut RgbaFrame,
) -> Conversion {
    let ScreenParams { target, mode, bars } = screen;
    let (tw, th) = target.ratio().unwrap_or(src_aspect);
    if same_aspect(tw, th, src_aspect) {
        return Conversion {
            aspect: (tw, th),
            converted: false,
        };
    }
    let (ow, oh) = converted_size(src_w, src_h, src_aspect, target)
        .expect("縦横比が違えば変換後の大きさはある");
    if out.width != ow || out.height != oh {
        *out = RgbaFrame::new(ow, oh);
    }
    // 映像を置く範囲 (画面からはみ出してもよい)
    let (ox, oy, cw, ch) = match mode {
        AspectMode::Stretch => (0.0, 0.0, ow as f32, oh as f32),
        AspectMode::Fit => {
            let (x, y, w, h) = fitted_rect(ow, oh, src_aspect);
            (x as f32, y as f32, w as f32, h as f32)
        }
        AspectMode::Crop => covering_rect(ow, oh, src_aspect),
    };
    let ratio = |(w, h): (u32, u32)| w as f32 / h as f32;
    let backdrop = (mode == AspectMode::Fit && bars.fill == BarFill::Blur).then(|| {
        Backdrop::new(
            (src_w, src_h),
            ratio(src_aspect),
            ratio((tw, th)),
            bars.sigma(),
            bars.tone(bars.gain()),
            |x, y| std::array::from_fn(|c| src[(y * src_w + x) * 4 + c] as f32),
        )
    });
    let bar = |x: usize, y: usize| -> [u8; 4] {
        let [r, g, b] = match &backdrop {
            Some(d) => d
                .sample((x as f32 + 0.5) / ow as f32, (y as f32 + 0.5) / oh as f32)
                .map(|v| (v + 0.5) as u8),
            None => bars.color.0,
        };
        [r, g, b, 255]
    };
    let xscale = src_w as f32 / cw;
    let yscale = src_h as f32 / ch;
    out.data
        .par_chunks_mut(ow * 4)
        .enumerate()
        .for_each(|(y, row)| {
            let fy = y as f32 - oy;
            let sy = (fy + 0.5) * yscale - 0.5;
            for (x, p) in row.chunks_exact_mut(4).enumerate() {
                let fx = x as f32 - ox;
                if fx < 0.0 || fx >= cw || fy < 0.0 || fy >= ch {
                    p.copy_from_slice(&bar(x, y));
                    continue;
                }
                let sx = (fx + 0.5) * xscale - 0.5;
                p.copy_from_slice(&bilinear(src, src_w, src_h, sx, sy));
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

/// 縦横比を保って `ow × oh` を覆ったときの (x, y, 幅, 高さ)。はみ出す側の位置は負になる。
fn covering_rect(ow: usize, oh: usize, (aw, ah): (u32, u32)) -> (f32, f32, f32, f32) {
    let src = aw as f32 / ah as f32;
    let (ow, oh) = (ow as f32, oh as f32);
    let (cw, ch) = if src > ow / oh { (oh * src, oh) } else { (ow, ow / src) };
    ((ow - cw) / 2.0, (oh - ch) / 2.0, cw, ch)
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

    fn screen(target: ScreenAspect, mode: AspectMode) -> ScreenParams {
        ScreenParams { target, mode, ..Default::default() }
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
            screen(ScreenAspect::Native, AspectMode::Stretch),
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
            screen(ScreenAspect::SixteenNine, AspectMode::Stretch),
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
            screen(ScreenAspect::FourThree, AspectMode::Fit),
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
            screen(ScreenAspect::SixteenNine, AspectMode::Fit),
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

    #[test]
    fn bars_take_the_chosen_color() {
        let mut s = screen(ScreenAspect::FourThree, AspectMode::Fit);
        s.bars.color = BarColor::from("#336699".to_string());
        let mut out = RgbaFrame::new(0, 0);
        convert(&ramp(86, 48), SIXTEEN_NINE, s, &mut out);
        assert_eq!(pixel(&out, 32, 0), [0x33, 0x66, 0x99, 255]);
        assert_eq!(pixel(&out, 32, 47), [0x33, 0x66, 0x99, 255]);
        assert_ne!(pixel(&out, 32, 24), [0x33, 0x66, 0x99, 255]);
        assert_eq!(String::from(s.bars.color), "#336699");
        assert_eq!(BarColor::from("こわれた値".to_string()), BarColor::default());
    }

    /// ぼかした帯: 一様な映像では明るさを掛けた色になり、左右の明暗は帯にも残る
    #[test]
    fn blurred_bars_follow_the_picture() {
        let mut s = screen(ScreenAspect::FourThree, AspectMode::Fit);
        s.bars.fill = BarFill::Blur;
        s.bars.brightness = 0.5;
        let mut flat = RgbaFrame::new(86, 48);
        flat.data.fill(200);
        let mut out = RgbaFrame::new(0, 0);
        convert(&flat, SIXTEEN_NINE, s, &mut out);
        assert_eq!(pixel(&out, 32, 0), [100, 100, 100, 255]);
        assert_eq!(pixel(&out, 32, 24)[0], 200);
        convert(&ramp(86, 48), SIXTEEN_NINE, s, &mut out);
        assert!(pixel(&out, 4, 2)[0] + 40 < pixel(&out, 60, 2)[0]);
    }

    /// ぼかした帯の色調: 彩度 0 は灰色、色相 120° は赤が緑寄り、色温度は赤と青を逆に動かす。灰色は色相で動かない
    #[test]
    fn blurred_bars_can_be_toned() {
        let bar = |rgb: [u8; 3], edit: &dyn Fn(&mut BarParams)| {
            let mut s = screen(ScreenAspect::FourThree, AspectMode::Fit);
            (s.bars.fill, s.bars.brightness) = (BarFill::Blur, 1.0);
            edit(&mut s.bars);
            let mut src = RgbaFrame::new(86, 48);
            src.data.chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]));
            let mut out = RgbaFrame::new(0, 0);
            convert(&src, SIXTEEN_NINE, s, &mut out);
            pixel(&out, 32, 0)
        };
        assert_eq!(bar([180, 60, 40], &|_| ()), [180, 60, 40, 255]);
        let gray = bar([180, 60, 40], &|b| b.saturation = 0.0);
        assert!(gray[0] == gray[1] && gray[1] == gray[2] && (80..90).contains(&gray[0]), "{gray:?}");
        let green = bar([180, 60, 40], &|b| b.hue_deg = 120.0);
        assert!(green[1] > green[0] && green[1] > green[2], "{green:?}");
        let still = bar([100; 3], &|b| b.hue_deg = 75.0);
        assert!(still[..3].iter().all(|v| v.abs_diff(100) <= 1), "{still:?}");
        assert_eq!(bar([100; 3], &|b| b.color_temp = 1.0), [140, 100, 60, 255]);
        assert_eq!(bar([200; 3], &|b| b.brightness = 1.5), [255, 255, 255, 255]);
    }

    /// 16:9 → 4:3 の切り落とし: 左右 1/8 ずつが消え、帯は出ない。縦の位置は動かない
    #[test]
    fn crop_cuts_the_sides_of_16_9() {
        let src = ramp(1600, 900);
        let mut out = RgbaFrame::new(0, 0);
        let c = convert(&src, SIXTEEN_NINE, screen(ScreenAspect::FourThree, AspectMode::Crop), &mut out);
        assert_eq!((c.aspect, out.width, out.height), (FOUR_THREE, 1200, 900));
        for (x, sx) in [(0, 200), (600, 800), (1199, 1399)] {
            for y in [0, 450, 899] {
                assert!(pixel(&out, x, y)[0].abs_diff(pixel(&src, sx, y)[0]) <= 1, "{x},{y}");
            }
        }
    }

    /// 4:3 → 16:9 の切り落とし: 上下が消え、左右は端まで残る
    #[test]
    fn crop_cuts_the_top_and_bottom_of_4_3() {
        let mut src = ramp(640, 480);
        src.data[..640 * 40 * 4].fill(7); // 上の 40 ラインは切り落とされる (480 → 360 で上下 60 ずつ)
        let mut out = RgbaFrame::new(0, 0);
        convert(&src, FOUR_THREE, screen(ScreenAspect::SixteenNine, AspectMode::Crop), &mut out);
        assert_eq!((out.width, out.height), (854, 480));
        assert!(pixel(&out, 0, 0)[0] < 3);
        assert!(pixel(&out, 853, 0)[0] > 250);
    }
}
