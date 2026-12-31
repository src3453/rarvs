//! OSD の書体: 内蔵のドットフォント ([`crate::dots`])、漢字 ROM の字形 ([`crate::jis`])、外部の TrueType / OpenType フォント。
//!
//! 外部フォントは 2 通りで描ける。
//! - ドット表示 (`dots` > 0): 1 em を `dots` ドットでラスタライズして 2 値化し、ドットを
//!   画面上で正方形になるよう拡大する。漢字 ROM を持つキャラクタジェネレータ (16 ドット等) 風。
//! - なめらか (`dots` = 0): 画素単位でアンチエイリアスして描く。
//!
//! 内蔵の RARVS OSD Modern ([`modern`]) も TrueType で、いつもなめらかに描く。
//!
//! どちらも最後は「セル左上を原点とした、サンプル × ライン単位のカバレッジマスク」にする。

use crate::dots;
use std::sync::OnceLock;

use rarvs_core::font::{GLYPH_H, GLYPH_W, glyph};
use crate::jis::Jis;
use crate::Screen;
use crate::markup::Metrics;
use crate::smooth::Smoothing;

/// 外部フォントの em の高さ [ライン / サイズ]。大文字の高さが内蔵フォント (14 ライン/サイズ) と同程度になる
const EM_LINES_PER_SIZE: f32 = 18.0;

/// RARVS OSD Modern の半角の送り [ライン / サイズ]。内蔵のドットフォントの半角と同じ
const MODERN_HALF_LINES: f32 = 9.0;

/// セル左上を原点とするカバレッジ (0..1) のマスク
#[derive(Clone, Debug, Default)]
pub struct Mask {
    pub x: i32,
    pub y: i32,
    pub w: usize,
    pub h: usize,
    pub data: Vec<f32>,
}

impl Mask {
    /// 各方向に (gx, gy) 画素だけ太らせたマスク (縁取り用)
    pub fn dilate(&self, gx: usize, gy: usize) -> Mask {
        let (w, h) = (self.w + 2 * gx, self.h + 2 * gy);
        // 横方向の最大値 → 縦方向の最大値
        let mut tmp = vec![0f32; w * self.h];
        for y in 0..self.h {
            let src = &self.data[y * self.w..(y + 1) * self.w];
            for x in 0..w {
                let lo = x.saturating_sub(2 * gx);
                let hi = (x + 1).min(self.w);
                tmp[y * w + x] = src.get(lo..hi).map_or(0.0, |s| s.iter().fold(0f32, |a, &b| a.max(b)));
            }
        }
        let mut data = vec![0f32; w * h];
        for y in 0..h {
            let lo = y.saturating_sub(2 * gy);
            let hi = (y + 1).min(self.h);
            for x in 0..w {
                data[y * w + x] = (lo..hi).map(|r| tmp[r * w + x]).fold(0f32, f32::max);
            }
        }
        Mask { x: self.x - gx as i32, y: self.y - gy as i32, w, h, data }
    }
}

pub enum Face {
    /// 5×7 ドットの字。`pixel`: 横幅の倍率 ([`Screen::pixel`])。NTSC / PAL の画素で 1
    Builtin { pixel: f32 },
    /// `aspect`: 画面上の正方形 1 つが何サンプル幅になるか ([`Standard::sample_aspect`](rarvs_core::timing::Standard::sample_aspect))
    /// `em_lines`: サイズ 1 での em の高さ [ライン]。
    /// `smoothing`: ドット表示の斜めの段差の補間。
    External { font: Box<fontdue::Font>, dots: u32, ascent: f32, descent: f32, aspect: f32, em_lines: f32, smoothing: Smoothing, pixel: f32 },
    /// 内蔵のドットフォント (ASCII・半角カナ・記号・アイコン)。1 ドット = 0.75 ライン × サイズ。角の補間はしない。
    /// フォントにない字は、内蔵の 5×7 ドットの字を、同じ高さと送りで描く
    Dots { font: &'static dots::Font, aspect: f32 },
    /// jiskan16 / jiskan24。1 字の高さは内蔵のドットフォントと同じ (12 ライン × サイズ)。
    /// ここにない字 (▶ やアイコン) は、内蔵のドットフォントの字で描く。
    /// `mixed` なら、かなと漢字だけを漢字 ROM の字にし、英数字と記号は内蔵のドットフォントのままにする
    Jis { font: Jis, aspect: f32, smoothing: Smoothing, mixed: bool },
    /// 内蔵の RARVS OSD Modern (Liberation Mono と Noto Sans JP の合成)。
    /// ここにない字 (アイコンなど) は、内蔵のドットフォントの字を、ベースラインをそろえて描く
    Modern { font: &'static fontdue::Font, ascent: f32, descent: f32, aspect: f32, em_lines: f32 },
}

/// アウトラインの字形を描くのに要るもの
struct Outline<'a> {
    font: &'a fontdue::Font,
    dots: u32,
    aspect: f32,
    em_lines: f32,
    ascent: f32,
    descent: f32,
}

/// 内蔵の RARVS OSD Modern のウェイト
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    Regular,
    Bold,
}

/// 内蔵の RARVS OSD Modern の、半角と全角の幅の比
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pitch {
    /// 3:5。欧文は Liberation Mono のままの幅
    ThreeToFive,
    /// 1:2。欧文を横に詰めてある
    OneToTwo,
}

/// 内蔵の RARVS OSD Modern。データは、初めて使うときに 1 度だけ解釈する
pub fn modern(pitch: Pitch, weight: Weight, aspect: f32) -> Face {
    static FONTS: [OnceLock<fontdue::Font>; 4] = [const { OnceLock::new() }; 4];
    let (i, data): (_, &'static [u8]) = match (pitch, weight) {
        (Pitch::ThreeToFive, Weight::Regular) => (0, include_bytes!("../fonts/modern/rarvs_osd_modern_regular.ttf")),
        (Pitch::ThreeToFive, Weight::Bold) => (1, include_bytes!("../fonts/modern/rarvs_osd_modern_bold.ttf")),
        (Pitch::OneToTwo, Weight::Regular) => (2, include_bytes!("../fonts/modern/rarvs_osd_modern_half_regular.ttf")),
        (Pitch::OneToTwo, Weight::Bold) => (3, include_bytes!("../fonts/modern/rarvs_osd_modern_half_bold.ttf")),
    };
    let font = FONTS[i].get_or_init(|| parse(data, 0).expect("built-in font"));
    let (ascent, descent) = line_metrics(font);
    let half = match pitch {
        Pitch::ThreeToFive => 0.6,
        Pitch::OneToTwo => 0.5,
    };
    Face::Modern { font, ascent, descent, aspect, em_lines: MODERN_HALF_LINES / half }
}

/// 内蔵のドットフォント。サイズ 2 で 1 ドット = 1.5 ライン、1 字の高さは 24 ライン
pub fn vcr(aspect: f32) -> Face {
    Face::Dots { font: dots::builtin(), aspect }
}

/// [`vcr`] に、jiskan16 のかなと漢字を足したもの。英数字、記号、アイコンは [`vcr`] と同じ
pub fn vcr_kanji(aspect: f32) -> Face {
    Face::Jis { font: Jis::Dots16, aspect, smoothing: Smoothing::NONE, mixed: true }
}

/// 全角のかな、漢字、全角の記号
fn full_width(ch: char) -> bool {
    matches!(ch, '\u{3000}'..='\u{9FFF}' | '\u{FF01}'..='\u{FF60}')
}

/// ドット表示の文字の角の補間を設定する。
pub fn set_smoothing(face: &mut Face, smooth: Smoothing) {
    if let Face::External { smoothing, .. } | Face::Jis { smoothing, .. } = face {
        *smoothing = smooth;
    }
}

impl Default for Face {
    fn default() -> Self {
        Face::Builtin { pixel: 1.0 }
    }
}

/// 設定の値から書体を作る。空は内蔵のドットフォント、"5x7" "jiskan16" "jiskan24" "rarvs_osd_modern_regular" "rarvs_osd_modern_bold"
/// "rarvs_osd_modern_half_regular" "rarvs_osd_modern_half_bold" は内蔵の書体、ほかはファイルのパス
pub fn open(name: &str, index: u32, dots: u32, screen: &Screen) -> Result<Face, String> {
    let aspect = screen.sample_aspect;
    let jis = |font| Face::Jis { font, aspect, smoothing: Smoothing::NONE, mixed: false };
    Ok(match name {
        "" => vcr(aspect),
        "5x7" => Face::Builtin { pixel: screen.pixel },
        "jiskan16" => jis(Jis::Dots16),
        "jiskan24" => jis(Jis::Dots24),
        "rarvs_osd_modern_regular" => modern(Pitch::ThreeToFive, Weight::Regular, aspect),
        "rarvs_osd_modern_bold" => modern(Pitch::ThreeToFive, Weight::Bold, aspect),
        "rarvs_osd_modern_half_regular" => modern(Pitch::OneToTwo, Weight::Regular, aspect),
        "rarvs_osd_modern_half_bold" => modern(Pitch::OneToTwo, Weight::Bold, aspect),
        path => {
            let mut face = load(path, index, dots, aspect)?;
            if let Face::External { pixel, .. } = &mut face {
                *pixel = screen.pixel;
            }
            face
        }
    })
}

/// フォントファイルを読む。`index` は .ttc 内のフォント番号。
pub fn load(path: &str, index: u32, dots: u32, aspect: f32) -> Result<Face, String> {
    let data = std::fs::read(path).map_err(|e| format!("フォントを読めません: {e}"))?;
    load_bytes(data, index, dots, aspect)
}

/// メモリ上のフォントデータから読む
pub fn load_bytes(data: Vec<u8>, index: u32, dots: u32, aspect: f32) -> Result<Face, String> {
    let font = parse(&data, index)?;
    let (ascent, descent) = line_metrics(&font);
    Ok(Face::External { font: Box::new(font), dots, ascent, descent, aspect, em_lines: EM_LINES_PER_SIZE, smoothing: Smoothing::NONE, pixel: 1.0 })
}

fn parse(data: &[u8], index: u32) -> Result<fontdue::Font, String> {
    let settings = fontdue::FontSettings { collection_index: index, scale: 64.0, ..Default::default() };
    fontdue::Font::from_bytes(data, settings).map_err(|e| format!("フォントを解釈できません: {e}"))
}

/// ベースラインより上と下の高さ [em]
fn line_metrics(font: &fontdue::Font) -> (f32, f32) {
    font.horizontal_line_metrics(1.0)
        .map(|m| (m.ascent, -m.descent))
        .filter(|(a, d)| *a > 0.0 && *d >= 0.0)
        .unwrap_or((0.8, 0.2))
}

/// フォント名 (分かれば) を返す。GUI での確認用。
pub fn describe(path: &str, index: u32) -> Result<String, String> {
    match load(path, index, 0, 1.0)? {
        Face::External { font, .. } => Ok(font.name().unwrap_or("(名前なし)").to_string()),
        _ => unreachable!(),
    }
}

/// 外部フォントのラスタ 1 画素の大きさ [サンプル, ライン] とラスタライズ時の px
fn raster_unit(size: u32, dots: u32, aspect: f32, em_lines: f32) -> (f32, f32, f32) {
    let em = em_lines * size as f32;
    if dots == 0 {
        // 横 1 サンプル = 1 画素で描き、縦は後で縮める
        (1.0, 1.0 / aspect, em * aspect)
    } else {
        let uh = em / dots as f32;
        (uh * aspect, uh, dots as f32)
    }
}

/// 内蔵のドットフォントの、1 ドットの高さ [ライン]
fn dot_lines(size: u32) -> f32 {
    0.75 * size as f32
}

/// 漢字 ROM の字形の、1 ドットの高さ [ライン]
fn jis_lines(font: Jis, size: u32) -> f32 {
    dots::HEIGHT as f32 * dot_lines(size) / font.height() as f32
}

/// ドットで持つ字形
struct Bitmap {
    dots: Vec<u8>,
    w: usize,
    h: usize,
    /// 1 ドットの高さ [ライン]
    unit: f32,
}

impl Face {
    fn outline(&self) -> Option<Outline<'_>> {
        match self {
            Face::External { font, dots, ascent, descent, aspect, em_lines, .. } => {
                Some(Outline { font, dots: *dots, aspect: *aspect, em_lines: *em_lines, ascent: *ascent, descent: *descent })
            }
            Face::Modern { font, ascent, descent, aspect, em_lines } => {
                Some(Outline { font, dots: 0, aspect: *aspect, em_lines: *em_lines, ascent: *ascent, descent: *descent })
            }
            _ => None,
        }
    }

    /// `ch` をアウトラインで描くなら、その書体
    fn outline_of(&self, ch: char) -> Option<Outline<'_>> {
        self.outline().filter(|o| ch == ' ' || o.font.lookup_glyph_index(ch) != 0)
    }

    /// 文字を並べる升に合わせて描く。升は幅 `w`、高さ (1 em) `h` 画素で、左上が原点。`em_w` は 1 em の幅 [画素]。
    /// 字は送りを升の中央に置き、升より広ければ横に縮める。この書体にない字は None
    pub fn fit(&self, ch: char, w: f32, h: f32, em_w: f32) -> Option<Mask> {
        // 縮めても線がきれいに残るように、アウトラインは大きめに描いてから面積平均で縮める
        const OVERSAMPLE: f32 = 4.0;
        // em の上端からベースラインまで。和文の仮想ボディの標準
        const BASELINE: f32 = 0.88;
        if let Some(o) = self.outline_of(ch) {
            let px = (h.max(em_w) * OVERSAMPLE).ceil().clamp(1.0, 1024.0);
            let (m, bytes) = o.font.rasterize(ch, px);
            let (uw, uh) = (em_w / px, h / px);
            let advance = m.advance_width * uw;
            let squeeze = (w / advance.max(1e-3)).min(1.0);
            let raster: Vec<f32> = bytes.iter().map(|&b| b as f32 / 255.0).collect();
            let x = (w - advance * squeeze) / 2.0 + m.xmin as f32 * uw * squeeze;
            let y = BASELINE * h - (m.ymin + m.height as i32) as f32 * uh;
            return Some(resample(&raster, m.width, m.height, uw * squeeze, uh, x, y));
        }
        let g = self.bitmap(ch, 1)?;
        let uw = (em_w / g.h as f32).min(w / g.w as f32);
        let raster: Vec<f32> = g.dots.iter().map(|&d| d as f32).collect();
        Some(resample(&raster, g.w, g.h, uw, h / g.h as f32, (w - g.w as f32 * uw) / 2.0, 0.0))
    }

    /// 半角の数字の送り [em]
    pub fn half_width(&self) -> f32 {
        match self.outline_of('0') {
            Some(o) => o.font.metrics('0', 1.0).advance_width,
            None => self.bitmap('0', 1).map_or(0.5, |g| g.w as f32 / g.h as f32),
        }
    }

    /// 内蔵の 5×7 ドットの文字の、1 ドットの大きさ [サンプル, ライン]
    fn builtin_unit(&self, size: u32) -> (f32, f32) {
        match self {
            // 5×7 の 1 ドットは、ドットフォントの 2 ドット
            Face::Dots { aspect, .. } | Face::Jis { aspect, .. } | Face::Modern { aspect, .. } => (2.0 * dot_lines(size) * aspect, 2.0 * dot_lines(size)),
            Face::Builtin { pixel } | Face::External { pixel, .. } => (2.0 * size as f32 * pixel, 2.0 * size as f32),
        }
    }

    /// ドットで描く字形 (内蔵のドットフォントと漢字 ROM。RARVS OSD Modern では、アウトラインにない字だけ)
    fn bitmap(&self, ch: char, size: u32) -> Option<Bitmap> {
        let vcr = |font: &dots::Font| {
            let g = font.glyphs.get(&ch)?;
            Some(Bitmap { dots: g.dots.clone(), w: g.w, h: dots::HEIGHT, unit: dot_lines(size) })
        };
        match self {
            Face::Dots { font, .. } => vcr(font),
            Face::Jis { font, mixed, .. } => match font.glyph(ch).filter(|_| !mixed || full_width(ch)) {
                Some((dots, w)) => Some(Bitmap { dots, w, h: font.height(), unit: jis_lines(*font, size) }),
                None => vcr(dots::builtin()),
            },
            Face::Modern { .. } if self.outline_of(ch).is_none() => vcr(dots::builtin()),
            _ => None,
        }
    }

    /// この書体に文字があるか (なければ内蔵の 5×7 ドットの字で代用する)
    pub fn has(&self, ch: char) -> bool {
        match self {
            Face::Builtin { .. } => false,
            Face::External { .. } => self.outline_of(ch).is_some(),
            Face::Dots { font, .. } => font.glyphs.contains_key(&ch),
            Face::Jis { .. } => self.bitmap(ch, 1).is_some(),
            Face::Modern { .. } => self.outline_of(ch).is_some() || self.bitmap(ch, 1).is_some(),
        }
    }

    /// 文字のマスクを作る (セル左上が原点)
    pub fn mask(&self, ch: char, size: u32) -> Mask {
        self.mask_scaled(ch, size, (1.0, 1.0))
    }

    /// 縦横の倍率 (横, 縦) を指定し、書体に設定された角の補間でマスクを作る
    pub fn mask_scaled(&self, ch: char, size: u32, scale: (f32, f32)) -> Mask {
        match self {
            Face::External { smoothing, .. } | Face::Jis { smoothing, .. } if self.has(ch) => self.mask_with(ch, size, scale, *smoothing),
            _ => self.mask_with(ch, size, scale, Smoothing::NONE),
        }
    }

    /// 縦横の倍率 (横, 縦) と角の補間を指定してマスクを作る。内蔵のドットフォントでは、補間は使わない
    pub fn mask_with(&self, ch: char, size: u32, (sx, sy): (f32, f32), mut smoothing: Smoothing) -> Mask {
        let base = self.baseline(size) as f32;
        if matches!(self, Face::Dots { .. } | Face::Modern { .. }) {
            smoothing = Smoothing::NONE;
        }
        let (raster, w, h, uw, uh, ox, oy) = match self {
            Face::External { .. } | Face::Modern { .. } if self.outline_of(ch).is_some() => {
                let Outline { font, dots, aspect, em_lines, .. } = self.outline().unwrap();
                let (uw, uh, px) = raster_unit(size, dots, aspect, em_lines);
                let (m, bytes) = font.rasterize(ch, px);
                let ox = m.xmin as f32 * uw;
                let oy = base - (m.ymin + m.height as i32) as f32 * uh;
                if dots == 0 {
                    let raster: Vec<f32> = bytes.iter().map(|&b| b as f32 / 255.0).collect();
                    return resample(&raster, m.width, m.height, uw * sx, uh * sy, ox * sx, oy * sy);
                }
                (bytes.iter().map(|&b| (b >= 128) as u8).collect::<Vec<_>>(), m.width, m.height, uw, uh, ox, oy)
            }
            // 線がラインの間に来てぼけないように、セルの上端にそろえる
            Face::Dots { aspect, .. } | Face::Jis { aspect, .. } if self.has(ch) => {
                let g = self.bitmap(ch, size).unwrap();
                (g.dots, g.w, g.h, g.unit * aspect, g.unit, 0.0, 0.0)
            }
            Face::Modern { aspect, .. } if self.has(ch) => {
                let g = self.bitmap(ch, size).unwrap();
                (g.dots, g.w, g.h, g.unit * aspect, g.unit, 0.0, (base - dots::ASCENT as f32 * g.unit).round())
            }
            _ => {
                // 内蔵の 5×7 ドットの字 (外部フォントの代用時はベースラインを揃える)。
                // ドットフォントの英数字は 1 ドット下げて描いてあるので、それにそろえる
                let down = if let Face::Dots { .. } | Face::Jis { .. } | Face::Modern { .. } = self { dot_lines(size) } else { 0.0 };
                let (uw, uh) = self.builtin_unit(size);
                let raster =
                    glyph(ch).iter().flat_map(|row| (0..GLYPH_W).map(move |c| (row >> (GLYPH_W - 1 - c)) & 1)).collect();
                (raster, GLYPH_W, GLYPH_H, uw, uh, 0.0, base - GLYPH_H as f32 * uh + down)
            }
        };
        let n = smoothing.factor();
        let cover = smoothing.cover(&raster, w, h, &[1], &|a, b| (a != b) as u8 as f32).pop().unwrap();
        resample(&cover, n * w, n * h, uw * sx / n as f32, uh * sy / n as f32, ox * sx, oy * sy)
    }
}

impl Metrics for Face {
    fn advance(&self, ch: char, size: u32) -> i32 {
        match self {
            Face::External { .. } | Face::Modern { .. } if self.outline_of(ch).is_some() => {
                let Outline { font, dots, aspect, em_lines, .. } = self.outline().unwrap();
                let (uw, _, px) = raster_unit(size, dots, aspect, em_lines);
                (font.metrics(ch, px).advance_width * uw).round() as i32
            }
            Face::Dots { font, aspect } => {
                (font.glyphs.get(&ch).map_or(dots::HALF, |g| g.w) as f32 * dot_lines(size) * aspect).round() as i32
            }
            Face::Jis { aspect, .. } | Face::Modern { aspect, .. } => {
                let (w, unit) = self.bitmap(ch, size).map_or((dots::HALF, dot_lines(size)), |g| (g.w, g.unit));
                (w as f32 * unit * aspect).round() as i32
            }
            _ => ((GLYPH_W + 1) as f32 * self.builtin_unit(size).0).round() as i32,
        }
    }

    fn dot(&self, size: u32) -> (f32, f32) {
        match self {
            Face::Builtin { pixel } => (size as f32 * pixel, size as f32),
            Face::Dots { aspect, .. } | Face::Jis { aspect, .. } | Face::External { aspect, .. } | Face::Modern { aspect, .. } => {
                (dot_lines(size) * aspect, dot_lines(size))
            }
        }
    }

    fn spacing(&self, ch: char, size: u32) -> i32 {
        if self.has(ch) || matches!(self, Face::Dots { .. } | Face::Jis { .. } | Face::Modern { .. }) { 0 } else { self.builtin_unit(size).0.round() as i32 }
    }

    fn baseline(&self, size: u32) -> i32 {
        match self {
            Face::Builtin { .. } => GLYPH_H as i32 * 2 * size as i32,
            Face::External { .. } | Face::Modern { .. } => {
                let o = self.outline().unwrap();
                (o.ascent * o.em_lines * size as f32).round() as i32
            }
            Face::Dots { .. } => (dots::ASCENT as f32 * dot_lines(size)).round() as i32,
            Face::Jis { font, .. } => (font.ascent() as f32 * jis_lines(*font, size)).round() as i32,
        }
    }

    fn cell_height(&self, size: u32) -> i32 {
        match self {
            Face::Builtin { .. } => GLYPH_H as i32 * 2 * size as i32,
            Face::Dots { .. } | Face::Jis { .. } => (dots::HEIGHT as f32 * dot_lines(size)).round() as i32,
            Face::External { .. } | Face::Modern { .. } => {
                let o = self.outline().unwrap();
                ((o.ascent + o.descent) * o.em_lines * size as f32).round() as i32
            }
        }
    }
}

/// 1 画素が (uw, uh) の大きさを持つラスタを、左上 (ox, oy) に置いて 1×1 の格子へ面積平均で写す
pub(crate) fn resample(src: &[f32], sw: usize, sh: usize, uw: f32, uh: f32, ox: f32, oy: f32) -> Mask {
    if sw == 0 || sh == 0 {
        return Mask { x: ox.floor() as i32, y: oy.floor() as i32, ..Default::default() };
    }
    let (x0, wx) = weights(sw, uw, ox);
    let (y0, wy) = weights(sh, uh, oy);
    let (w, h) = (wx.len(), wy.len());
    // 横 → 縦の分離型
    let mut tmp = vec![0f32; w * sh];
    for r in 0..sh {
        let row = &src[r * sw..(r + 1) * sw];
        for (tx, ws) in wx.iter().enumerate() {
            tmp[r * w + tx] = ws.iter().map(|&(k, a)| row[k] * a).sum();
        }
    }
    let mut data = vec![0f32; w * h];
    for (ty, ws) in wy.iter().enumerate() {
        for tx in 0..w {
            data[ty * w + tx] = ws.iter().map(|&(k, a)| tmp[k * w + tx] * a).sum::<f32>().min(1.0);
        }
    }
    Mask { x: x0, y: y0, w, h, data }
}

/// 長さ u のセル n 個 (原点 o) と単位格子との重なり
fn weights(n: usize, u: f32, o: f32) -> (i32, Vec<Vec<(usize, f32)>>) {
    let start = o.floor() as i32;
    let end = (o + n as f32 * u - 1e-4).ceil() as i32;
    let out = (start..end)
        .map(|t| {
            let t = t as f32;
            let kmin = (((t - o) / u).floor().max(0.0)) as usize;
            let kmax = ((((t + 1.0 - o) / u).ceil()) as usize).min(n);
            (kmin..kmax)
                .filter_map(|k| {
                    let a = (t + 1.0).min(o + (k + 1) as f32 * u) - t.max(o + k as f32 * u);
                    (a > 1e-6).then_some((k, a))
                })
                .collect()
        })
        .collect();
    (start, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_mask_is_exact_dots() {
        let m = Face::default().mask('I', 2);
        assert_eq!((m.x, m.y, m.w, m.h), (0, 0, 20, 28));
        // 'I' の 1 行目は 01110 → 4..16 サンプルが 1
        let want: Vec<f32> = (0..20).map(|x| if (4..16).contains(&x) { 1.0 } else { 0.0 }).collect();
        assert_eq!(&m.data[0..20], &want[..]);
    }

    /// フォントにない記号も、大文字と同じ高さと送りになる
    #[test]
    fn symbols_line_up_with_the_vcr_font() {
        let face = vcr(1.18);
        // 私用領域の終わりの、アイコンにまだ使っていない文字。代わりに、大文字と同じ大きさの箱を描く
        let none = '\u{F8FF}';
        let (a, spare) = (face.mask('H', 2), face.mask(none, 2));
        assert!(!face.has(none));
        // 点いている行の範囲
        let lit = |m: &Mask| {
            let rows: Vec<i32> = (0..m.h).filter(|y| m.data[y * m.w..(y + 1) * m.w].iter().any(|&v| v > 0.0)).map(|y| m.y + y as i32).collect();
            (rows[0], *rows.last().unwrap())
        };
        assert_eq!(lit(&spare), lit(&a));
        assert_eq!((face.advance(none, 2), face.spacing(none, 2)), (face.advance('H', 2), 0));
    }

    /// 書き出した TTF が、原本と同じ (原本を手で直したら `node fonts/editor/serve.mjs --build`)
    #[test]
    fn exported_ttf_matches_the_source() {
        let ttf = include_bytes!("../fonts/rarvs_osd.ttf");
        let font = fontdue::Font::from_bytes(&ttf[..], fontdue::FontSettings::default()).unwrap();
        let glyphs = &dots::builtin().glyphs;
        assert_eq!(font.chars().len(), glyphs.len());
        for (&ch, g) in glyphs {
            // 1 em = 32 画素で描き、1 ドットを 2 画素とする
            let (m, got) = font.rasterize(ch, 32.0);
            assert_eq!(m.advance_width, 2.0 * g.w as f32, "{ch}");
            let top = 2 * dots::ASCENT as i32 - m.ymin - m.height as i32;
            for y in 0..2 * dots::HEIGHT {
                for x in 0..2 * g.w {
                    let (gx, gy) = (x as i32 - m.xmin, y as i32 - top);
                    let inside = gx >= 0 && gy >= 0 && (gx as usize) < m.width && (gy as usize) < m.height;
                    let on = inside && got[gy as usize * m.width + gx as usize] >= 128;
                    assert_eq!(on, g.dots[y / 2 * g.w + x / 2] == 1, "{ch} ({x}, {y})");
                }
            }
        }
    }

    /// 内蔵のドットフォントは、角の補間の設定によらず、ドットのまま描く
    #[test]
    fn the_dot_font_is_drawn_as_it_is() {
        let face = vcr(1.18);
        assert_eq!(face.mask_with('/', 2, (1.0, 1.0), Smoothing::default()).data, face.mask('/', 2).data);
    }

    /// RARVS OSD Modern: 半角の送りは RARVS OSD と同じで、全角はその 5/3 か 2 倍。JIS X 0208 の字がそろい、アイコンも出る
    #[test]
    fn modern_covers_jis_and_keeps_the_half_width() {
        use {Pitch::*, Weight::*};
        for (pitch, weight, full) in [(ThreeToFive, Regular, 60), (ThreeToFive, Bold, 60), (OneToTwo, Regular, 72), (OneToTwo, Bold, 72)] {
            let face = modern(pitch, weight, 1.0);
            assert_eq!([face.advance('A', 4), face.advance('ｱ', 4), face.advance('亜', 4)], [36, 36, full]);
            assert_eq!(face.advance('A', 4), vcr(1.0).advance('A', 4));
            for row in 0x21..=0x74u8 {
                for cell in 0x21..=0x7E {
                    if let Some(ch) = rarvs_jtes::font::glyph16(row, cell).map(|_| rarvs_jtes::code::glyph_char(rarvs_jtes::code::Glyph::Jis(row, cell))) {
                        assert!(face.outline_of(ch).is_some(), "{ch} {row:x} {cell:x}");
                    }
                }
            }
            let icon = *dots::builtin().glyphs.keys().find(|c| ('\u{E000}'..='\u{F8FF}').contains(*c)).unwrap();
            assert!(face.outline_of(icon).is_none() && face.has(icon));
            assert!(face.mask(icon, 2).data.iter().any(|&v| v > 0.9));
        }
        for (pitch, weight) in [(ThreeToFive, Regular), (ThreeToFive, Bold), (OneToTwo, Regular), (OneToTwo, Bold)] {
            // 0 の中央に点はない
            let m = modern(pitch, weight, 1.0).mask('0', 8);
            assert_eq!(m.data[m.h / 2 * m.w + m.w / 2], 0.0);
        }
        for pitch in [ThreeToFive, OneToTwo] {
            let ink = |w| modern(pitch, w, 1.0).mask('H', 4).data.iter().sum::<f32>();
            assert!(ink(Bold) > 1.2 * ink(Regular));
        }
    }

    /// 升に合わせた字は、升からはみ出さず、中央に来る
    #[test]
    fn fitted_glyphs_stay_in_the_cell() {
        for face in [modern(Pitch::ThreeToFive, Weight::Regular, 1.0), modern(Pitch::OneToTwo, Weight::Bold, 1.0), open("jiskan24", 0, 0, &Screen::progressive(640, 480, (4, 3), 60.0)).unwrap(), vcr(1.0)] {
            for (ch, w, em_w) in [('田', 32.0, 32.0), ('H', 32.0, 32.0), ('田', 16.0, 32.0), ('H', 16.0, 32.0)] {
                let Some(m) = face.fit(ch, w, 32.0, em_w) else { continue };
                assert!(m.x >= 0 && m.x + m.w as i32 <= w as i32 && m.y >= 0 && m.y + m.h as i32 <= 32, "{ch} {w}");
                let (mut sum, mut at) = (0.0, 0.0);
                for (i, v) in m.data.iter().enumerate() {
                    sum += v;
                    at += v * ((i % m.w) as f32 + 0.5 + m.x as f32);
                }
                assert!((at / sum - w / 2.0).abs() < 0.1 * w, "{ch} {w}: {}", at / sum);
            }
        }
    }

    #[test]
    fn resample_area() {
        // 1.5 画素幅の 1 セルを 0.25 から置く → [0.75, 0.75]
        let m = resample(&[1.0], 1, 1, 1.5, 1.0, 0.25, 0.0);
        assert_eq!((m.x, m.w), (0, 2));
        assert!((m.data[0] - 0.75).abs() < 1e-5 && (m.data[1] - 0.75).abs() < 1e-5);
    }

    #[test]
    fn dilate_grows() {
        let m = Mask { x: 0, y: 0, w: 1, h: 1, data: vec![1.0] }.dilate(2, 1);
        assert_eq!((m.x, m.y, m.w, m.h), (-2, -1, 5, 3));
        assert!(m.data.iter().all(|&v| v == 1.0));
    }
}
